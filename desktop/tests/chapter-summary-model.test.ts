import assert from "node:assert/strict";
import test from "node:test";
import { pacingMeta } from "../src/chapter-summary-model.ts";

test("pacingMeta maps all four chapter pacing tiers to Chinese labels and badge classes", () => {
  assert.deepEqual(pacingMeta("climax"), {
    label: "高潮冲突",
    className: "heatmap-score-5",
  });
  assert.deepEqual(pacingMeta("plot"), {
    label: "主线推进",
    className: "heatmap-score-4",
  });
  assert.deepEqual(pacingMeta("setup"), {
    label: "伏笔铺垫",
    className: "heatmap-score-3",
  });
  assert.deepEqual(pacingMeta("filler"), {
    label: "日常水章",
    className: "heatmap-score-2",
  });
});
