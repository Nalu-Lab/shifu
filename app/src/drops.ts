import { tr } from "./i18n";

/** Same cap as the native `drop_save` (files.rs MAX_DROP), checked here so an oversized file is never read into
 *  the webview or sent over IPC. */
export const MAX_DROP = 100 * 1024 * 1024;

export type DroppedFile = { name: string; size: number };

/** What a drop puts in the conversation: a path per file, in order, and the files too big to copy whose own path
 *  is among them (the person is told that those were not copied). */
export type DropResult = { paths: string[]; inPlace: File[] };

const megabytes = (f: File) => Math.floor(f.size / 1024 / 1024);

/** Paths for dropped files. One up to the cap is copied by `save` (WebKit hands over bytes but no path); one over the
 *  cap is not read at all: `locate` finds its real path (the native `drop_paths`, which checks the name and size), and
 *  when it cannot, the drop fails with a message that says how to paste the path instead. Every size is checked, and
 *  every big file located, before any file is read; nothing is uploaded in either case. */
export async function saveDroppedFiles(
  files: File[],
  save: (name: string, bytes: ArrayBuffer) => Promise<string>,
  locate: (files: DroppedFile[]) => Promise<(string | null)[]>,
): Promise<DropResult> {
  const big = files.filter((f) => f.size > MAX_DROP);
  const found = new Map<File, string>();
  if (big.length) {
    const located = await locate(big.map((f) => ({ name: f.name, size: f.size }))).catch(() => [] as (string | null)[]);
    big.forEach((f, i) => {
      const path = located[i];
      if (typeof path === "string" && path) found.set(f, path);
    });
    const lost = big.find((f) => !found.has(f));
    if (lost) throw new Error(tooBigText(lost));
  }
  // Wait for the native write before reading the next file. Each copy can be up to 100 MiB.
  const paths: string[] = [];
  for (const file of files) {
    const path = found.get(file);
    paths.push(path ?? await save(file.name, await file.arrayBuffer()));
  }
  return { paths, inPlace: big };
}

/** A drop over the cap whose path could not be found: what to do instead. */
export function tooBigText(f: File): string {
  return tr(
    `拖入的文件 ${f.name} 有 ${megabytes(f)} MB，超过 100 MB 的复制上限，也没找到它的位置。没有上传任何内容。请在 Finder 里选中它，按 Option-Command-C 拷贝它的路径，再粘贴到这里。`,
    `The dropped file ${f.name} is ${megabytes(f)} MB, over the 100 MB limit for a copy, and its location could not be found. Nothing was uploaded. Select it in Finder, press Option-Command-C to copy its path, and paste it here.`,
  );
}

/** Files over the cap that went in as their own path: said where the person sees it, since a drop is otherwise a copy. */
export function inPlaceText(files: File[]): string {
  const names = files.map((f) => `${f.name} (${megabytes(f)} MB)`).join(tr("、", ", "));
  return tr(
    `${names} 超过 100 MB，没有复制，粘贴的是它在本机的路径。没有上传任何内容。`,
    `${names}: over 100 MB, so its path on this Mac was pasted instead of a copy. Nothing was uploaded.`,
  );
}
