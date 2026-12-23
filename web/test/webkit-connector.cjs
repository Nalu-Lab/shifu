// The same as ci-connector.cjs, in WebKit, the engine the installed app draws its pages with (scripts/dev/scenes.sh).
// Each connection gets a headless browser of its own: nothing to start first, and no port that two workspaces share.
process.env.PWDEBUG = '0'; // Set in the shell, it would open a window in spite of `headless`.
const { webkit } = require('playwright-core');
module.exports = { connect: () => webkit.launch({ headless: true }) };
