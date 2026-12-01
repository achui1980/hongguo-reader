import { useImperativeHandle, useLayoutEffect, useRef, type Ref } from "react";
import { Button } from "./components/ui/button";
import type { LocalChapter, Position, ReadingSettings } from "./local-library";
import { utf16Offset, visiblePosition } from "./reading-position";

type Props = {
  chapter: LocalChapter;
  settings: ReadingSettings;
  onSelect: (id: string) => void;
  onPosition: (bookId: string, position: Position) => void;
  ref?: Ref<{ capture: () => void }>;
};

export function LocalReader({ chapter, settings, onSelect, onPosition, ref }: Props) {
  const text = useRef<HTMLDivElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const layout = useRef(settings);
  const index = chapter.catalog.findIndex(({ id }) => id === chapter.chapter_id);
  const title = chapter.catalog[index]?.title;
  const report = useRef(onPosition);
  useLayoutEffect(() => { report.current = onPosition; }, [onPosition]);

  function capture() {
    const body = text.current;
    const viewport = body?.closest(".workspace");
    if (!body || !viewport) return;
    report.current(chapter.book_id, {
      item_id: chapter.chapter_id, chapter_title: title,
      ...visiblePosition(body, viewport, layout.current.font_size * layout.current.line_height),
    });
  }
  useImperativeHandle(ref, () => ({ capture }));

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
    let remaining = anchor[0];
    for (const paragraph of body.children) {
      const content = paragraph.firstChild;
      const bytes = encoder.encode(paragraph.textContent);
      if (remaining > bytes.length && paragraph.nextElementSibling) {
        remaining -= bytes.length + 1;
        continue;
      }
      const offset = utf16Offset(paragraph.textContent, remaining);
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

  useLayoutEffect(() => {
    const viewport = text.current?.closest(".workspace");
    if (!viewport) return;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const save = () => { clearTimeout(timer); timer = undefined; capture(); };
    const onScroll = () => {
      // A periodic trailing snapshot also saves during continuous scrolling.
      if (!timer) timer = setTimeout(save, 700);
    };
    viewport.addEventListener("scroll", onScroll, { passive: true });
    capture();
    return () => { viewport.removeEventListener("scroll", onScroll); save(); };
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
