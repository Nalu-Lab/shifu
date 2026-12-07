import { describe, expect, it, vi } from "vitest";
import { MAX_DROP, saveDroppedFiles } from "./drops";

const stub = (name: string, size: number) => {
  const arrayBuffer = vi.fn(async () => new ArrayBuffer(0));
  return { file: { name, size, arrayBuffer } as unknown as File, arrayBuffer };
};

describe("saveDroppedFiles", () => {
  it("refuses an oversized drop before reading any file", async () => {
    const small = stub("a.png", 10);
    const huge = stub("huge.mov", MAX_DROP + 1);
    const save = vi.fn(async (name: string) => `/drops/${name}`);
    await expect(saveDroppedFiles([small.file, huge.file], save)).rejects.toThrow(/100 MB/);
    expect(small.arrayBuffer).not.toHaveBeenCalled();
    expect(huge.arrayBuffer).not.toHaveBeenCalled();
    expect(save).not.toHaveBeenCalled();
  });

  it("saves files at the limit and returns their paths in order", async () => {
    const a = stub("a.png", 10);
    const b = stub("b.pdf", MAX_DROP);
    const save = vi.fn(async (name: string) => `/drops/${name}`);
    expect(await saveDroppedFiles([a.file, b.file], save)).toEqual(["/drops/a.png", "/drops/b.pdf"]);
    expect(a.arrayBuffer).toHaveBeenCalledOnce();
    expect(b.arrayBuffer).toHaveBeenCalledOnce();
  });
});
