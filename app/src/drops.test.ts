import { afterEach, describe, expect, it, vi } from "vitest";
import { setChinese } from "./i18n";
import { inPlaceText, MAX_DROP, saveDroppedFiles } from "./drops";

const stub = (name: string, size: number) => {
  const arrayBuffer = vi.fn(async () => new ArrayBuffer(0));
  return { file: { name, size, arrayBuffer } as unknown as File, arrayBuffer };
};
const save = () => vi.fn(async (name: string) => `/drops/${name}`);
const nowhere = vi.fn(async (files: { name: string }[]) => files.map(() => null));

afterEach(() => setChinese(true));

describe("saveDroppedFiles", () => {
  it("finishes saving one file before reading the next, even in a large batch", async () => {
    let active = 0;
    let peak = 0;
    const batch = Array.from({ length: 30 }, (_, i) => {
      const { file, arrayBuffer } = stub(`${i}.png`, MAX_DROP);
      arrayBuffer.mockImplementation(async () => {
        peak = Math.max(peak, ++active);
        return new ArrayBuffer(1);
      });
      return file;
    });
    const result = await saveDroppedFiles(batch, async (name) => {
      await Promise.resolve();
      active--;
      return `/drops/${name}`;
    }, nowhere);
    expect(peak).toBe(1);
    expect(result.paths).toEqual(batch.map((file) => `/drops/${file.name}`));
  });

  it("does not read or copy the rest of a batch after a save fails", async () => {
    const first = stub("first.png", 10);
    const later = stub("later.png", 10);
    const copy = save().mockRejectedValueOnce(new Error("disk full"));
    await expect(saveDroppedFiles([first.file, later.file], copy, nowhere)).rejects.toThrow("disk full");
    expect(later.arrayBuffer).not.toHaveBeenCalled();
    expect(copy).toHaveBeenCalledOnce();
  });

  it("refuses an oversized drop it cannot locate, before reading any file, and says how to paste its path", async () => {
    setChinese(false);
    const small = stub("a.png", 10);
    const huge = stub("huge.mov", 224 * 1024 * 1024);
    const copy = save();
    const locate = vi.fn(async (files: { name: string }[]) => files.map(() => null));
    const error = await saveDroppedFiles([small.file, huge.file], copy, locate).catch((e: Error) => e);
    expect(error).toBeInstanceOf(Error);
    expect((error as Error).message).toBe(
      "The dropped file huge.mov is 224 MB, over the 100 MB limit for a copy, and its location could not be found. "
      + "Nothing was uploaded. Select it in Finder, press Option-Command-C to copy its path, and paste it here.");
    expect(locate).toHaveBeenCalledWith([{ name: "huge.mov", size: 224 * 1024 * 1024 }]);
    expect(small.arrayBuffer).not.toHaveBeenCalled();
    expect(huge.arrayBuffer).not.toHaveBeenCalled();
    expect(copy).not.toHaveBeenCalled();
  });

  it("falls back to the message when locating fails or answers with nothing usable", async () => {
    const huge = stub("huge.mov", MAX_DROP + 1);
    await expect(saveDroppedFiles([huge.file], save(), async () => { throw new Error("no such command"); })).rejects.toThrow(/Option-Command-C/);
    await expect(saveDroppedFiles([huge.file], save(), async () => [])).rejects.toThrow(/Option-Command-C/);
    await expect(saveDroppedFiles([huge.file], save(), async () => [""])).rejects.toThrow(/Option-Command-C/);
  });

  it("refuses the whole drop when any big file is not located", async () => {
    const one = stub("one.mov", MAX_DROP + 1);
    const two = stub("two.mov", MAX_DROP + 2);
    const copy = save();
    await expect(saveDroppedFiles([one.file, two.file], copy, async () => ["/Users/me/one.mov", null])).rejects.toThrow(/two\.mov/);
    expect(copy).not.toHaveBeenCalled();
  });

  it("gives a located big file its own path, never reading it, and copies the small ones, in order", async () => {
    const a = stub("a.png", 10);
    const huge = stub("会议录像.mp4", 224 * 1024 * 1024);
    const b = stub("b.pdf", MAX_DROP);
    const copy = save();
    const located = await saveDroppedFiles([a.file, huge.file, b.file], copy, async () => ["/Users/me/Movies/会议录像.mp4"]);
    expect(located.paths).toEqual(["/drops/a.png", "/Users/me/Movies/会议录像.mp4", "/drops/b.pdf"]);
    expect(located.inPlace).toEqual([huge.file]);
    expect(huge.arrayBuffer).not.toHaveBeenCalled();
    expect(copy.mock.calls.map(([name]) => name)).toEqual(["a.png", "b.pdf"]);
  });

  it("saves files at the limit and returns their paths in order, without asking where any file is", async () => {
    const a = stub("a.png", 10);
    const b = stub("b.pdf", MAX_DROP);
    nowhere.mockClear();
    expect(await saveDroppedFiles([a.file, b.file], save(), nowhere)).toEqual({ paths: ["/drops/a.png", "/drops/b.pdf"], inPlace: [] });
    expect(nowhere).not.toHaveBeenCalled();
    expect(a.arrayBuffer).toHaveBeenCalledOnce();
    expect(b.arrayBuffer).toHaveBeenCalledOnce();
  });
});

describe("inPlaceText", () => {
  it("says the path went in and nothing was uploaded", () => {
    setChinese(false);
    expect(inPlaceText([stub("talk.mp4", 224 * 1024 * 1024).file])).toBe("talk.mp4 (224 MB): over 100 MB, so its path on this Mac was pasted instead of a copy. Nothing was uploaded.");
    setChinese(true);
    expect(inPlaceText([stub("talk.mp4", 224 * 1024 * 1024).file])).toContain("没有上传任何内容");
  });
});
