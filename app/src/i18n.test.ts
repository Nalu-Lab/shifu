// The page follows the system language: every Chinese text in app/src goes through tr() (i18n.ts), whose English
// side has no Chinese in it. Checked on the source with the TypeScript parser, so a new untranslated string fails
// here instead of showing up Chinese on an English Mac.
import ts from "typescript";
import { describe, expect, it } from "vitest";

/** Han characters, CJK punctuation (「」、。) and full-width forms (（），：). */
const CJK = /[　-〿一-鿿＀-￯]/;

/** Helpers that take (…, zh, en): the index of their Chinese argument. */
const ZH_ARG: Record<string, number> = { tr: 0, preset: 0, option: 1 };

/** Chinese that is data, not text the page shows: keys, parsing patterns, the Chinese-only branch of a format.
 *  An empty `texts` allows the whole file's. */
const DATA: { file: string; texts: string[]; why: string }[] = [
  { file: "attacherror.ts", texts: ["会话还未接回", "会话窗格已经改变", " 失败: "], why: "backend error wording, matched" },
  { file: "limits.ts", texts: ["周日", "周一", "周二", "周三", "周四", "周五", "周六"], why: "weekday names of the Chinese date format" },
  { file: "limitsbar.ts", texts: ["7天", "周", "本周", "5小时", "30天", "月"], why: "window labels as the backend sends them, matched and shortened" },
  { file: "language.ts", texts: ["中文"], why: "a language's own name, the same in both languages" },
  { file: "links.ts", texts: [], why: "patterns that find paths in agent output (full-width punctuation ends a path)" },
  { file: "progress.ts", texts: ["# 终点\n\n\n# 重点\n\n\n# 清单\n\n\n# 记录\n\n", "终点", "重点", "记录", "正在做", "下一步", "停在这", "卡住"], why: "task file headings and row tag keys; shown through tr()" },
];

type Hit = { file: string; line: number; text: string };

function literalText(node: ts.Node): string | null {
  if (ts.isStringLiteral(node) || ts.isNoSubstitutionTemplateLiteral(node)) return node.text;
  if (ts.isTemplateExpression(node)) return [node.head.text, ...node.templateSpans.map((s) => s.literal.text)].join("${}");
  return null;
}

function calleeName(call: ts.CallExpression): string {
  const e = call.expression;
  return ts.isIdentifier(e) ? e.text : ts.isPropertyAccessExpression(e) ? e.name.text : "";
}

function scan(file: string, source: string): { untranslated: Hit[]; chineseEnglish: Hit[] } {
  const sf = ts.createSourceFile(file, source, ts.ScriptTarget.Latest, true);
  const untranslated: Hit[] = [];
  const chineseEnglish: Hit[] = [];
  const data = DATA.find((d) => d.file === file);
  const at = (node: ts.Node, text: string): Hit => ({ file, line: sf.getLineAndCharacterOfPosition(node.getStart()).line + 1, text });
  // `mode`: "zh" inside a helper's Chinese argument (anything goes), "en" inside its English one (no Chinese).
  const visit = (node: ts.Node, mode: "" | "zh" | "en"): void => {
    if (ts.isRegularExpressionLiteral(node)) return; // a pattern matched against data
    const text = literalText(node);
    if (text !== null && CJK.test(text) && mode !== "zh") {
      if (mode === "en") chineseEnglish.push(at(node, text));
      else if (!(data && (data.texts.length === 0 || data.texts.includes(text)))) untranslated.push(at(node, text));
    }
    if (ts.isCallExpression(node) && calleeName(node) in ZH_ARG) {
      const zh = ZH_ARG[calleeName(node)];
      visit(node.expression, mode);
      node.arguments.forEach((arg, i) => visit(arg, i === zh ? "zh" : i === zh + 1 ? "en" : mode));
      return;
    }
    ts.forEachChild(node, (child) => visit(child, mode));
  };
  visit(sf, "");
  return { untranslated, chineseEnglish };
}

const sources = Object.entries(import.meta.glob<string>(["./*.ts", "!./*.test.ts", "!./*.d.ts"], { query: "?raw", import: "default", eager: true }))
  .map(([path, text]) => ({ file: path.slice(2), text }));
const report = (hits: Hit[]) => hits.map((h) => `${h.file}:${h.line} ${JSON.stringify(h.text)}`);

describe("English UI", () => {
  it("reads the page's sources", () => {
    expect(sources.map((s) => s.file)).toEqual(expect.arrayContaining(["sidebar.ts", "main.ts", "terminal.ts"]));
  });

  it("routes every Chinese string in app/src through tr()", () => {
    expect(report(sources.flatMap((s) => scan(s.file, s.text).untranslated))).toEqual([]);
  });

  it("keeps Chinese out of the English side of tr()", () => {
    expect(report(sources.flatMap((s) => scan(s.file, s.text).chineseEnglish))).toEqual([]);
  });

  it("catches a bare Chinese label and Chinese on the English side, not comments, patterns or nested Chinese", () => {
    const source = 'el.title = "重命名"; el.textContent = tr(`共 ${n ? `${n} 个` : "无"}`, `${n}`); tr("好", `x${"好"}`); /^要运行/.test(s);\n// 注释\n';
    const { untranslated, chineseEnglish } = scan("x.ts", source);
    expect(untranslated.map((h) => h.text)).toEqual(["重命名"]);
    expect(chineseEnglish.map((h) => h.text)).toEqual(["好"]);
  });
});
