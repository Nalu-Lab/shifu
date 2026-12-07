import { randomUUID, createHash, timingSafeEqual } from 'node:crypto';
import { readFile, writeFile, rename } from 'node:fs/promises';
import { join } from 'node:path';
import { BrowserError, targetKey } from './playwright.mjs';
import { readCapacity } from './capacity.mjs';
import { tr } from './lang.mjs';

export const MAX_REQUEST = 64 * 1024;
export const MAX_RESULT = 32 * 1024;
const MAX_RECOVERY = 32;
const SLOT_WAIT = 30000;
// How long a caller waits for one answer. It must cover the slowest valid open: waiting for a slot (30 s),
// connecting (8 s), navigating (15 s) and settling (5 s), plus saving state, so a queued open is never
// orphaned by the caller giving up first. The service keeps its socket a little longer than the caller.
export const REQUEST_TIMEOUT = 90000;
const fail = (code, message, phase) => { throw new BrowserError(code, message, phase); };
const object = value => value && typeof value === 'object' && !Array.isArray(value);
const string = (value, max = 128) => typeof value === 'string' && value.length > 0 && value.length <= max;
const id = value => typeof value === 'string' && /^[a-zA-Z0-9_-]{1,80}$/.test(value);
const roles = new Set(['textbox', 'button', 'link', 'combobox', 'checkbox', 'radio', 'region', 'main', 'group', 'dialog', 'form', 'heading']);

function target(value, allowUnnamed = false) {
  if (!object(value) || !roles.has(value.role) || !(string(value.name, 512) || allowUnnamed && value.name === '')) fail('INVALID_REQUEST', tr('目标需要受支持的role和准确名称。', 'The target needs a supported role and an exact name.'));
  return { role: value.role, name: value.name };
}

function findQueries(value) {
  if (!Array.isArray(value) || value.length < 1 || value.length > 8 || value.some(query => !string(query, 128) || !query.trim())) {
    fail('INVALID_REQUEST', tr('queries需要1至8个非空关键词，每个不超过128字；按字面量查找，不接受正则表达式。', 'queries needs 1 to 8 non-empty keywords, each at most 128 characters; they are matched literally, not as regular expressions.'));
  }
  return value.map(query => query.trim());
}

function url(value) {
  try {
    const parsed = new URL(value);
    if (!['http:', 'https:'].includes(parsed.protocol) || parsed.username || parsed.password) throw new Error();
    return parsed.href;
  } catch { fail('INVALID_REQUEST', tr('只支持不带嵌入账号密码的HTTP/HTTPS网址。', 'Only HTTP/HTTPS URLs without embedded usernames or passwords are supported.')); }
}

function operation(value) {
  if (!object(value)) fail('INVALID_REQUEST', tr('缺少operation。', 'Missing operation.'));
  if (value.type === 'navigate') return { type: value.type, url: url(value.url) };
  if (value.type === 'click') return { type: value.type, target: target(value.target) };
  if (value.type === 'fill_form' && Array.isArray(value.fields) && value.fields.length > 0 && value.fields.length <= 32) {
    return { type: value.type, fields: value.fields.map(field => {
      const locator = target(field);
      if (locator.role !== 'textbox' || typeof field.value !== 'string' || Buffer.byteLength(field.value) > 8192) {
        fail('INVALID_REQUEST', tr('最小版批量填写只支持textbox，单字段不超过8 KiB。', 'This version only fills textbox fields, at most 8 KiB each.'));
      }
      return { ...locator, value: field.value };
    }) };
  }
  fail('UNSUPPORTED_OPERATION', tr('最小版仅支持navigate、fill_form和click，不接受JS/CDP或原生输入。', 'This version only supports navigate, fill_form and click; it does not accept JS/CDP or native input.'));
}

export function snapshotPart(observation, cursor = 0) {
  const bytes = Buffer.from(observation.text);
  if (!Number.isInteger(cursor) || cursor < 0 || cursor > bytes.length || (cursor < bytes.length && (bytes[cursor] & 0xc0) === 0x80)) {
    fail('INVALID_REQUEST', tr('无效的观察游标。', 'Invalid observation cursor.'));
  }
  let end = Math.min(bytes.length, cursor + 8192);
  while (end < bytes.length && (bytes[end] & 0xc0) === 0x80) end--;
  return { observationId: observation.id, pageId: observation.pageId, documentId: observation.documentId,
    snapshot: bytes.subarray(cursor, end).toString(), nextCursor: end < bytes.length ? end : null, totalBytes: bytes.length };
}

export class Broker {
  constructor({ home, provider, controlToken, capacity = readCapacity, maxReceipts = 1000 }) {
    this.home = home;
    this.provider = provider;
    this.controlToken = controlToken;
    this.capacity = capacity;
    this.slotWaiters = new Set();
    this.maxReceipts = maxReceipts;
    this.epoch = randomUUID();
    this.tasks = new Map();
    this.receipts = new Map();
    this.recovery = [];
    this.saves = Promise.resolve();
    this.stopping = false;
    // A late page the provider has finally closed returns its slot to waiting opens at once.
    if (provider && typeof provider === 'object') provider.onFreed = () => this.releaseSlot();
  }

  async init() {
    try {
      const state = JSON.parse(await readFile(join(this.home, 'state.json'), 'utf8'));
      if (state.version !== 1 || !Array.isArray(state.tasks) || !Array.isArray(state.recovery)) throw new Error('version');
      for (const receipt of (state.receipts ?? []).slice(-this.maxReceipts)) {
        this.receipts.set(`${receipt.result.task}/${receipt.requestId}`, receipt);
      }
      // A disconnected worker cannot restore its incognito pages or replay a request.
      this.recovery = [...state.recovery, ...state.tasks.map(task => ({ task: task.id,
        pending: task.pending ? { ...task.pending, phase: task.pending.phase === 'dispatched' ? 'outcome_unknown' : task.pending.phase } : null,
        previousEpoch: state.epoch, state: 'connection_lost' }))];
      if (this.recovery.length > MAX_RECOVERY) fail('STATE_INVALID', tr('恢复记录超出任务上限，请保留原记录检查。', 'The recovery records exceed the task limit; keep the original records and check them.'));
    } catch (error) {
      if (error.code !== 'ENOENT') throw error;
    }
    await this.persist();
  }

  persist() {
    const data = JSON.stringify({ version: 1, epoch: this.epoch, tasks: [...this.tasks.values()].map(task => ({
      id: task.id, pageId: task.resource?.pageId ?? null, state: task.state, pending: task.pending,
    })), recovery: this.recovery, receipts: [...this.receipts.values()].map(({ digest, ...receipt }) => receipt) });
    const save = this.saves.then(async () => {
      const temporary = join(this.home, `state-${randomUUID()}.tmp`);
      await writeFile(temporary, data, { mode: 0o600 });
      await rename(temporary, join(this.home, 'state.json'));
    });
    this.saves = save.catch(() => {}); // The caller still receives the failure; later explicit saves may recover.
    return save;
  }

  control(request) {
    const supplied = Buffer.from(typeof request.controlToken === 'string' ? request.controlToken : '');
    const actual = Buffer.from(this.controlToken);
    if (supplied.length !== actual.length || !timingSafeEqual(supplied, actual)) fail('CONTROL_REQUIRED', tr('需要本人控制入口，Agent不能自行确认释放或未知结果。', 'This needs the owner control entry; an agent cannot confirm a release or an unknown result by itself.'));
  }

  task(request) {
    const task = this.tasks.get(request.task);
    if (!task) fail('TASK_NOT_FOUND', tr('没有这个任务；重启后旧任务只能核对，不能自动续写。', 'No such task; after a restart, old tasks can only be checked, not continued automatically.'));
    return task;
  }

  actor(task, request) {
    const actor = task.actors.get(request.actorId);
    if (!actor) fail('ACTOR_INVALID', tr('执行实例不属于本任务，请重新登记。', 'This actor does not belong to the task; register again.'));
    return actor;
  }

  lease(task, request, active = true) {
    this.actor(task, request);
    if (request.lease?.epoch !== this.epoch || request.lease?.generation !== task.generation || task.owner !== request.actorId) {
      fail('STALE_LEASE', tr('操作权已交给其他执行者，旧请求未派发。', 'Control was handed to another actor; the old request was not dispatched.'));
    }
    if (active && task.state !== 'active') fail('TASK_PAUSED', tr('任务已暂停或正在交接，未派发新动作。', 'The task is paused or being handed over; no new action was dispatched.'));
  }

  // A release in progress is marked by task.disposal, independent of task.state: a call that was still
  // running when the owner forced the release may finish meanwhile, and its outcome must neither reopen the
  // task to other requests nor be lost if the release fails.
  notDisposing(task) {
    if (task.disposal) fail('BUSY', tr('任务正在释放，先等待结果。', 'The task is being released; wait for the result first.'));
  }

  // Where a finishing call moves the task. During a release this is kept for the rollback instead.
  settle(task, state) {
    if (task.disposal) task.disposal.state = state;
    else if (task.state !== 'disposed') task.state = state;
  }

  // Removes exactly this task, never a newer one that reuses its id.
  remove(task) {
    if (this.tasks.get(task.id) === task) this.tasks.delete(task.id);
  }

  summary(task) {
    return { task: task.id, state: task.state, pageId: task.resource?.pageId ?? null, loaded: task.resource?.loaded ?? null,
      owner: task.owner ? task.actors.get(task.owner)?.label : null, generation: task.generation,
      inFlight: task.inFlight, pendingRequestId: task.pending?.requestId ?? null,
      queue: task.queue.map(actor => ({ actorId: actor, label: task.actors.get(actor)?.label })) };
  }

  handoff(task) {
    task.owner = task.queue.shift() ?? null;
    task.generation++;
    task.state = 'active';
    if (task.resource) task.resource.observation = null;
    this.notify(task);
  }

  ownership(task, actorId) {
    return { acquired: true, task: task.id, pageId: task.resource.pageId, lease: { epoch: this.epoch, generation: task.generation } };
  }

  notify(task) {
    for (const [actorId, waiter] of task.waiters) {
      if (task.state === 'active' && task.owner === actorId) waiter.finish(this.ownership(task, actorId));
      else if (!['active', 'draining'].includes(task.state) || !task.queue.includes(actorId) && task.owner !== actorId) {
        waiter.finish({ acquired: false, queued: false, ...this.summary(task) });
      }
    }
  }

  // Pages the provider is still closing after a failed open also hold memory, so they keep their slot
  // until the browser confirms they are gone.
  used() { return this.tasks.size + this.recovery.length + (this.provider.lingering?.size ?? 0); }

  // Waits until this machine has room for one more task environment, then records the task as 'opening'
  // before returning. The check and the insert happen with no await in between: several waiters woken by
  // one release resume in separate microtasks, and each must see the slots the earlier ones took.
  async reserveSlot(request) {
    const deadline = Date.now() + (request.wait === false ? 0 : SLOT_WAIT);
    for (;;) {
      if (this.stopping) fail('SERVICE_STOPPING', tr('网页服务正在停止，未打开新任务。', 'The web service is stopping; no new task was opened.'));
      if (this.tasks.has(request.task) || this.recovery.some(task => task.task === request.task)) fail('TASK_EXISTS', tr('任务已存在，不能覆盖页面或未核对记录。', 'The task already exists; its page or unchecked records cannot be overwritten.'));
      this.provider.sweep?.(); // Retry closing late pages whose close failed; each holds a slot until closed.
      const capacity = this.capacity();
      if (this.used() < capacity.limit) {
        const task = { id: request.task, actors: new Map(), owner: null, generation: 0, queue: [], waiters: new Map(), state: 'opening', pending: null, inFlight: true, resource: null };
        this.tasks.set(task.id, task);
        return task;
      }
      const left = deadline - Date.now();
      if (left <= 0) fail('CAPACITY_REACHED', tr(`本机当前最多同时${capacity.limit}个任务环境，已满；等任务释放后再打开。`, `This machine allows at most ${capacity.limit} task environments at once and all are in use; open again after a task is released.`));
      // Memory may also free up without a release, so recheck periodically.
      await new Promise(resolve => {
        const waiter = () => { clearTimeout(timer); this.slotWaiters.delete(waiter); resolve(); };
        const timer = setTimeout(waiter, Math.min(left, 2000));
        this.slotWaiters.add(waiter);
      });
    }
  }

  releaseSlot() { for (const waiter of [...this.slotWaiters]) waiter(); }

  async request(request) {
    try {
      if (!object(request) || !string(request.method, 64)) fail('INVALID_REQUEST', tr('需要JSON对象和method。', 'Needs a JSON object with a method.'));
      return { ok: true, result: await this.dispatch(request) };
    } catch (error) {
      if (error instanceof BrowserError) return { ok: false, error: { code: error.code, message: error.message, phase: error.phase } };
      // Provider errors can contain field contents/URLs. Never forward or persist raw errors.
      return { ok: false, error: { code: 'RUNTIME_ERROR', message: tr('运行失败；先查看任务状态，修改动作不要自动重试。', 'The run failed; check the task status first and do not retry changing actions automatically.'), phase: 'outcome_unknown' } };
    }
  }

  // Status must always fit in one answer (MAX_RESULT, envelope included), or the person is locked out of the
  // very view meant for checking. When the full view does not fit, whole entries (tasks, then recovery
  // records, each with its queue shortened) are packed into pages: truncated:true, and nextCursor gives the
  // next page as status {cursor}. status with a task gives that task in full.
  status(request) {
    let tasks = [...this.tasks.values()];
    if (request.task !== undefined) {
      if (!id(request.task)) fail('INVALID_REQUEST', tr('task使用1到80位字母、数字、下划线或短横线。', 'task must be 1 to 80 letters, digits, underscores or hyphens.'));
      tasks = tasks.filter(task => task.id === request.task);
    }
    const cleanup = this.provider.cleanup?.() ?? [];
    const base = { version: 1, epoch: this.epoch, mode: 'headless-owned-contexts',
      capacity: { ...this.capacity(), used: this.used(), waiting: this.slotWaiters.size },
      // Pages left over from failed opens that still hold a slot until the browser confirms they closed.
      ...(cleanup.length ? { cleanup: cleanup.slice(0, 32), cleanupCount: cleanup.length } : {}),
      coverage: tr('仅管理本入口创建的独立任务页，不管理本人浏览器或外部工具。', 'Manages only the separate task pages created through this entry, not your own browser or outside tools.') };
    const recovery = request.task === undefined ? this.recovery : this.recovery.filter(task => task.task === request.task);
    const full = { ...base, tasks: tasks.map(task => this.summary(task)), recovery };
    const budget = MAX_RESULT - Buffer.byteLength('{"ok":true,"result":}\n') - 16;
    const size = value => Buffer.byteLength(JSON.stringify(value));
    if (request.cursor === undefined && size(full) <= budget) return full;
    const entries = [...full.tasks.map(summary => ['tasks', { ...summary, queue: summary.queue.slice(0, 3), queueLength: summary.queue.length }]),
      ...recovery.map(record => ['recovery', record])];
    const cursor = request.cursor ?? 0;
    if (!Number.isSafeInteger(cursor) || cursor < 0 || cursor > entries.length) fail('INVALID_REQUEST', tr('无效的状态游标。', 'Invalid status cursor.'));
    const page = { ...base, truncated: true,
      note: tr('状态过长，已分页；用status加cursor取下一页，或加task查看单个任务的完整状态。', 'The status is too long and was split into pages; use status with cursor for the next page, or with a task to see one task in full.'),
      total: { tasks: full.tasks.length, recovery: recovery.length }, cursor, nextCursor: Number.MAX_SAFE_INTEGER, tasks: [], recovery: [] };
    let used = size(page);
    let next = cursor;
    for (; next < entries.length; next++) {
      const [list, entry] = entries[next];
      const cost = size(entry) + 1; // plus the separating comma
      if (used + cost > budget) break;
      page[list].push(entry);
      used += cost;
    }
    if (next === cursor && next < entries.length) {
      // A single entry too large even alone (very long labels): keep its identity and state only.
      const [list, entry] = entries[next];
      page[list].push(list === 'tasks' ? { task: entry.task, state: entry.state, inFlight: entry.inFlight, queueLength: entry.queueLength }
        : { task: entry.task, state: entry.state });
      next++;
    }
    page.nextCursor = next < entries.length ? next : null;
    return page;
  }

  async dispatch(request) {
    if (request.method === 'status') return this.status(request);
    if (request.method === 'open') {
      if (!id(request.task)) fail('INVALID_REQUEST', tr('task使用1到80位字母、数字、下划线或短横线。', 'task must be 1 to 80 letters, digits, underscores or hyphens.'));
      const destination = url(request.url);
      const task = await this.reserveSlot(request);
      try {
        await this.persist();
        try { task.resource = await this.provider.open(destination); } catch (error) {
          if (error.resource) {
            // The page could neither be set up nor closed. It is still live in the browser, so the task keeps
            // it and its slot until the person releases it.
            task.resource = error.resource;
            task.state = 'paused';
            task.inFlight = false;
            await this.persist().catch(() => {});
            fail('DISPOSE_FAILED', tr('任务页未能建好，也未能关闭；已保留该页和额度，请由本人释放。', 'The task page could not be set up or closed; the page and its slot are kept. The owner should release it.'), 'outcome_unknown');
          }
          throw error;
        }
        task.state = 'active';
        task.inFlight = false;
        await this.persist();
        return this.summary(task);
      } catch (error) {
        if (error instanceof BrowserError && error.code === 'DISPOSE_FAILED' && task.resource) throw error;
        if (task.resource) {
          task.state = 'paused';
          task.inFlight = false;
          fail('STORAGE_ERROR', tr('任务页已创建，但状态保存失败；保留该页和额度，修复存储后核对或释放。', 'The task page was created, but saving its state failed; the page and its slot are kept. Fix storage, then check or release it.'), 'outcome_unknown');
        }
        this.remove(task);
        this.releaseSlot();
        await this.persist();
        throw error;
      }
    }
    if (request.method === 'cleanup') {
      // The owner asks to retry closing leftover pages from failed opens now (also retried while opens wait).
      this.control(request);
      this.provider.sweep?.();
      return { cleanup: (this.provider.cleanup?.() ?? []).slice(0, 32), used: this.used() };
    }
    if (request.method === 'resolve_lost') {
      this.control(request);
      if (!['checked', 'abandon_unknown'].includes(request.outcome)) fail('INVALID_REQUEST', tr('须明确选择checked或abandon_unknown。', 'Choose checked or abandon_unknown explicitly.'));
      const index = this.recovery.findIndex(task => task.task === request.task);
      if (index < 0) fail('TASK_NOT_FOUND', tr('没有这个待核对的旧任务。', 'No such old task waiting to be checked.'));
      this.recovery.splice(index, 1);
      this.releaseSlot();
      await this.persist();
      return { task: request.task, resolved: true, outcome: request.outcome, replayed: false, pagesRestored: false };
    }
    if (request.method === 'receipt') {
      const receipt = this.receipts.get(`${request.task}/${request.requestId}`);
      if (request.controlToken) this.control(request);
      else {
        this.actor(this.task(request), request);
        if (receipt && receipt.actorId !== request.actorId) fail('ACTOR_INVALID', tr('不能读取另一执行者的动作回执。', 'Cannot read another actor\'s action receipt.'));
      }
      return receipt ? { known: true, ...receipt.result } : { known: false, message: tr('记录不存在或已轮转，不能据此判断原动作未执行。', 'The record does not exist or was rotated out; this does not mean the original action did not run.') };
    }

    const task = this.task(request);
    if (request.method === 'join') {
      if (!string(request.label, 64)) fail('INVALID_REQUEST', tr('需要64字以内的执行者名称。', 'Needs an actor name of at most 64 characters.'));
      if (task.actors.size >= 32) fail('CAPACITY_REACHED', tr('本任务登记实例已满。', 'This task has no room for more actors.'));
      const actorId = randomUUID();
      task.actors.set(actorId, { label: request.label, sequence: 0 });
      return { task: task.id, actorId, label: request.label };
    }
    if (request.method === 'claim') {
      this.actor(task, request);
      if (!['active', 'draining'].includes(task.state)) fail('TASK_PAUSED', tr('任务未准备好，先查看状态。', 'The task is not ready; check its status first.'));
      if (!task.owner && task.state === 'active') { task.owner = request.actorId; task.generation++; }
      if (task.owner !== request.actorId) {
        if (!task.queue.includes(request.actorId)) task.queue.push(request.actorId);
        return { acquired: false, queued: true, position: task.queue.indexOf(request.actorId) + 1, ...this.summary(task) };
      }
      if (task.state === 'draining') fail('TASK_PAUSED', tr('原执行者正在交回操作权，不能重新开始动作。', 'The previous actor is handing back control; actions cannot start again yet.'));
      return this.ownership(task, request.actorId);
    }
    if (request.method === 'wait') {
      const claimed = await this.dispatch({ ...request, method: 'claim' });
      if (claimed.acquired) return claimed;
      if (task.waiters.has(request.actorId)) fail('BUSY', tr('本执行者已有一个等待请求。', 'This actor already has a waiting request.'));
      return new Promise(resolve => {
        const finish = result => { clearTimeout(timer); task.waiters.delete(request.actorId); resolve(result); };
        const timer = setTimeout(() => finish({ acquired: false, queued: true, ...this.summary(task), reason: 'wait_timeout' }), 30000);
        task.waiters.set(request.actorId, { finish });
        this.notify(task);
      });
    }
    if (request.method === 'cancel_wait') {
      this.actor(task, request);
      task.queue = task.queue.filter(actor => actor !== request.actorId);
      this.notify(task);
      return this.summary(task);
    }
    if (request.method === 'yield' || request.method === 'handoff') {
      if (request.method === 'handoff') {
        this.control(request);
        if (!['active', 'draining'].includes(task.state)) fail('TASK_PAUSED', tr('先核对暂停任务，再转交操作权。', 'Check the paused task before handing over control.'));
      } else this.lease(task, request);
      this.notDisposing(task);
      task.state = 'draining';
      if (!task.inFlight) this.handoff(task);
      await this.persist();
      return this.summary(task);
    }
    if (request.method === 'pause') {
      this.control(request);
      this.notDisposing(task);
      task.state = 'paused';
      this.notify(task);
      await this.persist();
      return this.summary(task);
    }
    if (request.method === 'resume') {
      this.control(request);
      this.notDisposing(task);
      if (task.inFlight) fail('BUSY', tr('原调用仍在途，不能恢复写入。', 'The earlier call is still in flight; writing cannot resume.'));
      if (task.state !== 'paused' || !['checked', 'abandon_unknown'].includes(request.outcome)) fail('INVALID_REQUEST', tr('只可在暂停且明确核对/处置后恢复。', 'Resume only works on a paused task after it is explicitly checked or abandoned.'));
      task.pending = null;
      task.state = 'active';
      task.generation++;
      if (task.resource) task.resource.observation = null;
      await this.persist();
      return { ...this.summary(task), outcome: request.outcome, replayed: false };
    }
    if (request.method === 'close') {
      // The current lease holder may release its own finished task; only the person can settle unknown results.
      const byControl = request.controlToken !== undefined;
      if (byControl) this.control(request);
      else this.lease(task, request, false);
      if (request.discard !== true) fail('CONFIRM_DISCARD', tr('释放会关闭本任务全部页面；请明确discard:true。', 'Releasing closes every page of this task; pass discard:true explicitly.'));
      // The owner may force a release while a call is still in flight (a page stuck in a script); closing the
      // page ends that call. A task that is still opening has no page to close yet.
      this.notDisposing(task);
      const force = byControl && request.force === true && task.state !== 'opening';
      if (task.inFlight && !force) fail('BUSY', tr('原调用仍在途，先等待结果；本人可用force:true强制释放。', 'The earlier call is still in flight; wait for its result first. The owner can force the release with force:true.'));
      if (task.pending && !byControl) fail('REVIEW_REQUIRED', tr('有未知结果，须由本人核对后释放。', 'There is an unknown result; the owner must check it before releasing.'));
      if (task.pending && !['checked', 'abandon_unknown'].includes(request.outcome)) fail('REVIEW_REQUIRED', tr('未知结果须先明确核对或处置。', 'The unknown result must be explicitly checked or abandoned first.'));
      // inFlight belongs to the call that may still be running (on a forced close) and is left for that call
      // to clear, so a rollback cannot resurrect a finished call.
      const disposal = { state: task.state };
      task.disposal = disposal;
      task.state = 'disposing';
      try {
        await this.persist();
        await this.provider.close(task.resource);
      } catch (error) {
        // Not closed: go back to where the task was, or to where a call that ended meanwhile moved it
        // (paused after an unknown write), so it can be checked or released again.
        task.disposal = null;
        task.state = disposal.state;
        this.notify(task);
        if (task.state === 'draining' && !task.inFlight) this.handoff(task);
        throw error;
      }
      task.disposal = null;
      task.state = 'disposed';
      this.notify(task);
      this.remove(task);
      this.releaseSlot();
      await this.persist();
      return { task: task.id, disposed: true, remainingTasks: this.tasks.size };
    }
    if (request.method === 'observe' || request.method === 'inspect' || request.method === 'find') {
      if (request.method === 'inspect') this.control(request);
      else this.lease(task, request);
      this.notDisposing(task);
      if (task.inFlight) fail('BUSY', tr('原页面调用未结束，暂不可观察。', 'The earlier page call has not finished; observing is not possible yet.'));
      if (!task.resource) fail('TASK_NOT_READY', tr('页面尚未准备好。', 'The page is not ready yet.'));
      if (request.cursor !== undefined) {
        if (request.method === 'find') fail('INVALID_REQUEST', tr('关键词查找不使用观察游标，请缩小scope或细化关键词。', 'Keyword search does not use an observation cursor; narrow the scope or refine the keywords.'));
        if (task.resource.observation?.id !== request.observationId) fail('STALE_OBSERVATION', tr('观察版本已失效。', 'The observation is out of date.'));
        return { task: task.id, ...snapshotPart(task.resource.observation, request.cursor) };
      }
      // Landmarks such as <main> commonly have no accessible name. This only
      // relaxes read scope selection; click/fill targets still require names.
      const scope = request.scope === undefined ? null : target(request.scope, true);
      const queries = request.method === 'find' ? findQueries(request.queries) : null;
      task.inFlight = true;
      try {
        if (queries) {
          // Reading excerpts never provides or preserves permission to act on a snapshot.
          task.resource.observation = null;
          return { task: task.id, pageId: task.resource.pageId, ...await this.provider.find(task.resource, queries, scope) };
        }
        const observation = await this.provider.observe(task.resource, scope);
        return { task: task.id, ...snapshotPart(observation) };
      } catch (error) {
        if (error instanceof BrowserError) throw error;
        // Reading changes nothing on the site; a timeout here is an ordinary failure, not an unknown result.
        fail('READ_FAILED', tr('读取失败：范围不存在或页面仍在加载。可去掉scope、稍后再读或换页。', 'Read failed: the scope does not exist or the page is still loading. Drop the scope, read again later, or go to another page.'), 'not_dispatched');
      } finally {
        task.inFlight = false;
        if (task.state === 'draining') this.handoff(task);
      }
    }
    if (request.method === 'act') {
      this.lease(task, request);
      this.notDisposing(task);
      const actor = this.actor(task, request);
      const op = operation(request.operation);
      if (!string(request.requestId, 128) || !Number.isSafeInteger(request.sequence) || request.sequence < 1) fail('INVALID_REQUEST', tr('动作需要requestId与递增的sequence。', 'Actions need a requestId and an increasing sequence.'));
      const digest = createHash('sha256').update(JSON.stringify(op)).digest('hex');
      const key = `${task.id}/${request.requestId}`;
      const previous = this.receipts.get(key);
      if (previous) {
        if (previous.actorId !== request.actorId || previous.digest !== digest || previous.sequence !== request.sequence) fail('REQUEST_ID_REUSED', tr('请求编号已被另一动作使用。', 'This requestId was already used by another action.'));
        return { ...previous.result, duplicate: true };
      }
      if (request.sequence !== actor.sequence + 1) fail('SEQUENCE_REUSED', tr('顺序号不连续或已执行，旧动作不会重新派发。', 'The sequence is out of order or already ran; old actions are not dispatched again.'));
      if (task.inFlight) fail('BUSY', tr('本任务正在执行另一调用。', 'This task is running another call.'));
      const observation = task.resource.observation;
      if (op.type !== 'navigate') {
        if (!observation || request.observationId !== observation.id) fail('STALE_OBSERVATION', tr('先观察当前页面，再用本次观察填写或点击。', 'Observe the current page first, then fill or click using that observation.'));
        for (const locator of op.type === 'fill_form' ? op.fields : [op.target]) {
          if (observation.targets.get(targetKey(locator)) !== 1) fail('TARGET_NOT_OBSERVED', tr('目标须在当前观察范围中出现一次；请缩小观察范围或使用准确名称。', 'The target must appear exactly once in the current observation; narrow the scope or use the exact name.'));
        }
      }
      const target = { pageId: task.resource.pageId, ...(op.type !== 'navigate' ? { documentId: observation.documentId } : {}) };
      const receipt = { task: task.id, requestId: request.requestId, operation: op.type, ...target };
      actor.sequence = request.sequence;
      task.inFlight = true;
      task.pending = { requestId: request.requestId, operation: op.type, actorId: request.actorId, sequence: request.sequence, phase: 'dispatched', ...target };
      try { await this.persist(); }
      catch {
        task.inFlight = false;
        this.settle(task, 'paused');
        this.notify(task);
        task.pending.phase = 'not_dispatched';
        fail('STORAGE_ERROR', tr('未能保存动作摘要，动作未派发。修复存储后核对再恢复。', 'Could not save the action summary; the action was not dispatched. Fix storage, check, then resume.'));
      }
      let result;
      try {
        await this.provider.act(task.resource, op);
        result = { ...receipt, phase: 'completed',
          ...(op.type === 'navigate' ? { loaded: task.resource.loaded } : {}) };
        task.pending = null;
      } catch (error) {
        task.resource.observation = null;
        if (op.type === 'navigate') {
          // A navigation only loads a page; it does not submit anything on the site, so a timeout or
          // refused page is an ordinary failure. The task stays active and the actor may go elsewhere.
          result = { ...receipt, phase: 'navigation_failed',
            ...(error instanceof BrowserError && error.code === 'ADDRESS_BLOCKED' ? { code: error.code, message: error.message } : {
              message: tr('页面没有响应或无法打开；任务仍可用，可跳到其他页面。', 'The page did not respond or could not be opened; the task is still usable and can go to another page.') }) };
          task.pending = null;
        } else if (error instanceof BrowserError && error.phase === 'not_dispatched') {
          result = { ...receipt, phase: 'not_dispatched', code: error.code, message: error.message };
          task.pending = null;
        } else {
          this.settle(task, 'paused');
          this.notify(task);
          task.pending.phase = 'outcome_unknown';
          result = { ...receipt, phase: 'outcome_unknown',
            message: tr('调用未正常结束，操作可能已生效或部分完成。核对后由本人恢复，不自动重试。', 'The call did not finish normally; the action may have taken effect fully or partly. The owner checks and resumes; nothing is retried automatically.') };
        }
      } finally { task.inFlight = false; }
      this.receipts.set(key, { requestId: request.requestId, actorId: request.actorId, sequence: request.sequence, digest, result });
      while (this.receipts.size > this.maxReceipts) {
        const removable = [...this.receipts.keys()].find(key => ![...this.tasks.values()].some(task => `${task.id}/${task.pending?.requestId}` === key));
        if (!removable) break;
        this.receipts.delete(removable);
      }
      if (task.state === 'draining') this.handoff(task);
      await this.persist();
      return result;
    }
    fail('UNSUPPORTED_METHOD', tr('不支持这个方法。', 'Unsupported method.'));
  }
}
