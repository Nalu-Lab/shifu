// The shared browser's port can be moved off 9339, so that a local run (scripts/dev/browser-tests.sh) never meets
// a browser another session started there. Loading the connector starts nothing: only `serve` does.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const connector = fileURLToPath(new URL('./ci-connector.cjs', import.meta.url));
const endpointWith = port => {
  const env = { ...process.env };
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
    { env: { ...process.env, SHIFU_TEST_BROWSER_PORT: 'nine' }, stdio: 'pipe' }));
});
