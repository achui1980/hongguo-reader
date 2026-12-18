import { useEffect, useImperativeHandle, useLayoutEffect, useRef, useState, type Ref } from "react";
import { Button } from "./components/ui/button";
import { BottomLatch } from "./bottom-latch";
import type { BookSource, LocalChapter, Position, ReadingSettings, SpokenRange } from "./local-library";
import { followScrollDelta, selectionStartUtf8, utf16Offset, visiblePosition } from "./reading-position";
import { rangeForBytes } from "./reader-range";
import type { TextMatch } from "./text-find";

export type ReaderHandle = {
  capture: () => Position | undefined;
  locate: (match: TextMatch | undefined) => void;
  speechStartAnchor: () => number;
};

type Props = {
  chapter: LocalChapter;
  settings: ReadingSettings;
  overlayOpen?: boolean;
  spokenRange?: SpokenRange;
  followSpoken?: boolean;
  autoScrolling?: boolean;
  stopAtChapterEnd?: boolean;
  onPauseAutoScroll: () => void;
  onStopAutoScroll: () => void;
  onSelect: (id: string, markCurrentRead?: boolean) => void;
  onPosition: (bookId: string, position: Position, origin?: BookSource) => void;
  onHumanScroll?: () => void;
  initialMatch?: TextMatch;
  ref?: Ref<ReaderHandle>;
};

let lastAutoNextAt = 0;

export function LocalReader({ chapter, settings, overlayOpen = false, spokenRange, followSpoken = false, autoScrolling = false, stopAtChapterEnd = false, onPauseAutoScroll, onStopAutoScroll, onSelect, onPosition, onHumanScroll, initialMatch, ref }: Props) {
  const text = useRef<HTMLDivElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const layout = useRef(settings);
  const overlay = useRef(overlayOpen);
  const following = useRef(followSpoken);
  const select = useRef(onSelect);
  const humanScroll = useRef(onHumanScroll);
  const previousId = useRef<string | undefined>(undefined);
  const programmaticScrollTop = useRef<number | undefined>(undefined);
  const lastScrollTop = useRef(0);
  const lastHumanScrollReportAt = useRef(0);
  const [latch] = useState(() => new BottomLatch());
  const [activeMatch, setActiveMatch] = useState(initialMatch);
  const [highlights, setHighlights] = useState<{ left: number; top: number; width: number; height: number }[]>([]);
  const [spokenHighlights, setSpokenHighlights] = useState<{ left: number; top: number; width: number; height: number }[]>([]);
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
    following.current = followSpoken;
    select.current = onSelect;
    humanScroll.current = onHumanScroll;
    previousId.current = previous?.id;
    nextId.current = next?.id;
  }, [onPosition, overlayOpen, followSpoken, onSelect, onHumanScroll, previous, next]);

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
  function speechStartAnchor() {
    const body = text.current;
    const viewport = body?.closest(".workspace");
    if (!body || !viewport) return 0;
    const selected = selectionStartUtf8(body, window.getSelection());
    if (selected !== undefined) return selected;
    return visiblePosition(body, viewport, layout.current.font_size * layout.current.line_height).text_anchor?.[0] ?? 0;
  }
  useImperativeHandle(ref, () => ({
    capture,
    locate: (match) => { scrollToMatch.current = Boolean(match); setActiveMatch(match ? { ...match } : undefined); },
    speechStartAnchor,
  }));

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
      && !followSpoken
      && settings.auto_next_chapter
      && hasContent
      && next?.id,
    );
    latch.update(revision, isBottom, false, allowed);
  }, [chapter.book_id, chapter.chapter_id, chapter.chapter_text, latch, next?.id, overlayOpen, followSpoken, settings]);

  useLayoutEffect(() => {
    const body = text.current;
    const viewport = body?.closest(".workspace");
    if (!body || !viewport) return;
    heading.current?.focus({ preventScroll: true });
    viewport.scrollTop = 0;
    const position = chapter.position;
    if (!position || (!position.scroll && !position.text_anchor?.[0] && !position.text_anchor?.[1])) {
      programmaticScrollTop.current = viewport.scrollTop;
      lastScrollTop.current = viewport.scrollTop;
      return;
    }

    const bodyTop = body.getBoundingClientRect().top - viewport.getBoundingClientRect().top;
    const anchor = position.text_anchor;
    if (!anchor) {
      viewport.scrollTop = bodyTop + position.scroll;
      programmaticScrollTop.current = viewport.scrollTop;
      lastScrollTop.current = viewport.scrollTop;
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
    programmaticScrollTop.current = viewport.scrollTop;
    lastScrollTop.current = viewport.scrollTop;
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
        programmaticScrollTop.current = viewport.scrollTop;
        lastScrollTop.current = viewport.scrollTop;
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
    const body = text.current, article = body?.closest("article"), viewport = body?.closest<HTMLElement>(".workspace");
    if (!spokenRange || spokenRange.end <= spokenRange.start || !body || !article || !viewport) {
      setSpokenHighlights([]);
      return;
    }
    const { start, end } = spokenRange;
    function measureSpoken() {
      if (!body || !article || !viewport) return;
      let rects = [...rangeForBytes(body, start, end).getClientRects()];
      if (rects.length > 0 && followSpoken) {
        const viewportRect = viewport.getBoundingClientRect();
        const minTop = Math.min(...rects.map((r) => r.top));
        const maxBottom = Math.max(...rects.map((r) => r.bottom));
        const delta = followScrollDelta(minTop, maxBottom, viewportRect.top, viewport.clientHeight);
        if (Math.abs(delta) >= 1) {
          viewport.scrollTop += delta;
          programmaticScrollTop.current = viewport.scrollTop;
          lastScrollTop.current = viewport.scrollTop;
          rects = [...rangeForBytes(body, start, end).getClientRects()];
        }
      }
      const origin = article.getBoundingClientRect();
      setSpokenHighlights(rects.map((rect) => ({
        left: rect.left - origin.left,
        top: rect.top - origin.top,
        width: rect.width,
        height: rect.height,
      })));
    }
    measureSpoken();
    const observer = new ResizeObserver(measureSpoken);
    observer.observe(body);
    observer.observe(article);
    window.addEventListener("resize", measureSpoken);
    return () => { observer.disconnect(); window.removeEventListener("resize", measureSpoken); };
  }, [spokenRange?.start, spokenRange?.end, followSpoken, settings]);

  useEffect(() => {
    if (!autoScrolling || overlayOpen || followSpoken || !chapter.chapter_text.trim()) return;
    const viewport = text.current?.closest<HTMLElement>(".workspace");
    if (!viewport) return;
    let frame = 0;
    let previousTime: number | undefined;
    let position = viewport.scrollTop;
    let advancing = false;
    const pause = () => onPauseAutoScroll();
    const onKey = (event: KeyboardEvent) => {
      if (!event.defaultPrevented && !event.altKey && !event.ctrlKey && !event.metaKey &&
          !(event.target instanceof Element && event.target.closest("button, a, input, select, textarea, [contenteditable]")) &&
          ["PageUp", "PageDown", "Home", "End", "ArrowUp", "ArrowDown", " "].includes(event.key)) pause();
    };
    const tick = (now: number) => {
      if (document.body.inert || document.hidden) { pause(); return; }
      if (previousTime !== undefined) {
        position = Math.max(position, viewport.scrollTop) + Math.min(now - previousTime, 100) * settings.auto_scroll_speed / 1000;
        viewport.scrollTop = position;
        programmaticScrollTop.current = viewport.scrollTop;
        if (viewport.scrollTop + viewport.clientHeight >= viewport.scrollHeight - 1) {
          if (!advancing) {
            advancing = true;
            if (stopAtChapterEnd) onStopAutoScroll();
            else if (next?.id) onSelect(next.id, true);
            else pause();
          }
          return;
        }
      }
      previousTime = now;
      frame = requestAnimationFrame(tick);
    };
    viewport.addEventListener("wheel", pause, { passive: true });
    viewport.addEventListener("touchstart", pause, { passive: true });
    viewport.addEventListener("pointerdown", pause, { passive: true });
    window.addEventListener("keydown", onKey);
    frame = requestAnimationFrame(tick);
    return () => {
      cancelAnimationFrame(frame);
      viewport.removeEventListener("wheel", pause);
      viewport.removeEventListener("touchstart", pause);
      viewport.removeEventListener("pointerdown", pause);
      window.removeEventListener("keydown", onKey);
    };
  }, [autoScrolling, overlayOpen, followSpoken, settings.auto_scroll_speed, chapter, next?.id, stopAtChapterEnd, onPauseAutoScroll, onStopAutoScroll, onSelect]);

  useLayoutEffect(() => {
    const viewport = text.current?.closest<HTMLElement>(".workspace");
    if (!viewport) return;
    const revision = `${chapter.book_id}:${chapter.chapter_id}`;
    const hasContent = chapter.chapter_text.trim().length > 0;
    const isBottom = () => viewport.scrollTop + viewport.clientHeight >= viewport.scrollHeight - 8;
    const isTop = () => viewport.scrollTop <= 8;
    const isAllowed = () => Boolean(
      !document.body.inert
      && !overlay.current
      && !following.current
      && layout.current.auto_next_chapter
      && hasContent
      && nextId.current,
    );
    const checkBottom = (downward: boolean) => {
      if (latch.update(revision, isBottom(), downward && !following.current, isAllowed()) && nextId.current) {
        lastAutoNextAt = performance.now();
        select.current(nextId.current, true);
      }
    };
    const checkPrevious = (upward: boolean) => {
      const previousChapterId = previousId.current;
      if (!upward || !isTop() || !previousChapterId || !hasContent || document.body.inert || overlay.current || following.current) return;
      const now = performance.now();
      if (now - lastAutoNextAt < 140) return;
      lastAutoNextAt = now;
      select.current(previousChapterId);
    };
    let timer: ReturnType<typeof setTimeout> | undefined;
    let rafId: number | undefined;
    let lastBlockedWheelAt = lastAutoNextAt;
    let lastUserScrollIntentAt = 0;
    let pointerDown = false;
    const save = () => { clearTimeout(timer); timer = undefined; capture(); };
    const onScroll = () => {
      // A periodic trailing snapshot also saves during continuous scrolling.
      if (!timer) timer = setTimeout(save, 700);
      const currentTop = viewport.scrollTop;
      if (programmaticScrollTop.current !== undefined && Math.abs(currentTop - programmaticScrollTop.current) < 2) {
        programmaticScrollTop.current = undefined;
        lastScrollTop.current = currentTop;
      } else {
        const moved = Math.abs(currentTop - lastScrollTop.current) > 0.5;
        lastScrollTop.current = currentTop;
        const now = performance.now();
        const userInitiated = pointerDown || (lastUserScrollIntentAt > 0 && now - lastUserScrollIntentAt < 1500);
        if (moved && userInitiated && !document.body.inert && !following.current && hasContent) {
          if (lastHumanScrollReportAt.current === 0 || now - lastHumanScrollReportAt.current >= 1000) {
            lastHumanScrollReportAt.current = now;
            humanScroll.current?.();
          }
        }
      }
      checkBottom(false);
    };
    const onWheel = (event: WheelEvent) => {
      if (event.ctrlKey || event.metaKey) return;
      const now = performance.now();
      if (event.deltaY !== 0 && !document.body.inert) {
        lastUserScrollIntentAt = now;
      }
      if (lastBlockedWheelAt > 0 && now - lastBlockedWheelAt < 140) {
        lastBlockedWheelAt = now;
        return;
      }
      lastBlockedWheelAt = 0;
      const lineHeight = layout.current.font_size * layout.current.line_height;
      const scale = event.deltaMode === 1 ? lineHeight : event.deltaMode === 2 ? viewport.clientHeight : 1;
      const delta = event.deltaY * scale;
      if (delta <= -4) {
        checkPrevious(true);
        return;
      }
      if (delta < 4) return;
      checkBottom(true);
    };
    const onTouchMove = () => {
      if (!document.body.inert) lastUserScrollIntentAt = performance.now();
    };
    const onPointerDown = () => {
      if (!document.body.inert) {
        pointerDown = true;
        lastUserScrollIntentAt = performance.now();
      }
    };
    const onPointerEnd = () => { pointerDown = false; };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey) return;
      if (event.target instanceof Element && event.target.closest("button, a, input, select, textarea, [contenteditable]")) return;
      if (["PageUp", "PageDown", "Home", "End", "ArrowUp", "ArrowDown", " "].includes(event.key) && !document.body.inert) {
        lastUserScrollIntentAt = performance.now();
      }
      if (event.repeat || event.shiftKey) return;
      if (event.key !== "PageDown" && event.key !== "End") return;
      if (rafId !== undefined) cancelAnimationFrame(rafId);
      rafId = requestAnimationFrame(() => { rafId = undefined; checkBottom(true); });
    };
    // Initialize the revision without arming so initial bottom render never auto-advances.
    lastScrollTop.current = viewport.scrollTop;
    latch.update(revision, isBottom(), false, isAllowed());
    viewport.addEventListener("scroll", onScroll, { passive: true });
    viewport.addEventListener("wheel", onWheel, { passive: true });
    viewport.addEventListener("touchmove", onTouchMove, { passive: true });
    viewport.addEventListener("pointerdown", onPointerDown, { passive: true });
    window.addEventListener("pointerup", onPointerEnd);
    window.addEventListener("pointercancel", onPointerEnd);
    window.addEventListener("keydown", onKeyDown);
    capture();
    return () => {
      if (rafId !== undefined) cancelAnimationFrame(rafId);
      viewport.removeEventListener("scroll", onScroll);
      viewport.removeEventListener("wheel", onWheel);
      viewport.removeEventListener("touchmove", onTouchMove);
      viewport.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("pointerup", onPointerEnd);
      window.removeEventListener("pointercancel", onPointerEnd);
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
      <div className="chapter-text local-text" ref={text} data-font={settings.reading_font} data-indent={settings.reading_indent} style={{ fontSize: settings.font_size, lineHeight: settings.line_height, textAlign: settings.reading_align }}>
        {chapter.chapter_text.split("\n").map((line, number) => (
          <p key={number} style={{ marginTop: number ? settings.paragraph_gap : 0 }}>{line || <br />}</p>
        ))}
      </div>
      <div className="spoken-highlight-layer" aria-hidden="true">{spokenHighlights.map((style, index) => <span key={index} data-spoken-highlight style={style} />)}</div>
      <div className="find-highlight-layer" aria-hidden="true">{highlights.map((style, index) => <span key={index} data-find-highlight style={style} />)}</div>
      <nav className="chapter-controls" aria-label="章节导航">
        <Button variant="ghost" disabled={!previous} onClick={() => previous && onSelect(previous.id)}>上一章</Button>
        <Button variant="ghost" disabled={!next} onClick={() => {
          if (!next) return;
          const viewport = text.current?.closest<HTMLElement>(".workspace");
          const atBottom = Boolean(viewport && viewport.scrollTop + viewport.clientHeight >= viewport.scrollHeight - 8);
          onSelect(next.id, atBottom && chapter.chapter_text.trim().length > 0);
        }}>下一章</Button>
      </nav>
    </article>
  );
}
