import { test } from "node:test";
import assert from "node:assert/strict";
import { BottomLatch } from "../src/bottom-latch.ts";

test("initial bottom render never fires without a deliberate downward gesture, and fires at most once per chapter revision", () => {
  const latch = new BottomLatch();
  assert.equal(latch.update("100:10", true, false, true), false, "short chapter already at bottom must not fire on mount");
  assert.equal(latch.update("100:10", true, true, false), false, "disallowed gesture must disarm rather than fire");
  assert.equal(latch.update("100:10", true, false, true), false, "must stay disarmed after disallowed frame");
  assert.equal(latch.update("100:10", false, true, true), false, "downward gesture mid-chapter arms without firing");
  assert.equal(latch.update("100:10", true, false, true), true, "reaching bottom after arming fires once");
  assert.equal(latch.update("100:10", true, true, true), false, "same chapter revision must not fire a second time");
  assert.equal(latch.update("100:11", true, false, true), false, "new chapter revision resets armed and fired flags");
  assert.equal(latch.update("100:11", true, true, true), true, "new chapter revision can fire once on downward gesture at bottom");
});
