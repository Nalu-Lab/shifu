/** Answers the person gave a waiting conversation with a button instead of its terminal (#393): an option or "Other"
 *  of a `shifu ask --you` question (askreply.ts), or a one-tap reply on the same wait (waitreply.ts). The Answer
 *  drawer counts one as the person's answer to that exact wait, as it counts a message sent with Enter from its
 *  terminal; one that was refused, cancelled or never sent is taken back. In memory only: it matters while the
 *  drawer is open. */
const answers = new Map<string, { wait: string; at: number }>();

/** `name`'s wait `wait` was answered by the person now (the answer was handed to the backend). */
export function noteButtonAnswer(name: string, wait: string | null | undefined, at = Date.now()): void {
  if (wait) answers.set(name, { wait, at });
}

/** The answer to `name`'s wait `wait` did not go in (refused, cancelled, failed): it answered nothing. */
export function dropButtonAnswer(name: string, wait: string | null | undefined): void {
  if (wait && answers.get(name)?.wait === wait) answers.delete(name);
}

/** When the person answered `name`'s wait `wait` with a button, `-Infinity` if not. */
export function buttonAnswerAt(name: string, wait: string | null | undefined): number {
  const answer = answers.get(name);
  return wait && answer?.wait === wait ? answer.at : -Infinity;
}
