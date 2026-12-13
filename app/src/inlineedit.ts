/** Rename in place, the one way a conversation's tab, its sidebar row, a task and a bot's row are renamed.
 *
 *  `target` (the element showing the name) gives way to an input holding `value`; Enter confirms, Esc cancels, and
 *  leaving the input confirms. The input sits in a form so WebKit decides what Enter means: the Enter that picks a
 *  Pinyin candidate does not submit, a plain Enter does. Once it ends `target` is back in its place, then `done` gets
 *  the new text, trimmed, or null when it was cancelled, left empty or unchanged. `stop`: events on the input kept
 *  from what is around it (a click on a row would open it, a drag would start). */
export function editInPlace(
  target: HTMLElement,
  value: string,
  done: (next: string | null) => void,
  stop: readonly string[] = ["click"],
): HTMLInputElement {
  const form = document.createElement("form");
  form.className = "inline-form";
  const input = document.createElement("input");
  input.className = "task-edit";
  input.value = value;
  form.append(input);
  for (const type of stop) input.addEventListener(type, (e) => e.stopPropagation());
  target.replaceWith(form);
  input.focus();
  input.select();
  let finished = false;
  const finish = (save: boolean) => {
    if (finished) return;
    finished = true;
    const next = input.value.trim();
    form.replaceWith(target);
    done(save && next && next !== value ? next : null);
  };
  form.addEventListener("submit", (e) => {
    e.preventDefault();
    finish(true);
  });
  input.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && !e.isComposing) finish(false);
  });
  input.addEventListener("blur", () => finish(true));
  return input;
}
