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
