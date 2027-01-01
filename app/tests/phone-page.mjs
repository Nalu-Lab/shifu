// The phone page (app/remote, which `shifu remote` and the relay serve) for its scenes: phone-reply and phone-ask.
import { fileURLToPath } from "node:url";
import { createServer } from "vite";

/** The page as vite.remote.config.ts has it. Without the generated crypto module (not built in the browser job; only a
 *  page opened through a relay uses it), and without the dependency cache, which is the app's own page's. */
export const phoneServer = () => createServer({
  configFile: false, root: fileURLToPath(new URL("../remote/", import.meta.url)),
  server: { host: "127.0.0.1", port: 0, hmr: false }, logLevel: "error", optimizeDeps: { noDiscovery: true, include: [] },
  plugins: [{
    name: "phone-reply-unused-crypto",
    resolveId: (id) => (id.endsWith("/crypto/pkg/shifu_channel.js") ? "\0phone-reply-unused-crypto" : undefined),
    load: (id) => (id === "\0phone-reply-unused-crypto" ? "export default function init() {} export class Channel {}" : undefined),
  }],
});
