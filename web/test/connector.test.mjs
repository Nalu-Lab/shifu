// The shared browser's port can be moved off 9339, so that a local run (scripts/dev/browser-tests.sh) never meets
// a browser another session started there. Loading the connector starts nothing: only `serve` does.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const connector = fileURLToPath(new URL('./ci-connector.cjs', import.meta.url));
// The children load Playwright: nothing inherited may make it write a log over a file or show a browser.
const baseEnv = () => {
  const env = { ...process.env, PWDEBUG: '0' };
  for (const name of ['DEBUG', 'DEBUG_FILE', 'npm_config_pwdebug', 'npm_package_config_pwdebug', 'SELENIUM_REMOTE_URL']) delete env[name];
  return env;
};
const endpointWith = port => {
  const env = { ...baseEnv() };
  delete env.SHIFU_TEST_BROWSER_PORT;
  if (port !== undefined) env.SHIFU_TEST_BROWSER_PORT = port;
  return execFileSync(process.execPath, ['-p', `require(${JSON.stringify(connector)}).endpoint`], { env, encoding: 'utf8' }).trim();
};

test('the connector listens on 9339 unless told otherwise', () => {
  assert.equal(endpointWith(undefined), 'ws://127.0.0.1:9339/pw');
});

test('SHIFU_TEST_BROWSER_PORT moves the connector to another port', () => {
  assert.equal(endpointWith('41234'), 'ws://127.0.0.1:41234/pw');
});

test('a port that is not one is refused', () => {
  assert.throws(() => execFileSync(process.execPath, ['-e', `require(${JSON.stringify(connector)})`],
    { env: { ...baseEnv(), SHIFU_TEST_BROWSER_PORT: 'nine' }, stdio: 'pipe' }));
});

// This one starts a real headless browser, so like the other browser tests it runs only with a connector set up.
const browserTest = { skip: !process.env.SHIFU_TEST_CONNECTOR && 'needs SHIFU_TEST_CONNECTOR (a headless browser)', timeout: 30000 };
const exited = child => new Promise(resolve => child.on('exit', code => resolve(code)));

test('a refused connection is tried again until the server is there', browserTest, async () => {
  const { createServer } = await import('node:net');
  const probe = createServer();
  await new Promise(resolve => probe.listen(0, '127.0.0.1', resolve));
  const port = probe.address().port;
  await new Promise(resolve => probe.close(resolve));
  const { spawn } = await import('node:child_process');
  // A client that connects while nothing listens on the port, and a server started on it 2 s later.
  const env = { ...baseEnv(), SHIFU_TEST_BROWSER_PORT: String(port) };
  const client = spawn(process.execPath, ['-e', `require(${JSON.stringify(connector)}).connect().then(b => b.close()).then(() => console.log('connected'), e => { console.error(e.message); process.exit(1); })`],
    { env, stdio: ['ignore', 'pipe', 'pipe'] });
  const clientExit = exited(client);
  let out = '';
  client.stdout.on('data', d => { out += d; });
  client.stderr.on('data', d => { out += d; });
  await new Promise(resolve => setTimeout(resolve, 2000));
  const server = spawn(process.execPath, [connector, 'serve'], { env, stdio: 'ignore' });
  const serverExit = exited(server);
  try {
    const code = await clientExit;
    assert.equal(code, 0, out);
    assert.match(out, /connected/);
  } finally {
    server.kill();
    await serverExit;
  }
});
