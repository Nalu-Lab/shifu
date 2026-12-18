/** The right-click menu: drawn by us, so it matches the app and needs no browser default. */

export interface MenuItem {
  label: string;
  run: () => void | Promise<void>;
  danger?: boolean;
  /** A grey line under the label: what the item does, when the label alone does not say. */
  hint?: string;
  /** Shown after the first click; the action runs on the second. */
  confirmLabel?: string;
  /** Replaces the hint after the first click. */
  confirmHint?: string;
  /** Whether the click asks for the confirmation now (default: always, when `confirmLabel` is set): asked again on
   *  each click, so a state that changed while the menu was open counts. */
  confirmNow?: () => boolean;
  /** A small tag after the label: a state worth seeing before opening it ("Stopped"). */
  badge?: string;
}

let close: (() => void) | null = null;

export function closeMenu(): void {
  close?.();
}

export interface MenuOptions {
  /** Told when the menu goes, whatever closes it: a choice, Escape, a press elsewhere, the window losing focus, or
   *  another menu in its place. */
  onClose?: () => void;
  /** The Escape that closes the menu goes no further: not to the terminal under it, whose program may take it as
   *  "stop" (Codex in a turn). */
  ownEscape?: boolean;
}

export function showMenu(x: number, y: number, items: MenuItem[], { onClose, ownEscape = false }: MenuOptions = {}): void {
  closeMenu();
  const menu = document.createElement("div");
  menu.className = "popup ctx-menu";
  menu.setAttribute("role", "menu");
  for (const item of items) {
    const row = document.createElement("button");
    row.className = "popup-item" + (item.danger ? " danger" : "");
    row.setAttribute("role", "menuitem");
    const label = document.createElement("span");
    label.textContent = item.label;
    row.append(label);
    if (item.badge) {
      const badge = document.createElement("span");
      badge.className = "popup-badge";
      badge.textContent = item.badge;
      label.append(badge);
    }
    const hint = document.createElement("span");
    hint.className = "popup-hint";
    if (item.hint) {
      row.classList.add("with-hint");
      hint.textContent = item.hint;
      row.append(hint);
    }
    let armed = false;
    row.addEventListener("click", () => {
      if (item.confirmLabel && !armed && (item.confirmNow?.() ?? true)) {
        armed = true;
        label.textContent = item.confirmLabel;
        if (item.confirmHint) {
          row.classList.add("with-hint");
          hint.textContent = item.confirmHint;
          row.append(hint);
        }
        position();
        return;
      }
      closeMenu();
      void item.run();
    });
    menu.append(row);
  }
  document.body.append(menu);
  // Confirmation hints can change the menu size.
  const position = () => {
    const { width, height } = menu.getBoundingClientRect();
    menu.style.left = `${Math.max(4, Math.min(x, window.innerWidth - width - 4))}px`;
    menu.style.top = `${Math.max(4, Math.min(y, window.innerHeight - height - 4))}px`;
  };
  position();

  const onPointer = (e: PointerEvent) => {
    if (!menu.contains(e.target as Node)) closeMenu();
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key !== "Escape") return;
    if (ownEscape) {
      e.preventDefault();
      e.stopPropagation();
    }
    closeMenu();
  };
  window.addEventListener("pointerdown", onPointer, true);
  window.addEventListener("keydown", onKey, true);
  window.addEventListener("blur", closeMenu);
  close = () => {
    window.removeEventListener("pointerdown", onPointer, true);
    window.removeEventListener("keydown", onKey, true);
    window.removeEventListener("blur", closeMenu);
    menu.remove();
    close = null;
    onClose?.();
  };
}
