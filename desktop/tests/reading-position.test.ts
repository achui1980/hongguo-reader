import { test } from "node:test";
import assert from "node:assert/strict";
import { followScrollDelta, selectionStartUtf8, utf8Offset, utf16Offset } from "../src/reading-position.ts";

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

test("followScrollDelta keeps visible chunks still and aligns offscreen chunks to viewport top", () => {
  assert.equal(followScrollDelta(140, 200, 100, 500), 0);
  assert.equal(followScrollDelta(80, 130, 100, 500), -20);
  assert.equal(followScrollDelta(560, 630, 100, 500), 460);
  // Oversized chunk taller than viewport stays still once aligned to viewport top
  assert.equal(followScrollDelta(100, 900, 100, 500), 0);
  assert.equal(followScrollDelta(120, 900, 100, 500), 20);
});

test("selectionStartUtf8 handles mid-paragraph emoji text nodes, trailing selections past body, and rejects collapsed or external selections", () => {
  const makeParagraph = (text: string) => {
    const textNode = { nodeType: 3, textContent: text };
    const p = {
      nodeType: 1,
      textContent: text,
      firstChild: textNode,
      contains: (target: unknown) => target === p || target === textNode,
    };
    return { p, textNode };
  };
  const p0 = makeParagraph("首段。"); // 9 bytes + 1 LF = 10 bytes
  const p1 = makeParagraph("甲😀乙丙"); // "甲"(3) + "😀"(4, 2 UTF-16 units) = 7 bytes at UTF-16 offset 3
  const outside = { nodeType: 1 };
  const body = {
    children: [p0.p, p1.p],
    contains: (target: unknown) => target === body || p0.p.contains(target) || p1.p.contains(target),
  } as unknown as HTMLElement;

  const makeSel = (startContainer: unknown, startOffset: number, endContainer: unknown, isCollapsed = false) =>
    ({
      rangeCount: 1,
      isCollapsed,
      getRangeAt: () => ({ startContainer, startOffset, endContainer }),
    }) as unknown as Selection;

  // Mid-paragraph selection starting at "乙" (UTF-16 index 3 after "甲😀")
  assert.equal(selectionStartUtf8(body, makeSel(p1.textNode, 3, p1.textNode)), 10 + 7);
  // Selection starting inside last paragraph whose endContainer extends past body onto .chapter-controls
  assert.equal(selectionStartUtf8(body, makeSel(p1.textNode, 0, outside)), 10);
  // Collapsed selection -> undefined
  assert.equal(selectionStartUtf8(body, makeSel(p1.textNode, 1, p1.textNode, true)), undefined);
  // Selection starting outside body -> undefined
  assert.equal(selectionStartUtf8(body, makeSel(outside, 0, outside)), undefined);
});
