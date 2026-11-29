import { type AgentView, type ReviewUsage, agentLabel } from "./format";
import { tr } from "./i18n";

const checks = (n: number) => `${n} supervision ${n === 1 ? "check" : "checks"}`;

interface ReceiptLink { agent: string; id: string; path: string }
export interface ProgressSummary { text: string; detail: string; attention: boolean; receipts: ReceiptLink[] }

function reviewDetail(review: ReviewUsage, verifiedTotal?: number | null): string {
  if (!review.reported_judgments) return tr(`托管判断 ${review.recorded_judgments} 次，用量尚未报告`, `${checks(review.recorded_judgments)}, usage not reported yet`);
  const meters = [
    [tr("输入", "Input"), review.input_tokens], [tr("其中缓存输入", "Cached input"), review.cached_input_tokens], [tr("输出", "Output"), review.output_tokens],
  ] as const;
  const tokens = meters.flatMap(([label, value]) => value === null ? [] : [`${label} ${value.toLocaleString("zh-CN")}`]);
  const coverage = tr(`托管判断 ${review.recorded_judgments} 次，${review.reported_judgments} 次报告用量`,
    `${checks(review.recorded_judgments)}, ${review.reported_judgments} reported usage`);
  const lines = [coverage];
  if (tokens.length) lines.push(tr(`已报告的 token（${tokens.join("，")}）`, `Reported tokens (${tokens.join(", ")})`));
  if (verifiedTotal && verifiedTotal > 0 && review.reported_judgments === review.recorded_judgments
      && review.input_tokens !== null && review.output_tokens !== null) {
    const total = review.input_tokens + review.output_tokens;
    if (Number.isSafeInteger(total) && Number.isSafeInteger(verifiedTotal)) {
      const average = (total / verifiedTotal).toLocaleString("zh-CN", { maximumSignificantDigits: 3 });
      lines.push(tr(`本次托管累计核实 ${verifiedTotal} 项成果，平均每项约 ${average} 个托管判断 token`,
        `This supervision verified ${verifiedTotal} ${verifiedTotal === 1 ? "result" : "results"}, about ${average} supervision tokens each`));
    }
  }
  return lines.join("\n");
}

/** Counts are supplied with project receipts by the controller, never inferred from a running badge. */
export function progressSummary(agents: readonly AgentView[]): ProgressSummary | null {
  const items = agents.flatMap((agent): ProgressSummary[] => {
    const progress = agent.progress;
    if (agent.progress_error) return [{ text: tr("成果记录待核", "Results log needs checking"), detail: `${agentLabel(agent)}\n${agent.progress_error}`, attention: true, receipts: [] }];
    if (!progress) return [];
    const attention = progress.phase === "stalled" || progress.phase === "invalid" || progress.error !== null;
    const count = progress.completed === null ? tr("成果待核", "Results unverified")
      : tr(`本轮 ${progress.completed}/${progress.target}`, `This round ${progress.completed}/${progress.target}`);
    const text = progress.phase === "stopped" ? tr(`${count}，托管已结束`, `${count}, supervision ended`)
      : progress.phase === "stalled" ? tr(`${count}，需调整`, `${count}, needs adjustment`) : count;
    const lastAt = new Date(progress.last_progress_at * 1000).toLocaleString();
    const last = progress.last_progress_at > 0 ? tr(`上次新增成果：${lastAt}`, `Last new result: ${lastAt}`) : tr("尚无新增成果", "No new results yet");
    const receipt = progress.completed && !progress.error && progress.phase !== "invalid" ? progress.receipt : null;
    const proof = receipt ? `${tr("已计入成果", "Counted result")} ${receipt.id}\n${receipt.evidence}\nSHA256 ${receipt.sha256}` : null;
    const total = progress.completed !== null && !progress.error && progress.phase !== "invalid" ? progress.verified_total : null;
    const detail = [agentLabel(agent), progress.batch, last, progress.error, progress.review && reviewDetail(progress.review, total), proof]
      .filter(Boolean).join("\n");
    const receipts = receipt ? [{ agent: agent.name, id: receipt.id, path: receipt.evidence }] : [];
    return [{ text, detail, attention, receipts }];
  });
  if (!items.length) return null;
  if (items.length === 1) return items[0];
  const waiting = items.filter((item) => item.attention).length;
  return { text: tr(`${items.length} 项托管${waiting ? `，${waiting} 项需调整` : ""}`, `${items.length} supervised${waiting ? `, ${waiting} need adjustment` : ""}`), detail: items.map((item) => `${item.text}\n${item.detail}`).join("\n\n"),
    attention: waiting > 0, receipts: items.flatMap(item => item.receipts) };
}
