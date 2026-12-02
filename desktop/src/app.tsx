import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { BookOpen, List, Maximize2, Minimize2, Moon, Search, Sun, Type, X } from "lucide-react";
import { Dialog, Popover } from "radix-ui";
import { Button } from "./components/ui/button";
import { LocalReader, type ReaderHandle } from "./LocalReader";
import { ReaderFind } from "./ReaderFind";
import { matchStillValid, type TextMatch } from "./text-find";
import { HongguoDiscover } from "./HongguoDiscover";
import { Bookmarks } from "./Bookmarks";
import { BookCover } from "./BookCover";
import { defaultReadingSettings, readChapter, readShelf, savePosition, saveSettings, type BookSource, type LocalChapter, type Position, type ReadingSettings, type ShelfBook } from "./local-library";
import { checkOnlineUpdates, clearOnlineCache, readOnlineChapter, saveOnlinePosition } from "./online-library";
import { SaveQueue, type SaveState } from "./persistence";

const scenes = [
  ["discover", "发现"],
  ["collection", "收藏"],
  ["reader", "沉浸阅读"],
] as const;
type Scene = (typeof scenes)[number][0];

export function App() {
  const [scene, setScene] = useState<Scene>("collection");
  const [night, setNight] = useState(false);
  const [writable, setWritable] = useState(false);
  const [saveState, setSaveState] = useState<SaveState>({ pending: false });
  const [settings, setSettings] = useState(defaultReadingSettings);
  const [books, setBooks] = useState<ShelfBook[]>([]);
  const [updates, setUpdates] = useState<{ bookId?: string; loading?: boolean; message?: string; error?: string }>({});
  const checkingUpdates = useRef(false);
  const [cacheState, setCacheState] = useState<{ loading?: boolean; message?: string; error?: string }>({});
  const clearingCache = useRef(false);
  const [shelfState, setShelfState] = useState<{ loading: boolean; error?: string }>({ loading: true });
  const [filter, setFilter] = useState("");
  const [collection, setCollection] = useState<"pinned" | "history">("pinned");
  const [request, setRequest] = useState<{ bookId: string; origin?: BookSource; chapterId?: string; position?: Position; find?: TextMatch & { query: string } }>();
  const [result, setResult] = useState<{ request: typeof request; chapter?: LocalChapter; error?: string; findError?: string }>();
  const [catalogOpen, setCatalogOpen] = useState(false);
  const [layoutOpen, setLayoutOpen] = useState(false);
  const [bookmarksOpen, setBookmarksOpen] = useState(false);
  const [focusMode, setFocusMode] = useState(false);
  const [findOpen, setFindOpen] = useState(false);
  const [findFocus, setFindFocus] = useState(0);
  const [findTarget, setFindTarget] = useState<{ bookId: string; chapterId: string; match: TextMatch }>();
  const findButton = useRef<HTMLButtonElement>(null);
  const shelfRequest = useRef(0);
  const settingsInitialized = useRef(false);
  const workspaceRef = useRef<HTMLElement>(null);
  const [saves] = useState(() => new SaveQueue(setSaveState));
  const reader = useRef<ReaderHandle>(null);
  const pendingSettings = useRef<ReadingSettings | undefined>(undefined);
  const settingsTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);

  const flushSettings = useCallback(() => {
    clearTimeout(settingsTimer.current);
    const snapshot = pendingSettings.current;
    pendingSettings.current = undefined;
    if (snapshot) saves.enqueue("settings", () => saveSettings(snapshot));
  }, [saves]);

  function changeSettings(next: ReadingSettings) {
    setSettings(next);
    setNight(next.night);
    if (!writable) return;
    pendingSettings.current = next;
    setSaveState((previous) => ({ ...previous, pending: true }));
    clearTimeout(settingsTimer.current);
    settingsTimer.current = setTimeout(flushSettings, 350);
  }

  const onPosition = useCallback((bookId: string, position: Position, origin: BookSource = "local") => {
    if (!writable) return;
    const online = origin === "hongguo";
    saves.enqueue(`position:${bookId}`, () => online ? saveOnlinePosition(bookId, position) : savePosition(bookId, position));
    setBooks((books) => {
      const current = books.find((book) => book.id === bookId);
      return current ? [{ ...current, position, unread_updates: current.unread_updates?.filter((id) => id !== position.item_id) }, ...books.filter((book) => book.id !== bookId)] : books;
    });
  }, [writable, saves]);

  async function checkUpdates(bookId: string, retrySaves = false) {
    if (checkingUpdates.current || clearingCache.current || !writable) return;
    checkingUpdates.current = true;
    setCacheState({});
    setUpdates({ bookId, loading: true });
    try {
      flushSettings();
      await (retrySaves ? saves.retry() : saves.flush());
      const report = await checkOnlineUpdates(bookId);
      setBooks((current) => current.map((book) => book.id === report.book_id ? { ...book, unread_updates: report.unread_ids } : book));
      setUpdates({ bookId, message: report.baseline ? "首次检查已建立目录基线。" : "目录检查完成。" });
    } catch (error) { setUpdates({ bookId, error: String(error) }); }
    finally { checkingUpdates.current = false; }
  }

  async function clearCache(retrySaves = false) {
    if (clearingCache.current || checkingUpdates.current || !writable) return;
    clearingCache.current = true;
    setUpdates({});
    setCacheState({ loading: true });
    try {
      flushSettings();
      await (retrySaves ? saves.retry() : saves.flush());
      await clearOnlineCache();
      setCacheState({ message: "在线阅读缓存已清除。" });
    } catch (error) { setCacheState({ error: String(error) }); }
    finally { clearingCache.current = false; }
  }

  useEffect(() => {
    const capture = () => { reader.current?.capture(); flushSettings(); };
    window.addEventListener("pagehide", capture);
    const onVisibility = () => { if (document.visibilityState === "hidden") capture(); };
    document.addEventListener("visibilitychange", onVisibility);
    return () => { capture(); window.removeEventListener("pagehide", capture); document.removeEventListener("visibilitychange", onVisibility); };
  }, [flushSettings]);

  useEffect(() => {
    if (!isTauri()) return;
    let active = true;
    let closing = false;
    let removeListener: (() => void) | undefined;
    const window = getCurrentWindow();
    const listener = window.onCloseRequested(async (event) => {
      event.preventDefault();
      if (closing) return;
      closing = true;
      // Snapshot only after freezing input: a slow write must not leave a window
      // for scrolling or editing settings that would escape the final flush.
      const wasInert = document.body.inert;
      const viewport = document.querySelector<HTMLElement>(".workspace");
      const overflow = viewport?.style.overflow ?? "";
      document.body.inert = true;
      if (viewport) viewport.style.overflow = "hidden";
      try {
        reader.current?.capture();
        flushSettings();
        await saves.flush();
        await window.destroy();
      } catch (error) {
        setSaveState({ pending: true, error: String(error) });
        closing = false;
      } finally {
        document.body.inert = wasInert;
        if (viewport) viewport.style.overflow = overflow;
      }
    });
    void listener.then((unlisten) => { if (active) removeListener = unlisten; else unlisten(); }).catch((error: unknown) => {
      if (active) setSaveState({ pending: false, error: `无法保护关闭时的进度：${String(error)}` });
    });
    return () => { active = false; removeListener?.(); };
  }, [saves, flushSettings]);

  async function loadShelf(applySettings = false) {
    const requestId = ++shelfRequest.current;
    if (applySettings) setShelfState({ loading: true });
    try {
      const { books, settings, writable } = await readShelf();
      if (shelfRequest.current !== requestId) return;
      setBooks(books);
      if ((applySettings || !settingsInitialized.current) && !pendingSettings.current) {
        settingsInitialized.current = true;
        setSettings({ ...defaultReadingSettings, ...settings });
        setNight(settings.night);
      }
      setWritable(writable);
      setShelfState({ loading: false });
    } catch (error) {
      if (shelfRequest.current === requestId) setShelfState({ loading: false, error: String(error) });
    }
  }

  useEffect(() => {
    void loadShelf(true);
    return () => { shelfRequest.current += 1; };
  }, []);

  useEffect(() => {
    if (!request) return;
    let current = true;
    const load = request.origin === "hongguo" ? readOnlineChapter : readChapter;
    flushSettings();
    saves.flush().then(() => load(request.bookId, request.chapterId)).then(
      (chapter) => {
        if (!current) return;
        const invalid = request.find && !matchStillValid(chapter.chapter_text, request.find, request.find.query);
        setResult({ request, chapter: request.position && !invalid ? { ...chapter, position: request.position } : chapter, findError: invalid ? "章节正文已变化，请重新查找。" : undefined });
      },
      (error: unknown) => { if (current) setResult({ request, error: String(error) }); },
    );
    return () => { current = false; };
  }, [request, saves, flushSettings]);

  const chapter = result?.request === request ? result?.chapter : undefined;
  const chapterError = result?.request === request ? result?.error : undefined;
  const reading = scene === "reader" && chapter;
  const focusedReader = scene === "reader" && focusMode;

  function closeFind() { setFindOpen(false); setFindTarget(undefined); reader.current?.locate(undefined); findButton.current?.focus(); }

  useEffect(() => {
    if (scene !== "reader") {
      setFocusMode(false);
      setCatalogOpen(false);
      setBookmarksOpen(false);
      setLayoutOpen(false);
      return;
    }
    const onF11 = (event: KeyboardEvent) => {
      if (event.repeat || document.body.inert || event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
      if (event.key === "F11") {
        event.preventDefault();
        setCatalogOpen(false);
        setBookmarksOpen(false);
        setLayoutOpen(false);
        setFocusMode((value) => !value);
      }
    };
    window.addEventListener("keydown", onF11);
    return () => window.removeEventListener("keydown", onF11);
  }, [scene]);

  useEffect(() => {
    if (!focusedReader || findOpen || catalogOpen || layoutOpen || bookmarksOpen) return;
    const onEscape = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !event.defaultPrevented && !document.body.inert) {
        event.preventDefault();
        setFocusMode(false);
      }
    };
    window.addEventListener("keydown", onEscape);
    return () => window.removeEventListener("keydown", onEscape);
  }, [focusedReader, findOpen, catalogOpen, layoutOpen, bookmarksOpen]);

  useEffect(() => {
    if (!findOpen || scene !== "reader" || catalogOpen || layoutOpen || bookmarksOpen) return;
    const escape = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !event.defaultPrevented && !document.body.inert) {
        event.preventDefault(); closeFind();
      }
    };
    window.addEventListener("keydown", escape);
    return () => window.removeEventListener("keydown", escape);
  }, [findOpen, scene, catalogOpen, layoutOpen, bookmarksOpen]);

  useEffect(() => {
    if (!reading || catalogOpen || layoutOpen || bookmarksOpen) return;
    const find = (event: KeyboardEvent) => {
      if (!document.body.inert && !event.defaultPrevented && !event.altKey && (event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "f") {
        event.preventDefault(); setFindOpen(true); setFindFocus((value) => value + 1);
      }
    };
    window.addEventListener("keydown", find);
    return () => window.removeEventListener("keydown", find);
  }, [reading, catalogOpen, layoutOpen, bookmarksOpen]);

  function selectChapter(chapterId: string) {
    setFindTarget(undefined);
    if (chapter && chapter.chapter_id !== chapterId) setRequest({ bookId: chapter.book_id, origin: chapter.origin ?? request?.origin, chapterId });
    setCatalogOpen(false);
  }

  useEffect(() => {
    if (!reading || catalogOpen || layoutOpen || bookmarksOpen) return;
    function onKey(event: KeyboardEvent) {
      if (document.body.inert) return;
      if (!chapter || event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
      if (event.target instanceof Element && event.target.closest("button, a, input, select, textarea, [contenteditable]")) return;
      if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
      const index = chapter.catalog.findIndex(({ id }) => id === chapter.chapter_id);
      const entry = chapter.catalog[index + (event.key === "ArrowLeft" ? -1 : 1)];
      if (entry) {
        event.preventDefault();
        setFindTarget(undefined);
        setRequest({ bookId: chapter.book_id, origin: chapter.origin ?? request?.origin, chapterId: entry.id });
      }
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [reading, chapter, request, catalogOpen, layoutOpen, bookmarksOpen]);

  useLayoutEffect(() => {
    document.documentElement.dataset.theme = night ? "night" : "paper";
  }, [night]);

  useLayoutEffect(() => {
    if (scene === "collection" && workspaceRef.current) workspaceRef.current.scrollTop = 0;
  }, [scene]);

  const layoutControl = (
    <Popover.Root open={layoutOpen} onOpenChange={setLayoutOpen}>
      <Popover.Trigger asChild><Button aria-label="排版" title="排版" size="icon" variant="ghost"><Type /></Button></Popover.Trigger>
      <Popover.Portal><Popover.Content className="layout-panel" align="end" sideOffset={10}>
        <label>字号 <output>{settings.font_size}px</output>
          <input aria-label="字号" type="range" min="16" max="28" value={settings.font_size} onChange={(event) => changeSettings({ ...settings, font_size: event.target.valueAsNumber })} />
        </label>
        {([
          ["line_height", "行距", 1.3, 2.4, 0.1],
          ["text_width", "正文宽度", 400, 1000, 20],
          ["paragraph_gap", "段落间距", 0, 32, 1],
        ] as const).map(([field, label, min, max, step]) => <label key={field}>{label} <output>{settings[field]}</output>
          <input aria-label={label} type="range" min={min} max={max} step={step} value={settings[field]} onChange={(event) => changeSettings({ ...settings, [field]: event.target.valueAsNumber })} />
        </label>)}
        <label className="layout-checkbox">
          <input aria-label="触底自动下一章" type="checkbox" checked={settings.auto_next_chapter} onChange={(event) => changeSettings({ ...settings, auto_next_chapter: event.target.checked })} />
          触底自动下一章
        </label>
        <label className="layout-checkbox">
          <input aria-label="预载下一章" type="checkbox" checked={settings.preload} onChange={(event) => changeSettings({ ...settings, preload: event.target.checked })} />
          预载下一章
        </label>
        <label className="layout-checkbox">
          <input aria-label="夜间模式" type="checkbox" checked={night} onChange={(event) => changeSettings({ ...settings, night: event.target.checked })} />
          夜间模式
        </label>
      </Popover.Content></Popover.Portal>
    </Popover.Root>
  );

  return (
    <div className={focusedReader ? "desktop desktop-focused" : "desktop"}>
      <header>
      {!focusedReader ? <div className="toolbar">
        <div className="brand"><BookOpen aria-hidden="true" />栖读</div>
        <nav className="scene-navigation" aria-label="主导航">
          {scenes.map(([id, label]) => (
            <Button key={id} variant="ghost" aria-pressed={scene === id} onClick={() => {
              if (id === "reader" && scene !== "reader" && request) setRequest({ bookId: request.bookId, origin: request.origin, chapterId: request.chapterId });
              setScene(id);
              if (id !== "reader") { setFindOpen(false); setFindTarget(undefined); }
            }}>
              {label}
            </Button>
          ))}
        </nav>
        <div className="actions">
          {reading && <>
            <Button ref={findButton} aria-label="查找" title="查找 (⌘/Ctrl+F)" size="icon" variant="ghost" aria-pressed={findOpen} onClick={() => {
              if (findOpen) closeFind(); else { setFindOpen(true); setFindFocus((value) => value + 1); }
            }}><Search /></Button>
            <Bookmarks key={chapter.book_id} chapter={chapter} open={bookmarksOpen} onOpenChange={setBookmarksOpen} writable={writable} saves={saves}
              snapshot={() => reader.current?.capture()} onJump={(position) => { setFindTarget(undefined); setRequest({ bookId: chapter.book_id, origin: chapter.origin ?? request?.origin, chapterId: position.item_id, position }); }} />
            <Dialog.Root open={catalogOpen} onOpenChange={setCatalogOpen}>
              <Dialog.Trigger asChild><Button aria-label="目录" title="目录" size="icon" variant="ghost"><List /></Button></Dialog.Trigger>
              <Dialog.Portal>
                <Dialog.Overlay className="catalog-overlay" />
                <Dialog.Content className="catalog-panel" aria-describedby={undefined}>
                  <header><Dialog.Title>目录</Dialog.Title><Dialog.Close asChild><Button aria-label="关闭目录" size="icon" variant="ghost"><X /></Button></Dialog.Close></header>
                  <ol>{chapter.catalog.map(({ id, title }) => (
                    <li key={id}><Button variant="ghost" aria-current={id === chapter.chapter_id ? "true" : undefined} onClick={() => selectChapter(id)}>{title}</Button></li>
                  ))}</ol>
                </Dialog.Content>
              </Dialog.Portal>
            </Dialog.Root>
            {layoutControl}
            <Button aria-label="专注阅读" title="专注阅读 (F11)" size="icon" variant="ghost" onClick={() => { setCatalogOpen(false); setBookmarksOpen(false); setLayoutOpen(false); setFocusMode(true); }}><Maximize2 /></Button>
          </>}
          <Button aria-label="夜间模式" aria-pressed={night} size="icon" variant="ghost" onClick={() => changeSettings({ ...settings, night: !night })}>
            {night ? <Sun aria-hidden="true" /> : <Moon aria-hidden="true" />}
          </Button>
        </div>
      </div> : (
        <div className="focus-controls">
          {reading && layoutControl}
          <Button aria-label="退出专注" title="退出专注 (F11 / Esc)" size="icon" variant="ghost" onClick={() => { setLayoutOpen(false); setFocusMode(false); }}><Minimize2 /></Button>
        </div>
      )}
      {scene === "reader" && request && <ReaderFind key={request.bookId} bookId={request.bookId} chapter={chapter} cachedOnly={request.origin === "hongguo"} open={findOpen} focusKey={findFocus} onClose={closeFind}
        jumpError={result?.request === request ? result.findError : undefined}
        onLocate={(match) => { if (!match) setFindTarget(undefined); reader.current?.locate(match); }} onJump={(hit, query) => {
          reader.current?.capture();
          setFindTarget({ bookId: request.bookId, chapterId: hit.chapter_id, match: { start: hit.start, end: hit.end } });
          setRequest({ bookId: request.bookId, origin: request.origin, chapterId: hit.chapter_id, find: { start: hit.start, end: hit.end, query }, position: { item_id: hit.chapter_id, chapter_title: hit.chapter_title, text_anchor: [hit.start, 0], scroll: 0 } });
        }} />}
      </header>

      <main className="workspace" ref={workspaceRef}>
        {reading ? <LocalReader key={`${chapter.book_id}/${chapter.chapter_id}`} ref={reader} chapter={chapter} settings={settings} overlayOpen={catalogOpen || layoutOpen || bookmarksOpen || findOpen} initialMatch={findOpen && !result?.findError && findTarget?.bookId === chapter.book_id && findTarget.chapterId === chapter.chapter_id ? findTarget.match : undefined} onSelect={selectChapter} onPosition={onPosition} /> : scene === "reader" && request ? (
          <section className="empty-scene" aria-busy={!chapterError}>
            <h1>{chapterError ? "章节加载失败" : "正在读取章节"}</h1>
            {chapterError && <><p role="alert">{chapterError}</p><Button onClick={() => setRequest({ ...request })}>重试</Button></>}
            <Button variant="ghost" onClick={() => setScene("collection")}>返回收藏</Button>
          </section>
        ) : scene === "reader" ? (
          <article className="chapter">
            <header className="chapter-heading">
              <p className="eyebrow">雾渡手记 / 第 01 章</p>
              <h1>江南来的雨</h1>
              <p className="chapter-meta">卷一 · 南岸</p>
            </header>
            <div className="chapter-text">
              <p>入夜以后，江面上的雨细得像雾。渡口已经收了最后一班船，唯独靠岸的木桩上，还挂着一盏颜色很旧的灯。</p>
              <p>沈砚提着一只空书箱走下石阶。雨水沿着箱角滴进江里，他停了一会儿，听对岸有人敲了三下梆子。</p>
              <p>「要过江吗？」身后有人问。那人撑着一把青竹伞，伞面被水汽润得极深，像从山里裁下来的一小片夜色。</p>
              <p>他回身看去，渡口的灯在水里轻轻摇晃。那人什么也没再说，只把伞往他这边偏了一点。</p>
            </div>
          </article>
        ) : scene === "collection" ? (
          <section className="empty-scene shelf">
            <p className="eyebrow">我的书架</p>
            <h1>我的收藏</h1>
            {updates.loading && <p role="status">正在检查目录更新…</p>}
            {updates.message && <p role="status">{updates.message}</p>}
            {updates.error && <div><p role="alert">{updates.error}</p><Button onClick={() => void checkUpdates(updates.bookId!, true)}>重试检查更新</Button></div>}
            {cacheState.loading && <p role="status">正在清理阅读缓存…</p>}
            {cacheState.message && <p role="status">{cacheState.message}</p>}
            {cacheState.error && <div><p role="alert">{cacheState.error}</p><Button onClick={() => void clearCache(true)}>重试清除缓存</Button></div>}
            <div className="shelf-filters">
              <Button variant="ghost" aria-pressed={collection === "pinned"} onClick={() => setCollection("pinned")}>收藏</Button>
              <Button variant="ghost" aria-pressed={collection === "history"} onClick={() => setCollection("history")}>阅读历史</Button>
              <input aria-label="查找书架书籍" placeholder="查找书名或作者" value={filter} onChange={(event) => setFilter(event.target.value)} />
              {writable && <Button variant="ghost" disabled={!!updates.loading || !!cacheState.loading} title="清除已缓存的在线目录和正文；书架与阅读进度会保留。" onClick={() => void clearCache()}>清除阅读缓存</Button>}
            </div>
            {shelfState.loading ? <p role="status">正在读取书库…</p> : shelfState.error ? (
              <><p role="alert">{shelfState.error}</p><Button onClick={() => void loadShelf(!settingsInitialized.current)}>重试</Button></>
            ) : <Shelf books={books.filter((book) => (collection === "pinned" ? book.pinned : book.position) && `${book.title} ${book.author}`.toLowerCase().includes(filter.trim().toLowerCase()))}
              checking={!!updates.loading || !!cacheState.loading} onCheck={(book) => void checkUpdates(book.id)} onOpen={(book) => { setFindTarget(undefined); setRequest({ bookId: book.id, origin: book.origin ?? "local" }); setScene("reader"); }} />}
          </section>
        ) : null}
        <HongguoDiscover active={scene === "discover"} writable={writable} libraryError={shelfState.error} shelfBooks={books} onOpenCollection={() => setScene("collection")} onShelfChanged={() => void loadShelf(false)}
          onRead={(bookId, chapterId) => { setFindTarget(undefined); setRequest({ bookId, origin: "hongguo", chapterId }); setScene("reader"); }} />
      </main>
      {(!focusedReader || saveState.error) && <footer className="status"><span>栖读 · 桌面开发预览</span>
        {saveState.error ? <span role="alert" className="save-error" title={saveState.error}>保存失败，更改尚未落盘 <button onClick={() => { flushSettings(); void saves.retry().catch(() => {}); }}>重试</button></span>
          : <span role="status">{writable ? saveState.pending ? "正在保存…" : "已连接书库 · 更改自动保存" : "未连接书库 · 设置仅当前会话"}</span>}
      </footer>}
    </div>
  );
}

function Shelf({ books, onOpen, onCheck, checking }: { books: ShelfBook[]; onOpen: (book: ShelfBook) => void; onCheck: (book: ShelfBook) => void; checking: boolean }) {
  if (!books.length) return <p>没有符合条件的书籍。</p>;
  return <ul className="shelf-books">{books.map((book) => (
    <li key={book.id}>
      <BookCover bookId={book.id} title={book.title} coverUrl={book.cover_url} />
      <div><h2>{book.title}</h2><p>{[book.origin === "hongguo" ? "红果" : "本地", book.author, book.position?.chapter_title].filter(Boolean).join(" · ")}</p>{!!book.unread_updates?.length && <strong>新增 {book.unread_updates.length} 章未读</strong>}</div>
      {book.origin === "hongguo" && <Button variant="ghost" disabled={checking} aria-label={`检查《${book.title}》更新`} onClick={() => onCheck(book)}>检查更新</Button>}
      <Button aria-label={`${book.position ? "继续阅读" : "开始阅读"}《${book.title}》`} onClick={() => onOpen(book)}>{book.position ? "继续阅读" : "开始阅读"}</Button>
    </li>
  ))}</ul>;
}
