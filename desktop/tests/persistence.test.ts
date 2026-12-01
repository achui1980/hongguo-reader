import { test } from "node:test";
import assert from "node:assert/strict";
import { SaveQueue } from "../src/persistence.ts";

test("enqueue just after an empty flush still saves before its flush resolves", async () => {
  const queue = new SaveQueue();
  void queue.flush();
  let saved = false;
  queue.enqueue("settings", async () => { saved = true; });
  await queue.flush();
  assert.equal(saved, true);
});

test("serializes writes and coalesces only queued snapshots, keeping the newest position", async () => {
  let release!: () => void;
  const gate = new Promise<void>((resolve) => { release = resolve; });
  const stored: number[] = [];
  const queue = new SaveQueue();
  queue.enqueue("position:a", async () => { await gate; stored.push(1); });
  queue.enqueue("position:a", async () => { stored.push(2); });
  queue.enqueue("position:a", async () => { stored.push(3); });
  queue.enqueue("settings", async () => { stored.push(4); });
  release();
  await queue.flush();
  assert.deepEqual(stored, [1, 3, 4]);
});

test("failed saves remain retryable and flush does not claim success or drop other tasks", async () => {
  const queue = new SaveQueue();
  let broken = true;
  const saved: string[] = [];
  queue.enqueue("position", async () => { if (broken) throw Error("disk full"); saved.push("position"); });
  queue.enqueue("settings", async () => { saved.push("settings"); });
  await assert.rejects(queue.flush(), /disk full/);
  assert.deepEqual(saved, []);
  broken = false;
  await queue.retry();
  assert.deepEqual(saved, ["position", "settings"]);
});

test("a failed old snapshot cannot replace a newer queued one", async () => {
  let reject!: (e: Error) => void;
  const gate = new Promise<void>((_resolve, failure) => { reject = failure; });
  const saved: number[] = [];
  const queue = new SaveQueue();
  queue.enqueue("position", () => gate);
  queue.enqueue("position", async () => { saved.push(2); });
  reject(Error("temporarily offline"));
  await assert.rejects(queue.flush());
  await queue.retry();
  assert.deepEqual(saved, [2]);
});
