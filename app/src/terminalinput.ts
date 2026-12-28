/** Per-terminal ordering survives slow IPC, while a disconnected attachment invalidates pending keys. */
export class TerminalInput {
  private tail: Promise<unknown> = Promise.resolve();
  private pending = 0;
  private generation = 0;
  private ready = this.waitForAttachment();

  private waitForAttachment() {
    let resolve!: (id: number | null) => void;
    const promise = new Promise<number | null>((done) => { resolve = done; });
    return { promise, resolve };
  }

  attach(id: number): void { this.ready.resolve(id); }

  /** Includes keys waiting for an earlier write or the first attachment. */
  get busy(): boolean { return this.pending > 0; }

  invalidate(): void {
    this.generation++;
    this.ready.resolve(null);
    this.ready = this.waitForAttachment();
  }

  enqueue(run: (current: () => boolean, id: number) => Promise<unknown>): Promise<unknown> {
    const generation = this.generation;
    const current = () => generation === this.generation;
    const ready = this.ready.promise;
    this.pending++;
    const result = this.tail.then(async () => {
      if (!current()) return;
      const id = await ready;
      if (id !== null && current()) return run(current, id);
    });
    const settled = () => { this.pending--; };
    this.tail = result.then(settled, settled);
    return result;
  }
}
