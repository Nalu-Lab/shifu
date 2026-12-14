// A page with one real xterm.js terminal, styled as in the app, for composition-wrap.test.mjs.
import "@xterm/xterm/css/xterm.css";
import "../../src/style.css";
import { Terminal } from "@xterm/xterm";
import { wrapComposition } from "../../src/composition";

export async function openTerminal(rows: number, cols: number): Promise<void> {
  const host = document.createElement("div");
  host.className = "term-host";
  host.style.cssText = "position:absolute;left:20px;top:20px;width:600px;height:400px";
  document.body.append(host);
  const term = new Terminal({ fontFamily: "monospace", fontSize: 14, lineHeight: 1.1, rows, cols });
  term.open(host);
  wrapComposition(term);
  const sent: string[] = [];
  term.onData(data => sent.push(data));
  Object.assign(window, { term, sent });
  await new Promise<void>(resolve => term.write("> ", resolve));
}
