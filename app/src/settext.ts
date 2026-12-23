/** Sets an element's text in place. The app's engine, WebKit, sends no click when the text a press began on is gone by
 *  its release, and `textContent = …` replaces it every time, also by the same text; Chromium, which runs the scenes
 *  in CI, sends the click all the same. So a text that every update sets again, where the person may be pressing, is
 *  left alone when it is the same, and changed inside its node when it is not (#552). */
export function setText(el: Element, text: string): void {
  if (el.textContent === text) return;
  const node = el.firstChild;
  if (text && node?.nodeType === 3 && !node.nextSibling) node.nodeValue = text;
  else el.textContent = text;
}

/** The same for parts that every update builds anew: those on screen stay while the new ones read the same. Only for
 *  parts whose buttons do what their HTML says, since the buttons that stay are the ones built first. */
export function setParts(el: Element, parts: Element[]): void {
  if (el.innerHTML !== parts.map((part) => part.outerHTML).join("")) el.replaceChildren(...parts);
}

/** What each row on screen was built from (`setRows`). */
const built = new WeakMap<Element, string>();

/** The same for rows that come and go one by one, each with a `data-id` of its own: a row that would be built the same
 *  again stays the same element, and is not moved, whatever comes or goes beside it. What it was given since it was
 *  built (a note) stays with it. */
export function setRows(el: Element, rows: HTMLElement[]): void {
  const shown = new Map(Array.from(el.children, (row) => [(row as HTMLElement).dataset.id, row]));
  const next = rows.map((row) => {
    const old = shown.get(row.dataset.id);
    if (old && built.get(old) === row.outerHTML) return old;
    built.set(row, row.outerHTML);
    return row;
  });
  for (const old of shown.values()) if (!next.includes(old)) old.remove();
  next.forEach((row, i) => { if (el.children[i] !== row) el.insertBefore(row, el.children[i] ?? null); });
}
