import { test } from "node:test";
import assert from "node:assert/strict";
import { utf8Offset, utf16Offset } from "../src/reading-position.ts";

test("positions retain Chinese, emoji, newlines and a BOM using UTF-8 bytes, not JS offsets", () => {
  const text = "\uFEFF甲😀\n乙";
  for (const [utf16, utf8] of [[0, 0], [1, 3], [2, 6], [4, 10], [5, 11], [6, 14]]) {
    assert.equal(utf8Offset(text, utf16), utf8);
    assert.equal(utf16Offset(text, utf8), utf16);
  }
});

test("out-of-range and partial multibyte offsets resolve to valid character boundaries", () => {
  assert.equal(utf8Offset("甲😀乙", 2), 3);
  assert.equal(utf8Offset("甲😀乙", 999), 10);
  assert.equal(utf16Offset("甲😀乙", 4), 1);
  assert.equal(utf16Offset("甲😀乙", 999), 4);
});
