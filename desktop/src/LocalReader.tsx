import { useImperativeHandle, useLayoutEffect, useRef, useState, type Ref } from "react";
import { Button } from "./components/ui/button";
import { BottomLatch } from "./bottom-latch";
import type { BookSource, LocalChapter, Position, ReadingSettings } from "./local-library";
import { utf16Offset, visiblePosition } from "./reading-position";
import { rangeForBytes } from "./reader-range";
import type { TextMatch } from "./text-find";

export type ReaderHandle = { capture: () => Position | undefined; locate: (match: TextMatch | undefined) => void };

type Props = {
  chapter: LocalChapter;
  settings: ReadingSettings;
  overlayOpen?: boolean;
  onSelect: (id: string) => void;
  onPosition: (bookId: string, position: Position, origin?: BookSource) => void;
  initialMatch?: TextMatch;
  ref?: Ref<ReaderHandle>;
};

let lastAutoNextAt = 0;

export function LocalReader({ chapter, settings, overlayOpen = false, onSelect, onPosition, initialMatch, ref }: Props) {
  const text = useRef<HTMLDivElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const layout = useRef(settings);
  const overlay = useRef(overlayOpen);
  const select = useRef(onSelect);
  const [latch] = useState(() => new BottomLatch());
  const [activeMatch, setActiveMatch] = useState(initialMatch);
  const [highlights, setHighlights] = useState<{ left: number; top: number; width: number; height: number }[]>([]);
  const scrollToMatch = useRef(Boolean(initialMatch));
  const index = chapter.catalog.findIndex(({ id }) => id === chapter.chapter_id);
  const title = chapter.catalog[index]?.title;
  const previous = chapter.catalog[index - 1];
  const next = chapter.catalog[index + 1];
  const nextId = useRef(next?.id);
  const report = useRef(onPosition);
  useLayoutEffect(() => {
    report.current = onPosition;
    overlay.current = overlayOpen;
    select.current = onSelect;
    nextId.current = next?.id;
  }, [onPosition, overlayOpen, onSelect, next]);

  function capture() {
    const body = text.current;
    const viewport = body?.closest(".workspace");
    if (!body || !viewport) return;
    const position: Position = {
      item_id: chapter.chapter_id, chapter_title: title,
      ...visiblePosition(body, viewport, layout.current.font_size * layout.current.line_height),
    };
    report.current(chapter.book_id, position, chapter.origin);
    return position;
  }
  useImperativeHandle(ref, () => ({ capture, locate: (match) => { scrollToMatch.current = Boolean(match); setActiveMatch(match ? { ...match } : undefined); } }));

  useLayoutEffect(() => {
    layout.current = settings;
    const viewport = text.current?.closest<HTMLElement>(".workspace");
    if (!viewport) return;
    const revision = `${chapter.book_id}:${chapter.chapter_id}`;
    const hasContent = chapter.chapter_text.trim().length > 0;
    const isBottom = viewport.scrollTop + viewport.clientHeight >= viewport.scrollHeight - 8;
    const allowed = Boolean(
      !document.body.inert
      && !overlayOpen
      && settings.auto_next_chapter
      && hasContent
      && next?.id,
    );
    latch.update(revision, isBottom, false, allowed);
  }, [chapter.book_id, chapter.chapter_id, chapter.chapter_text, latch, next?.id, overlayOpen, settings]);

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
        // A collapsed range at a wrapped-line boundary can point to the previous
        // line. Measure the same next glyph that visiblePosition used to capture.
        const character = content.nodeType === Node.TEXT_NODE ? Array.from(paragraph.textContent.slice(offset))[0] : undefined;
        if (character) range.setEnd(content, offset + character.length);
        else range.collapse(true);
      }
      const top = (range.getClientRects()[0] ?? paragraph.getBoundingClientRect()).top;
      const { font_size, line_height } = layout.current;
      viewport.scrollTop = top - viewport.getBoundingClientRect().top + anchor[1] * font_size * line_height;
      break;
    }
  }, [chapter]);

  useLayoutEffect(() => {
    setActiveMatch(initialMatch);
    scrollToMatch.current = Boolean(initialMatch);
  }, [chapter, initialMatch]);

  useLayoutEffect(() => {
    const body = text.current, article = body?.closest("article"), viewport = body?.closest(".workspace");
    if (!activeMatch || !body || !article || !viewport) { setHighlights([]); return; }
    function measure() {
      if (!body || !article || !viewport || !activeMatch) return;
      const rects = [...rangeForBytes(body, activeMatch.start, activeMatch.end).getClientRects()];
      const origin = article.getBoundingClientRect();
      if (scrollToMatch.current && rects[0]) {
        // Align the actual glyph, not the gap above it: a legacy anchor's
        // non-negative line fraction cannot encode an eight-pixel leading gap.
        viewport.scrollTop += rects[0].top - viewport.getBoundingClientRect().top;
        scrollToMatch.current = false;
      }
      setHighlights(rects.map((rect) => ({ left: rect.left - origin.left, top: rect.top - origin.top, width: rect.width, height: rect.height })));
    }
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(body);
    observer.observe(article);
    window.addEventListener("resize", measure);
    return () => { observer.disconnect(); window.removeEventListener("resize", measure); };
  }, [activeMatch, settings]);

  useLayoutEffect(() => {
    const viewport = text.current?.closest<HTMLElement>(".workspace");
    if (!viewport) return;
    const revision = `${chapter.book_id}:${chapter.chapter_id}`;
    const hasContent = chapter.chapter_text.trim().length > 0;
    const isBottom = () => viewport.scrollTop + viewport.clientHeight >= viewport.scrollHeight - 8;
    const isAllowed = () => Boolean(
      !document.body.inert
      && !overlay.current
      && layout.current.auto_next_chapter
      && hasContent
      && nextId.current,
    );
    const checkBottom = (downward: boolean) => {
      if (latch.update(revision, isBottom(), downward, isAllowed()) && nextId.current) {
        lastAutoNextAt = performance.now();
        select.current(nextId.current);
      }
    };
    let timer: ReturnType<typeof setTimeout> | undefined;
    let rafId: number | undefined;
    let lastBlockedWheelAt = lastAutoNextAt;
    const save = () => { clearTimeout(timer); timer = undefined; capture(); };
    const onScroll = () => {
      // A periodic trailing snapshot also saves during continuous scrolling.
      if (!timer) timer = setTimeout(save, 700);
      checkBottom(false);
    };
    const onWheel = (event: WheelEvent) => {
      if (event.ctrlKey || event.metaKey) return;
      const now = performance.now();
      if (lastBlockedWheelAt > 0 && now - lastBlockedWheelAt < 140) {
        lastBlockedWheelAt = now;
        return;
      }
      lastBlockedWheelAt = 0;
      const lineHeight = layout.current.font_size * layout.current.line_height;
      const scale = event.deltaMode === 1 ? lineHeight : event.deltaMode === 2 ? viewport.clientHeight : 1;
      if (event.deltaY * scale < 4) return;
      checkBottom(true);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.repeat || event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
      if (event.key !== "PageDown" && event.key !== "End") return;
      if (event.target instanceof Element && event.target.closest("button, a, input, select, textarea, [contenteditable]")) return;
      if (rafId !== undefined) cancelAnimationFrame(rafId);
      rafId = requestAnimationFrame(() => { rafId = undefined; checkBottom(true); });
    };
    // Initialize the revision without arming so initial bottom render never auto-advances.
    latch.update(revision, isBottom(), false, isAllowed());
    viewport.addEventListener("scroll", onScroll, { passive: true });
    viewport.addEventListener("wheel", onWheel, { passive: true });
    window.addEventListener("keydown", onKeyDown);
    capture();
    return () => {
      if (rafId !== undefined) cancelAnimationFrame(rafId);
      viewport.removeEventListener("scroll", onScroll);
      viewport.removeEventListener("wheel", onWheel);
      window.removeEventListener("keydown", onKeyDown);
      save();
    };
  }, [chapter, latch]);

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
      <div className="find-highlight-layer" aria-hidden="true">{highlights.map((style, index) => <span key={index} data-find-highlight style={style} />)}</div>
      <nav className="chapter-controls" aria-label="章节导航">
        <Button variant="ghost" disabled={!previous} onClick={() => previous && onSelect(previous.id)}>上一章</Button>
        <Button variant="ghost" disabled={!next} onClick={() => next && onSelect(next.id)}>下一章</Button>
      </nav>
    </article>
  );
}
