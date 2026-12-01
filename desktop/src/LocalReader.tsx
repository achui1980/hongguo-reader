import { useLayoutEffect, useRef } from "react";
import { Button } from "./components/ui/button";
import type { LocalChapter, ReadingSettings } from "./local-library";

type Props = {
  chapter: LocalChapter;
  settings: ReadingSettings;
  onSelect: (id: string) => void;
};

export function LocalReader({ chapter, settings, onSelect }: Props) {
  const text = useRef<HTMLDivElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const layout = useRef(settings);
  const index = chapter.catalog.findIndex(({ id }) => id === chapter.chapter_id);
  const title = chapter.catalog[index]?.title;

  useLayoutEffect(() => { layout.current = settings; }, [settings]);

  useLayoutEffect(() => {
    const body = text.current;
    const viewport = body?.closest(".workspace");
    if (!body || !viewport) return;
    heading.current?.focus({ preventScroll: true });
    viewport.scrollTop = 0;
    const position = chapter.position;
    if (!position || (!position.scroll && !position.text_anchor?.[0] && !position.text_anchor?.[1])) return;

    const bodyTop = body.getBoundingClientRect().top - viewport.getBoundingClientRect().top;
    const anchor = position.text_anchor;
    if (!anchor) {
      viewport.scrollTop = bodyTop + position.scroll;
      return;
    }
    // Legacy anchors are UTF-8 byte offsets; DOM Range uses UTF-16 offsets.
    const encoder = new TextEncoder();
    const decoder = new TextDecoder("utf-8", { ignoreBOM: true });
    let remaining = anchor[0];
    for (const paragraph of body.children) {
      const content = paragraph.firstChild;
      const bytes = encoder.encode(paragraph.textContent);
      if (remaining > bytes.length && paragraph.nextElementSibling) {
        remaining -= bytes.length + 1;
        continue;
      }
      const offset = Math.min(decoder.decode(bytes.subarray(0, remaining)).length, paragraph.textContent.length);
      const range = document.createRange();
      if (content) {
        range.setStart(content, offset);
        range.collapse(true);
      }
      const top = (range.getClientRects()[0] ?? paragraph.getBoundingClientRect()).top;
      const { font_size, line_height } = layout.current;
      viewport.scrollTop = top - viewport.getBoundingClientRect().top + anchor[1] * font_size * line_height;
      break;
    }
  }, [chapter]);

  const previous = chapter.catalog[index - 1];
  const next = chapter.catalog[index + 1];
  return (
    <article className="chapter" style={{ maxWidth: settings.text_width + 56 }}>
      <header className="chapter-heading">
        <p className="eyebrow">{chapter.book_title} / 第 {index + 1} 章</p>
        <h1 ref={heading} tabIndex={-1}>{title}</h1>
      </header>
      <div className="chapter-text local-text" ref={text} style={{ fontSize: settings.font_size, lineHeight: settings.line_height }}>
        {chapter.chapter_text.split("\n").map((line, number) => (
          <p key={number} style={{ marginTop: number ? settings.paragraph_gap : 0 }}>{line || <br />}</p>
        ))}
      </div>
      <nav className="chapter-controls" aria-label="章节导航">
        <Button variant="ghost" disabled={!previous} onClick={() => previous && onSelect(previous.id)}>上一章</Button>
        <Button variant="ghost" disabled={!next} onClick={() => next && onSelect(next.id)}>下一章</Button>
      </nav>
    </article>
  );
}
