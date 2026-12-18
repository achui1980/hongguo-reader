import { utf16Offset } from "./reading-position";

// Text stays in its original paragraph nodes: highlights must not change the
// UTF-8/DOM mapping used by reading progress and bookmarks.
export function rangeForBytes(body: HTMLElement, start: number, end: number): Range {
  const encoder = new TextEncoder();
  function point(bytes: number): [Node, number] {
    for (const paragraph of body.children) {
      const size = encoder.encode(paragraph.textContent).length;
      if (bytes > size && paragraph.nextElementSibling) { bytes -= size + 1; continue; }
      const node = paragraph.firstChild;
      return node?.nodeType === Node.TEXT_NODE ? [node, utf16Offset(paragraph.textContent, bytes)] : [paragraph, 0];
    }
    return [body, 0];
  }
  const range = document.createRange();
  range.setStart(...point(start));
  range.setEnd(...point(end));
  return range;
}
