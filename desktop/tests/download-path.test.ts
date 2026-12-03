import test from "node:test";
import assert from "node:assert/strict";
import { suggestedChapterMp3Path } from "../src/download-path.ts";

test("suggestedChapterMp3Path sanitizes illegal filename characters, trims trailing separators, and preserves Windows/POSIX separators", () => {
  assert.equal(
    suggestedChapterMp3Path("/Users/portz/Downloads/", '第1章 <夜航>:"雾"|?*\\\n'),
    "/Users/portz/Downloads/栖读 - 第1章 _夜航___雾_____.mp3",
  );
  assert.equal(
    suggestedChapterMp3Path("C:\\Users\\portz\\Downloads\\", "  "),
    "C:\\Users\\portz\\Downloads\\栖读 - 章节.mp3",
  );
  const longTitle = "甲".repeat(80);
  assert.equal(
    suggestedChapterMp3Path("", longTitle),
    `栖读 - ${"甲".repeat(60)}.mp3`,
  );
});
