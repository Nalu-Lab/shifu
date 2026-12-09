import { tr } from "./i18n";
import { readStoredJson, storedItem } from "./storedjson";

const stages = ["todo", "active", "sent", "followup"] as const;
type Stage = typeof stages[number];
type Contact = { id: string; name: string; stage: Stage };

export function readContacts(raw: string | null): Contact[] {
  return readStoredJson(raw, (v): v is Contact[] => Array.isArray(v) && v.every(
    c => c && typeof c.id === "string" && typeof c.name === "string" && stages.includes(c.stage)
  ), []);
}

export function contactNote(session: () => string | undefined, onError: (e: unknown) => void): HTMLDetailsElement {
  const box = document.createElement("details");
  box.className = "contact-note";
  const toggle = document.createElement("summary");
  toggle.textContent = tr("联系清单", "Contacts");
  const body = document.createElement("div");
  const list = document.createElement("ul");
  const form = document.createElement("form");
  const name = document.createElement("input");
  name.placeholder = tr("公司或联系人", "Company or contact");
  name.setAttribute("aria-label", name.placeholder);
  name.required = true;
  const add = document.createElement("button");
  add.textContent = tr("添加", "Add");
  const message = document.createElement("small");
  message.setAttribute("role", "status");
  form.append(name, add);
  body.append(list, form, message);
  box.append(toggle, body);
  let key: string | undefined;
  const labels: Record<Stage, string> = {
    todo: tr("待联系", "To contact"), active: tr("联系中", "In progress"),
    sent: tr("已联系", "Contacted"), followup: tr("待跟进", "Follow up"),
  };
  function update(change: (rows: Contact[]) => Contact[]): boolean {
    if (!key) return false;
    try {
      const rows = change(readContacts(storedItem(key)));
      localStorage.setItem(key, JSON.stringify(rows));
      draw(rows);
      return true;
    } catch (e) {
      draw(readContacts(storedItem(key)));
      onError(e);
      return false;
    }
  }
  function draw(rows: Contact[]) {
    list.replaceChildren();
    for (const row of rows) {
      const item = document.createElement("li");
      const label = document.createElement("span");
      label.textContent = row.name;
      const select = document.createElement("select");
      select.setAttribute("aria-label", row.name + " · " + tr("状态", "Status"));
      for (const stage of stages) select.add(new Option(labels[stage], stage));
      select.value = row.stage;
      select.onchange = () => update(all => all.map(c => c.id === row.id ? {...c, stage: select.value as Stage} : c));
      const remove = document.createElement("button");
      remove.textContent = "×";
      remove.setAttribute("aria-label", tr("移除", "Remove") + " " + row.name);
      remove.onclick = () => update(all => all.filter(c => c.id !== row.id));
      item.append(label, select, remove);
      list.append(item);
    }
  }
  box.ontoggle = () => {
    if (!box.open) return;
    const id = session();
    key = id ? "shifu.contact-note." + id : undefined;
    name.disabled = add.disabled = !key;
    message.textContent = key ? "" : tr("会话建立后可添加联系人", "Add contacts once the session starts");
    draw(key ? readContacts(storedItem(key)) : []);
  };
  form.onsubmit = e => {
    e.preventDefault();
    const value = name.value.trim();
    if (value && update(all => [...all, {id: crypto.randomUUID(), name: value, stage: "todo"}])) name.value = "";
  };
  return box;
}
