// The status extensions Shifu loads into Pi, StepFun's Pi runtime and opencode (integrations/). They live
// outside web/, but these tests run them under Node here, as CI already runs this folder's tests. Each is
// loaded the way Shifu writes it (the shifu path filled in), with a fake `shifu` that logs every hook, and
// shorter hook timeouts so a hung hook is shown in well under a second.
import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, readFile, writeFile, rm, chmod, copyFile } from 'node:fs/promises';
import { join } from 'node:path';
import { tmpdir } from 'node:os';
import { pathToFileURL, fileURLToPath } from 'node:url';
import v8 from 'node:v8';
import vm from 'node:vm';

const integrations = fileURLToPath(new URL('../../integrations/', import.meta.url));
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
const windows = process.platform === 'win32';

// Logs "<event> <stdin>" per hook; the event named in SHIFU_FAKE_HANG ignores SIGTERM and never exits by itself.
const FAKE = `#!/bin/sh
input=$(cat)
printf '%s %s\\n' "$3" "$input" >> "$SHIFU_FAKE_LOG"
if [ "$3" = "$SHIFU_FAKE_HANG" ]; then trap '' TERM; exec sleep 30; fi
`;

async function sandbox() {
  const dir = await mkdtemp(join(tmpdir(), 'sf-int-'));
  const bin = join(dir, 'shifu');
  await writeFile(bin, FAKE);
  await chmod(bin, 0o755);
  const log = join(dir, 'hooks.log');
  await writeFile(log, '');
  process.env.SHIFU_FAKE_LOG = log;
  delete process.env.SHIFU_FAKE_HANG;
  process.env.SHIFU_ID = 'agent-1';
  delete process.env.SHIFU_STATUS_OWNER;
  const lines = async () => (await readFile(log, 'utf8')).split('\n').filter(Boolean).map(line => {
    const space = line.indexOf(' ');
    return { event: line.slice(0, space), input: JSON.parse(line.slice(space + 1)) };
  });
  return { dir, bin, lines, cleanup: () => rm(dir, { recursive: true, force: true }) };
}

// Loads one integration file as Shifu installs it, with the hook timeouts shortened for the test.
async function load(box, source, name, extra = []) {
  let text = (await readFile(join(integrations, source), 'utf8'))
    .replace('"__SHIFU_BIN__"', JSON.stringify(box.bin))
    .replace('HOOK_TIMEOUT = 5000', 'HOOK_TIMEOUT = 200')
    .replace('KILL_GRACE = 2000', 'KILL_GRACE = 200');
  const file = join(box.dir, name);
  await writeFile(file, text);
  for (const [from, to] of extra) await copyFile(join(integrations, from), join(box.dir, to));
  return (await import(pathToFileURL(file).href + `?${Math.random()}`));
}

// A stand-in for Pi's extension API: records providers and handlers, and runs events the way Pi does.
function fakePi() {
  const handlers = new Map();
  const pi = { providers: [], on: (name, fn) => handlers.set(name, fn), registerProvider: (name) => pi.providers.push(name) };
  const ctx = { sessionManager: { getSessionFile: () => '/sessions/agent-1.jsonl' } };
  pi.emit = (name, event = {}) => handlers.get(name)?.(event, ctx);
  pi.handlers = handlers;
  return pi;
}

const piLike = [
  ['pi', 'pi/shifu-status.mjs', 'pi.mjs', []],
  ['stepfun', 'stepfun/extension.mjs', 'extension.mjs', [['stepfun/models.json', 'catalog.json']]],
];

for (const [label, source, name, extra] of piLike) {
  test(`${label}：assistant内容不是数组也照常发Stop；/new等不算结束；钩子按顺序`, { skip: windows, timeout: 20000 }, async () => {
    const box = await sandbox();
    process.env.SHIFU_STEPFUN_BIN = box.bin;
    try {
      const pi = fakePi();
      (await load(box, source, name, extra)).default(pi);
      if (label === 'stepfun') assert.deepEqual(pi.providers, ['stepfun']);
      await pi.emit('session_start');
      await pi.emit('agent_start');
      // A message with no content array (an aborted or failed turn) must not throw and drop the Stop.
      await pi.emit('agent_end', { messages: [{ role: 'user', content: 'hi' }, { role: 'assistant', errorMessage: 'rate limited' }] });
      await pi.emit('agent_end', { messages: [{ role: 'assistant', content: 'plain string reply' }] });
      await pi.emit('agent_end', { messages: [{ role: 'assistant', content: { not: 'an array' } }] });
      await pi.emit('agent_end', { messages: [{ role: 'assistant', content: [{ type: 'thinking' }, { type: 'text', text: 'done' }] }] });
      for (const reason of ['new', 'resume', 'fork']) await pi.emit('session_shutdown', { reason });
      // Fired without waiting, as Pi may: the queue still delivers them in order.
      const last = [pi.emit('agent_start'), pi.emit('session_shutdown', { reason: 'quit' })];
      await Promise.all(last);
      const events = await box.lines();
      assert.deepEqual(events.map(e => e.event),
        ['SessionStart', 'UserPromptSubmit', 'Stop', 'Stop', 'Stop', 'Stop', 'UserPromptSubmit', 'SessionEnd']);
      assert.equal(events[2].input.last_assistant_message, 'Error: rate limited');
      assert.equal(events[3].input.last_assistant_message, 'plain string reply');
      assert.equal(events[4].input.last_assistant_message, undefined);
      assert.equal(events[5].input.last_assistant_message, 'done');
      assert(events.every(e => e.input.session_id === '/sessions/agent-1.jsonl'));
    } finally { await box.cleanup(); delete process.env.SHIFU_STEPFUN_BIN; }
  });

  test(`${label}：会话开始的原因作为source传给Shifu（/resume 选中的会话有历史）`, { skip: windows, timeout: 20000 }, async () => {
    const box = await sandbox();
    process.env.SHIFU_STEPFUN_BIN = box.bin;
    try {
      const pi = fakePi();
      (await load(box, source, name, extra)).default(pi);
      await pi.emit('session_start', { reason: 'startup' });
      await pi.emit('session_start', { reason: 'resume', previousSessionFile: '/sessions/old.jsonl' });
      await pi.emit('session_start');
      const events = await box.lines();
      assert.deepEqual(events.map(e => [e.event, e.input.source]), [['SessionStart', 'startup'], ['SessionStart', 'resume'], ['SessionStart', undefined]]);
      assert(events.every(e => e.input.session_id === '/sessions/agent-1.jsonl'));
    } finally { await box.cleanup(); delete process.env.SHIFU_STEPFUN_BIN; }
  });

  test(`${label}：从Agent里再开的会话不回报状态`, { skip: windows }, async () => {
    const box = await sandbox();
    process.env.SHIFU_STEPFUN_BIN = box.bin;
    process.env.SHIFU_STATUS_OWNER = '1'; // The outer session's process, not this one.
    try {
      const pi = fakePi();
      (await load(box, source, name, extra)).default(pi);
      if (label === 'stepfun') assert.deepEqual(pi.providers, ['stepfun']); // The model provider still loads.
      assert.equal(pi.handlers.size, 0);
      assert.equal(process.env.SHIFU_STATUS_OWNER, '1');
    } finally { await box.cleanup(); delete process.env.SHIFU_STEPFUN_BIN; delete process.env.SHIFU_STATUS_OWNER; }
  });

  test(`${label}：钩子不理SIGTERM时到时SIGKILL，后面的钩子照常发出`, { skip: windows, timeout: 10000 }, async () => {
    const box = await sandbox();
    process.env.SHIFU_STEPFUN_BIN = box.bin;
    process.env.SHIFU_FAKE_HANG = 'UserPromptSubmit';
    try {
      const pi = fakePi();
      (await load(box, source, name, extra)).default(pi);
      const started = Date.now();
      await pi.emit('agent_start');
      await pi.emit('agent_end', { messages: [{ role: 'assistant', content: [{ type: 'text', text: 'after' }] }] });
      assert(Date.now() - started < 3000, `hooks took ${Date.now() - started} ms`);
      assert.deepEqual((await box.lines()).map(e => e.event), ['UserPromptSubmit', 'Stop']);
    } finally { await box.cleanup(); delete process.env.SHIFU_STEPFUN_BIN; delete process.env.SHIFU_FAKE_HANG; }
  });
}

async function opencode(box) {
  const { ShifuStatus } = await load(box, 'opencode/shifu-status.js', 'shifu-status.mjs');
  const plugin = await ShifuStatus();
  return { send: (type, properties) => plugin.event({ event: { type, properties } }) };
}

test('opencode：钩子不理SIGTERM时到时SIGKILL，后面的钩子照常发出', { skip: windows, timeout: 10000 }, async () => {
  const box = await sandbox();
  process.env.SHIFU_FAKE_HANG = 'SessionStart';
  try {
    const started = Date.now();
    const o = await opencode(box); // Sends SessionStart, which hangs.
    await o.send('session.status', { sessionID: 's1', status: { type: 'busy' } });
    while ((await box.lines()).length < 2 && Date.now() - started < 3000) await sleep(50);
    assert.deepEqual((await box.lines()).map(e => e.event), ['SessionStart', 'UserPromptSubmit']);
  } finally { await box.cleanup(); delete process.env.SHIFU_FAKE_HANG; }
});

test('opencode：不保留用户消息正文，删除的会话被清掉，Stop仍带最后的助手回复', { skip: windows, timeout: 60000 }, async () => {
  v8.setFlagsFromString('--expose-gc');
  const gc = vm.runInNewContext('gc');
  const box = await sandbox();
  try {
    const o = await opencode(box);
    gc();
    const before = process.memoryUsage().heapUsed;
    // 2000 prompts of 20 KB each (40 MB in all) in sessions that come and go.
    for (let i = 0; i < 2000; i++) {
      const sid = `s${i % 50}`;
      await o.send('message.updated', { info: { id: `u${i}`, sessionID: sid, role: 'user' } });
      await o.send('message.part.updated', { part: { id: `p${i}`, messageID: `u${i}`, sessionID: sid, type: 'text', text: Buffer.alloc(20000, 97 + (i % 26)).toString() } });
      if (i % 100 === 99) await o.send('session.deleted', { info: { id: `s${(i - 1) % 50}` } });
    }
    gc();
    const grown = process.memoryUsage().heapUsed - before;
    assert(grown < 8 * 1024 * 1024, `kept ${Math.round(grown / 1024 / 1024)} MB of prompt text`);

    await o.send('session.status', { sessionID: 'k', status: { type: 'busy' } });
    await o.send('message.updated', { info: { id: 'q', sessionID: 'k', role: 'user' } });
    await o.send('message.part.updated', { part: { id: 'qp', messageID: 'q', sessionID: 'k', type: 'text', text: 'the prompt' } });
    await o.send('message.part.updated', { part: { id: 'ap', messageID: 'a', sessionID: 'k', type: 'text', text: 'early part' } });
    await o.send('message.updated', { info: { id: 'a', sessionID: 'k', role: 'assistant' } });
    await o.send('message.part.updated', { part: { id: 'ap', messageID: 'a', sessionID: 'k', type: 'text', text: 'the answer' } });
    await o.send('session.idle', { sessionID: 'k' });
    let events = [];
    for (let i = 0; i < 40 && !events.some(e => e.event === 'Stop'); i++) { await sleep(50); events = await box.lines(); }
    assert.equal(events.find(e => e.event === 'Stop').input.last_assistant_message, 'the answer');
  } finally { await box.cleanup(); }
});

test('opencode：下一轮一句话没说就失败，报的是失败，不是上一轮的回复', { skip: windows, timeout: 10000 }, async () => {
  const box = await sandbox();
  try {
    const o = await opencode(box);
    const turn = async (say, end) => {
      await o.send('session.status', { sessionID: 's', status: { type: 'busy' } });
      await say();
      await o.send('session.status', { sessionID: 's', status: { type: 'busy' } }); // Again, while the turn goes on.
      if (end) await o.send('session.error', { sessionID: 's', error: end });
      await o.send('session.idle', { sessionID: 's' });
    };
    const says = (id, text) => async () => {
      await o.send('message.updated', { info: { id, sessionID: 's', role: 'assistant' } });
      await o.send('message.part.updated', { part: { id: `${id}-p`, messageID: id, sessionID: 's', type: 'text', text } });
    };
    await turn(says('a', 'Deployed.'));
    await turn(async () => {}, { name: 'APIError', data: { message: 'Unable to connect' } });
    await turn(async () => {});
    await turn(says('b', 'Deployed again.'));
    let stops = [];
    for (let i = 0; i < 60 && stops.length < 4; i++) { await sleep(50); stops = (await box.lines()).filter(e => e.event === 'Stop'); }
    assert.deepEqual(stops.map(e => e.input.last_assistant_message), ['Deployed.', 'Error: Unable to connect', undefined, 'Deployed again.']);
  } finally { await box.cleanup(); }
});
