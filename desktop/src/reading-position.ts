import type { Position } from "./local-library";

const encoder = new TextEncoder();

export function utf8Offset(text: string, utf16: number): number {
  let units = 0, bytes = 0;
  for (const character of text) {
    if (units + character.length > utf16) break;
    units += character.length;
    bytes += encoder.encode(character).length;
  }
  return bytes;
}

export function utf16Offset(text: string, utf8: number): number {
  let units = 0, bytes = 0;
  for (const character of text) {
    const length = encoder.encode(character).length;
    if (bytes + length > utf8) break;
    units += character.length;
    bytes += length;
  }
  return units;
}

// Measure an actual glyph at the viewport edge; proportions of scrollHeight drift
// when fonts, width or paragraph spacing change. Empty paragraphs still consume LF.
export function visiblePosition(body: HTMLElement, viewport: Element, lineHeight: number): Pick<Position, "scroll" | "text_anchor"> {
  const top = viewport.getBoundingClientRect().top;
  const scroll = Math.max(0, top - body.getBoundingClientRect().top);
  if (!scroll) return { scroll: 0, text_anchor: [0, 0] };
  let bytes = 0;
  const paragraphs = [...body.children];
  for (const paragraph of paragraphs) {
    const text = paragraph.textContent;
    if (paragraph.getBoundingClientRect().bottom < top && paragraph !== paragraphs.at(-1)) {
      bytes += encoder.encode(text).length + 1;
      continue;
    }
    const node = paragraph.firstChild;
    if (!text || node?.nodeType !== Node.TEXT_NODE) {
      const fraction = Math.max(0, Math.min(1, (top - paragraph.getBoundingClientRect().top) / lineHeight));
      return { scroll, text_anchor: [bytes, fraction] };
    }
    const offsets = [0];
    for (const character of text) offsets.push(offsets.at(-1)! + character.length);
    const range = document.createRange();
    const rectAt = (index: number) => {
      range.setStart(node, offsets[index]);
      range.setEnd(node, offsets[index + 1]);
      return range.getClientRects()[0] ?? paragraph.getBoundingClientRect();
    };
    let low = 0, high = offsets.length - 2;
    while (low < high) {
      const middle = Math.floor((low + high) / 2);
      if (rectAt(middle).bottom <= top) low = middle + 1;
      else high = middle;
    }
    const rect = rectAt(low);
    const fraction = Math.max(0, Math.min(1, (top - rect.top) / lineHeight));
    return { scroll, text_anchor: [bytes + utf8Offset(text, offsets[low]), fraction] };
  }
  return { scroll, text_anchor: [0, 0] };
}
