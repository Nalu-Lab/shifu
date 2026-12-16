// CI connector: `node test/ci-connector.cjs serve` starts one shared headless Chromium server;
// tests (and their observers) connect to that same browser, as they do locally.
// It listens on port 9339 unless SHIFU_TEST_BROWSER_PORT names another: on a Mac where several sessions test at once,
// scripts/dev/browser-tests.sh picks a free port so that a run never meets another session's browser.
const { chromium } = require('playwright-core');
const port = Number(process.env.SHIFU_TEST_BROWSER_PORT || 9339);
if (!Number.isInteger(port) || port < 1 || port > 65535) {
  throw new Error(`SHIFU_TEST_BROWSER_PORT is not a port: ${process.env.SHIFU_TEST_BROWSER_PORT}`);
}
const endpoint = `ws://127.0.0.1:${port}/pw`;
// A refused connection is tried again for a few seconds: scripts/dev/browser-tests.sh starts a server that stopped
// again within about a second, and a test that connects meanwhile should wait for it rather than fail.
const connect = async () => {
  for (let tries = 1; ; tries++) {
    try {
      return await chromium.connect(endpoint, { timeout: 8000 });
    } catch (e) {
      if (tries >= 20 || !String(e?.message).includes('ECONNREFUSED')) throw e;
      await new Promise(resolve => setTimeout(resolve, 500));
    }
  }
};
if (require.main === module && process.argv[2] === 'serve') {
  chromium.launchServer({ headless: true, host: '127.0.0.1', port, wsPath: 'pw' })
    .then(server => console.log(`browser server ${server.wsEndpoint()}`));
}
module.exports = { connect, endpoint };
