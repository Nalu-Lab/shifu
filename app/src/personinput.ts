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

/** Moving through the screen, not answering: arrows, Home/End (with modifiers, as Ctrl+End "back to latest"),
 *  Page Up/Down. */
const NAVIGATION = /^(?:\x1b\[(?:1;\d+)?[ABCDHF]|\x1bO[ABCDHF]|\x1b\[[1-6](?:;\d+)?~)+$/;

/** What the person's input does to a question it waits on (#393):
 *  - "submit": it sends a message (Enter), which is the only answer to a question asked in text;
 *  - "act": a key or click that is no mere navigation, which answers an approval directly ("y", "1", Esc, a click);
 *  - "none": not the person's, or only navigation, typing without Enter is also no submission. */
export function answerKind(data: string, msSinceDomInput: number): "none" | "act" | "submit" {
  if (!sentByPerson(data, msSinceDomInput) || NAVIGATION.test(data)) return "none";
  // A paste goes in bracketed when the program asks for that, its new lines turned into CRs by xterm.js: those are
  // the draft's lines, not Enter. Only a CR outside the brackets sends the message.
  const outside = data.replace(/\x1b\[200~[\s\S]*?(?:\x1b\[201~|$)/g, "");
  return outside.includes("\r") ? "submit" : "act";
}

/** A key a question tool's picker (Claude's AskUserQuestion, Codex's question tool) takes as the choice (#457): an
 *  option's number, or Space. Enter, which takes the highlighted option, is a "submit". Arrows only move through the
 *  options, and other keys go to its free-text field, a draft until Enter. */
export function picksOption(data: string): boolean {
  return /^[1-9 ]$/.test(data);
}

/** What the terminal sends on its own (`AUTOMATIC`), such as a focus report (mode 1004, which Codex turns on). */
export function automaticReport(data: string): boolean {
  return AUTOMATIC.test(data);
}

export function sentByPerson(data: string, msSinceDomInput: number): boolean {
  if (!data || msSinceDomInput > PERSON_INPUT_MS || msSinceDomInput < 0) return false;
  if (automaticReport(data)) return false;
  const mouse = mouseReport(data);
  if (mouse === "wheel") return false;
  // Motion with no button held, or with one held (a drag in progress): the pointer moving is not an answer.
  const motion = /^\x1b\[<(\d+);\d+;\d+M$/.exec(data);
  if (motion && Number(motion[1]) & 32) return false;
  return true;
}
