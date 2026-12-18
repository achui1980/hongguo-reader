export type SaveState = { pending: boolean; error?: string };

export class SaveQueue {
  private readonly notify: (state: SaveState) => void;
  private tasks = new Map<string, () => Promise<unknown>>();
  private running?: Promise<void>;
  private error?: string;
  constructor(notify: (state: SaveState) => void = () => {}) { this.notify = notify; }

  enqueue(key: string, task: () => Promise<unknown>) {
    this.tasks.set(key, task);
    this.notify({ pending: true, error: this.error });
    void this.flush().catch(() => { /* Retained for explicit retry; reported by notify. */ });
  }

  flush(): Promise<void> {
    if (this.running) return this.running.then(() => this.tasks.size ? this.flush() : undefined);
    if (this.error) return Promise.reject(new Error(this.error));
    this.running = this.drain().finally(() => { this.running = undefined; });
    return this.running;
  }

  async retry(): Promise<void> {
    // Let an in-flight failure finish restoring its task before clearing its error.
    await this.running?.catch(() => {});
    this.error = undefined;
    return this.flush();
  }

  private async drain() {
    while (this.tasks.size) {
      const [key, task] = this.tasks.entries().next().value!;
      this.tasks.delete(key);
      try {
        await task();
      } catch (error) {
        if (!this.tasks.has(key)) this.tasks = new Map([[key, task], ...this.tasks]);
        this.error = String(error);
        this.notify({ pending: true, error: this.error });
        throw error;
      }
    }
    this.notify({ pending: false });
  }
}
