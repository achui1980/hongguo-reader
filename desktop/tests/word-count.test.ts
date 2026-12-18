import { test } from "node:test";
import assert from "node:assert/strict";
import { formatWordCount } from "../src/word-count.ts";

test("formats valid counts and treats absent or invalid values as unknown", () => {
  assert.equal(formatWordCount("320000"), "32 万字");
  assert.equal(formatWordCount("12345"), "1.23 万字");
  assert.equal(formatWordCount("9999"), "9999 字");
  assert.equal(formatWordCount("0"), "0 字");
  for (const value of [undefined, "", "-1", "12.5", "NaN"]) assert.equal(formatWordCount(value), "字数暂无");
});
