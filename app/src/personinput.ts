/** Whether data xterm.js hands the program was sent by the person (#393): the drawer opened to answer closes by
 *  itself only after that. xterm.js's `onData` also carries what the terminal answers by itself (a device
 *  attributes or cursor position report asked for by tmux or the program, a focus report when the page's focus
 *  moves, a colour query's answer), and the mouse merely moving or a wheel turn; none of those is an answer. */
import { mouseReport } from "./mousereport";

/** How long after a key, a click, a paste or an input-method commit in the terminal its data may still arrive. */
export const PERSON_INPUT_MS = 1500;

/** Reports the terminal sends on its own: CSI ... c / R / n (device attributes, cursor position, status), CSI ... $y
 *  (ANSI and DEC mode reports), focus in
 *  and out, CSI ... t (window reports), and OSC / DCS answers. */
const AUTOMATIC = /^(?:\x1b\[[?>=]?[\d;]*[cRnt]|\x1b\[\??[\d;]*\$y|\x1b\[[IO]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1bP[^\x1b]*\x1b\\)+$/;

export function sentByPerson(data: string, msSinceDomInput: number): boolean {
  if (!data || msSinceDomInput > PERSON_INPUT_MS || msSinceDomInput < 0) return false;
  if (AUTOMATIC.test(data)) return false;
  const mouse = mouseReport(data);
  if (mouse === "wheel") return false;
  // Motion with no button held, or with one held (a drag in progress): the pointer moving is not an answer.
  const motion = /^\x1b\[<(\d+);\d+;\d+M$/.exec(data);
  if (motion && Number(motion[1]) & 32) return false;
  return true;
}
