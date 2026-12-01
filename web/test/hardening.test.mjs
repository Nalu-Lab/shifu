// Concurrency, timeout and recovery: slot reservation, hung pages, failed connections, large status, the
// run lock and the sysctl fallback. Most run without a browser; the last ones need SHIFU_TEST_CONNECTOR.
import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { mkdtemp, rm, readFile, writeFile, utimes, lstat } from 'node:fs/promises';
import { join } from 'node:path';
import { tmpdir } from 'node:os';
import os from 'node:os';
import net from 'node:net';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { randomUUID } from 'node:crypto';
import { Broker, MAX_RESULT } from '../broker.mjs';
import { BrowserError, PlaywrightProvider } from '../playwright.mjs';
import { createService, call } from '../service.mjs';
import { fixture } from './fixture.mjs';

const connector = process.env.SHIFU_TEST_CONNECTOR;
const connect = connector ? createRequire(import.meta.url)(connector).connect : null;
const required = { skip: !connect && '需要SHIFU_TEST_CONNECTOR指向共用无界面浏览器连接器；未执行真实浏览器测试。', timeout: 30000 };
const ok = response => { assert.equal(response.ok, true, JSON.stringify(response)); return response.result; };
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
const token = 'c'.repeat(64);
const url = 'http://127.0.0.1:9/';

// Opens take a moment, as a real page does, and count how many are open at once.
function fakeProvider() {
  const provider = { live: 0, peak: 0,
    async open() { provider.live++; provider.peak = Math.max(provider.peak, provider.live); await sleep(5); return { pageId: randomUUID(), observation: null }; },
    async close() { provider.live--; } };
  return provider;
}

async function broker(provider, limit) {
  const home = await mkdtemp(join(tmpdir(), 'sf-h-'));
  const value = new Broker({ home, provider, controlToken: token, capacity: () => ({ limit, basis: { test: true } }) });
  await value.init();
  return { broker: value, request: request => value.request(request), done: () => rm(home, { recursive: true, force: true }) };
}

test('并发预留：一次释放唤醒多个等待者时不超额，同名任务不覆盖，不泄漏页面', { timeout: 20000 }, async () => {
  const provider = fakeProvider();
  const b = await broker(provider, 1);
  try {
    ok(await b.request({ method: 'open', task: 'a', url }));
    const waiting = ['b', 'c', 'd', 'b'].map(task => b.request({ method: 'open', task, url }));
    await sleep(20);
    assert.equal(b.broker.slotWaiters.size, 4);
    ok(await b.request({ method: 'close', task: 'a', controlToken: token, discard: true }));
    await sleep(50);
    assert(b.broker.tasks.size <= 1, `tasks: ${[...b.broker.tasks.keys()]}`);
    assert(provider.peak <= 1, `pages open at once: ${provider.peak}`);
    const results = Promise.all(waiting);
    let finished = false;
    void results.then(() => { finished = true; });
    while (!finished) {
      for (const task of [...b.broker.tasks.values()]) {
        if (task.state === 'active') ok(await b.request({ method: 'close', task: task.id, controlToken: token, discard: true }));
      }
      assert(provider.peak <= 1 && b.broker.tasks.size <= 1);
      await sleep(20);
    }
    const settled = await results;
    assert.deepEqual(settled.filter(r => r.ok).map(r => r.result.task).sort(), ['b', 'c', 'd']);
    assert.deepEqual(settled.filter(r => !r.ok).map(r => r.error.code), ['TASK_EXISTS']);
    for (const task of [...b.broker.tasks.keys()]) ok(await b.request({ method: 'close', task, controlToken: token, discard: true }));
    assert.equal(provider.live, 0);
  } finally { await b.done(); }
});

test('页面卡在脚本里：evaluate与CDP调用按时失败，任务不再一直在途，可释放', { timeout: 10000 }, async () => {
  const never = () => new Promise(() => {});
  const frame = { frameTree: { frame: { loaderId: 'L', id: 'F' } } };
  const hungPage = { page: { evaluate: never, url: () => url }, cdp: { send: async () => frame } };
  const hungCdp = { page: { evaluate: async () => false, url: () => url }, cdp: { send: never } };
  const provider = new PlaywrightProvider(null, { actionTimeout: 200 });
  for (const resource of [hungPage, hungCdp]) {
    await assert.rejects(provider.observe(resource), error => error.code === 'PAGE_UNRESPONSIVE' && error.phase === 'not_dispatched');
  }
  await assert.rejects(provider.find(hungCdp, ['x'], null), error => error.code === 'PAGE_UNRESPONSIVE');

  // Through the broker: the read fails in time, the task is free again and its actor can release it.
  class Hung extends PlaywrightProvider { async open() { return { ...hungPage, pageId: randomUUID(), observation: null }; } async close() {} }
  const b = await broker(new Hung(null, { actionTimeout: 200 }), 2);
  try {
    ok(await b.request({ method: 'open', task: 'hung', url }));
    const actorId = ok(await b.request({ method: 'join', task: 'hung', label: 'A' })).actorId;
    const { lease } = ok(await b.request({ method: 'claim', task: 'hung', actorId }));
    const read = await b.request({ method: 'observe', task: 'hung', actorId, lease });
    assert.equal(read.error.code, 'PAGE_UNRESPONSIVE');
    assert.equal(ok(await b.request({ method: 'status' })).tasks[0].inFlight, false);
    ok(await b.request({ method: 'close', task: 'hung', actorId, lease, discard: true }));
  } finally { await b.done(); }
});

test('本人可强制释放仍在途的任务；释放失败时任务回到原状态而不是卡在disposing', { timeout: 10000 }, async () => {
  let failClose = true;
  let finishRead;
  const provider = { ...fakeProvider(),
    async observe() { await new Promise(resolve => { finishRead = resolve; }); throw new Error('closed'); },
    async close() { if (failClose) throw new BrowserError('DISPOSE_FAILED', 'x', 'outcome_unknown'); } };
  const b = await broker(provider, 2);
  try {
    ok(await b.request({ method: 'open', task: 'busy', url }));
    const actorId = ok(await b.request({ method: 'join', task: 'busy', label: 'A' })).actorId;
    const { lease } = ok(await b.request({ method: 'claim', task: 'busy', actorId }));
    const read = b.request({ method: 'observe', task: 'busy', actorId, lease });
    await sleep(10);
    const close = { method: 'close', task: 'busy', controlToken: token, discard: true };
    assert.equal((await b.request(close)).error.code, 'BUSY');
    assert.equal((await b.request({ ...close, force: true, controlToken: 'wrong' })).error.code, 'CONTROL_REQUIRED');
    assert.equal((await b.request({ ...close, force: true })).error.code, 'DISPOSE_FAILED');
    const kept = b.broker.tasks.get('busy');
    assert.deepEqual([kept.state, kept.inFlight], ['active', true]);
    failClose = false;
    ok(await b.request({ ...close, force: true }));
    assert.equal(b.broker.tasks.size, 0);
    finishRead();
    assert.equal((await read).ok, false);
  } finally { await b.done(); }
});

test('连接失败或浏览器断开后不复用旧连接，下次重新连接', { timeout: 5000 }, async () => {
  let calls = 0;
  const handlers = [];
  const browser = { newBrowserCDPSession: async () => ({ send: async () => ({ userAgent: 'HeadlessChrome/1' }), detach: async () => {} }),
    on: (event, handler) => { if (event === 'disconnected') handlers.push(handler); }, isConnected: () => true, close: async () => {} };
  const provider = new PlaywrightProvider(async () => {
    if (++calls === 1) throw new BrowserError('CONNECTION_UNAVAILABLE', 'transient');
    return browser;
  }, { actionTimeout: 200 });
  await assert.rejects(provider.browser(), error => error.code === 'CONNECTION_UNAVAILABLE');
  assert.equal(await provider.browser(), browser);
  assert.equal(await provider.browser(), browser);
  assert.equal(calls, 2);
  for (const handler of handlers) handler();
  assert.equal(await provider.browser(), browser);
  assert.equal(calls, 3);

  // A connection that never answers the version check fails in time and is not kept either.
  const silent = { ...browser, newBrowserCDPSession: () => new Promise(() => {}) };
  let attempts = 0;
  const stuck = new PlaywrightProvider(async () => (++attempts === 1 ? silent : browser), { actionTimeout: 200 });
  await assert.rejects(stuck.browser(), error => error.code === 'CONNECTION_UNAVAILABLE');
  assert.equal(await stuck.browser(), browser);
});

test('任务和排队者很多时status仍能返回：截短并标记，按task可查完整状态', { timeout: 20000 }, async () => {
  const home = await mkdtemp(join(tmpdir(), 'sf-st-'));
  const service = await createService({ home, connect: async () => { throw new Error('不应连接'); }, capacity: () => ({ limit: 32, basis: { test: true } }) });
  Object.assign(service.provider, fakeProvider());
  try {
    const label = '很长的执行者名称'.repeat(8);
    for (let i = 0; i < 8; i++) {
      const task = `t${i}`;
      ok(await call(home, { method: 'open', task, url }));
      for (let j = 0; j < 32; j++) {
        const actorId = ok(await call(home, { method: 'join', task, label })).actorId;
        ok(await call(home, { method: 'claim', task, actorId }));
      }
    }
    const status = ok(await call(home, { method: 'status' }));
    assert.equal(status.truncated, true);
    assert.equal(status.tasks.length, 8);
    assert.equal(status.tasks[0].queueLength, 31);
    assert.equal(status.capacity.used, 8);
    const one = ok(await call(home, { method: 'status', task: 't3' }));
    assert.equal(one.truncated, undefined);
    assert.deepEqual([one.tasks.length, one.tasks[0].task, one.tasks[0].queue.length], [1, 't3', 31]);
    assert(Buffer.byteLength(JSON.stringify(status)) < MAX_RESULT);
    for (let i = 0; i < 8; i++) ok(await call(home, { method: 'close', task: `t${i}`, controlToken: service.controlToken, discard: true }));
  } finally { await service.close(); await rm(home, { recursive: true, force: true }); }
});

async function deadPid(socketPath) {
  // A process that held the socket and died without cleaning up, as after a crash or SIGKILL.
  const child = spawn(process.execPath, ['-e', `require('net').createServer().listen(${JSON.stringify(socketPath)}, () => console.log('up'))`], { stdio: ['ignore', 'pipe', 'inherit'] });
  await once(child.stdout, 'data');
  const exited = once(child, 'exit');
  child.kill('SIGKILL');
  await exited;
  return child.pid;
}

test('运行锁：旧进程留下的锁和socket只被一个新服务接管；空锁文件不再永久阻止启动', { timeout: 20000 }, async () => {
  const home = await mkdtemp(join(tmpdir(), 'sf-lock-'));
  const lockPath = join(home, 'runtime.lock');
  const socketPath = join(home, 'browser.sock');
  const options = { home, connect: async () => { throw new Error('不应连接'); } };
  try {
    for (let round = 0; round < 5; round++) {
      const pid = await deadPid(socketPath);
      assert((await lstat(socketPath)).isSocket());
      await writeFile(lockPath, JSON.stringify({ kind: 'shifu-browser-v1', pid, nonce: randomUUID() }));
      const started = await Promise.allSettled([createService(options), createService(options), createService(options)]);
      const winners = started.filter(result => result.status === 'fulfilled').map(result => result.value);
      assert.equal(winners.length, 1, started.map(result => result.reason?.message).join(' | '));
      // The one that won still owns the lock and a live socket.
      assert.equal(ok(await call(home, { method: 'status' })).epoch, winners[0].broker.epoch);
      await winners[0].close();
    }

    // A lock emptied by a crash mid-write: refused while it could still be someone starting, then taken over.
    await writeFile(lockPath, '');
    await assert.rejects(createService(options), /正在启动|is starting/);
    const old = new Date(Date.now() - 60000);
    await utimes(lockPath, old, old);
    const service = await createService(options);
    assert.equal(JSON.parse(await readFile(lockPath, 'utf8')).pid, process.pid);
    await service.close();
    await assert.rejects(lstat(lockPath), { code: 'ENOENT' });
  } finally { await rm(home, { recursive: true, force: true }); }
});

test('stop之后不再打开新任务，调用方提前断开也照常停止', { timeout: 10000 }, async () => {
  const home = await mkdtemp(join(tmpdir(), 'sf-stop-'));
  const service = await createService({ home, connect: async () => { throw new Error('不应连接'); } });
  Object.assign(service.provider, fakeProvider());
  try {
    // The caller sends stop and hangs up at once, before the answer is written.
    const socket = net.connect(service.socketPath);
    socket.on('error', () => {});
    await once(socket, 'connect');
    socket.write(JSON.stringify({ method: 'stop', controlToken: service.controlToken }) + '\n', () => socket.destroy());
    await once(socket, 'close');
    await service.closed;
    await assert.rejects(call(home, { method: 'open', task: 'late', url }), error => error.phase === 'not_dispatched');
    assert.equal(service.broker.tasks.size, 0);
  } finally { await rm(home, { recursive: true, force: true }); }
});

test('sysctl缺失或输出异常时回退到空闲内存，不让服务失败', { timeout: 5000 }, async () => {
  const { availableMemory } = await import('../capacity.mjs');
  assert.equal(typeof availableMemory, 'function');
  assert.equal(availableMemory({ platform: 'darwin', read: () => '50\n' }), os.totalmem() / 2);
  for (const read of [() => { throw Object.assign(new Error('missing'), { code: 'ENOENT' }); }, () => 'garbage', () => '0']) {
    const value = availableMemory({ platform: 'darwin', read });
    assert(Number.isFinite(value) && value > 0 && value <= os.totalmem());
  }
  assert(availableMemory({ platform: 'linux', read: () => { throw new Error('not used'); } }) > 0);
});

async function realService(options = {}) {
  const home = await mkdtemp(join(tmpdir(), 'sf-r-'));
  const web = await fixture();
  const service = await createService({ home, connect, ...options });
  return { home, web, service, request: value => call(home, value),
    cleanup: async () => { await service.close(); await web.close(); await rm(home, { recursive: true, force: true }); } };
}

test('真实页死循环：读取按时失败、任务不再在途，释放后服务可停止', required, async () => {
  const s = await realService({ providerOptions: { actionTimeout: 800, navigationTimeout: 5000 } });
  try {
    ok(await s.request({ method: 'open', task: 'loop', url: s.web.url + 'hang' }));
    const actorId = ok(await s.request({ method: 'join', task: 'loop', label: 'A' })).actorId;
    const { lease } = ok(await s.request({ method: 'claim', task: 'loop', actorId }));
    await sleep(600);
    for (const method of ['observe', 'find']) {
      const started = Date.now();
      const read = await s.request({ method, task: 'loop', actorId, lease, ...(method === 'find' ? { queries: ['按钮'] } : {}) });
      assert.equal(read.ok, false);
      assert(['PAGE_UNRESPONSIVE', 'READ_FAILED'].includes(read.error.code), JSON.stringify(read.error));
      assert(Date.now() - started < 5000);
    }
    assert.equal(ok(await s.request({ method: 'status' })).tasks[0].inFlight, false);
    ok(await s.request({ method: 'close', task: 'loop', actorId, lease, discard: true }));
    assert.equal(s.service.provider.owned.size, 0);
  } finally { await s.cleanup(); }
});

test('真实浏览器连接断开后，下一次open重新连接', required, async () => {
  const s = await realService();
  try {
    ok(await s.request({ method: 'open', task: 'first', url: s.web.url }));
    ok(await s.request({ method: 'close', task: 'first', controlToken: s.service.controlToken, discard: true }));
    const browser = await s.service.provider.connection;
    await browser.close(); // Only our connection; the shared browser server keeps running.
    const second = await s.request({ method: 'open', task: 'second', url: s.web.url });
    ok(second);
    assert.notEqual(await s.service.provider.connection, browser);
    ok(await s.request({ method: 'close', task: 'second', controlToken: s.service.controlToken, discard: true }));
  } finally { await s.cleanup(); }
});
