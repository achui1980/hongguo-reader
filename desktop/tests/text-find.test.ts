import { test } from "node:test";
import assert from "node:assert/strict";
import { findMatches, stepMatch, matchStillValid } from "../src/text-find.ts";

test("literal non-overlapping matches retain UTF-8 offsets and trim only the query", () => {
  assert.deepEqual(findMatches("甲😀星光。\n星光.*星光", " 星光 "), [
    { start: 7, end: 13 }, { start: 17, end: 23 }, { start: 25, end: 31 },
  ]);
  assert.deepEqual(findMatches(".* aaA aaaa", ".*"), [{ start: 0, end: 2 }]);
  assert.deepEqual(findMatches("aaaa", "aa"), [{ start: 0, end: 2 }, { start: 2, end: 4 }]);
  assert.deepEqual(findMatches("AaA", "a"), [{ start: 1, end: 2 }]);
  assert.deepEqual(findMatches("甲😀", "  \n "), []);
});

test("previous and next wrap and empty results have no selected index", () => {
  assert.equal(stepMatch(-1, 3, 1), 0);
  assert.equal(stepMatch(-1, 3, -1), 2);
  assert.equal(stepMatch(2, 3, 1), 0);
  assert.equal(stepMatch(0, 3, -1), 2);
  assert.equal(stepMatch(0, 0, 1), -1);
});

test("cross-chapter jumps validate the exact byte range against current text", () => {
  assert.equal(matchStillValid("甲😀星光", { start: 7, end: 13 }, "星光"), true);
  assert.equal(matchStillValid("甲😀别字", { start: 7, end: 13 }, "星光"), false);
  assert.equal(matchStillValid("甲😀星光", { start: 4, end: 13 }, "星光"), false);
  assert.equal(matchStillValid("甲😀星光", { start: 7, end: 99 }, "星光"), false);
});
