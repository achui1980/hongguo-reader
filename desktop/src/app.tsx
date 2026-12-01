import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { BookOpen, List, Moon, Sun, Type, X } from "lucide-react";
import { Dialog, Popover } from "radix-ui";
import { Button } from "./components/ui/button";
import { LocalReader } from "./LocalReader";
import { defaultReadingSettings, readChapter, readShelf, type LocalChapter, type ShelfBook } from "./local-library";

const scenes = [
  ["discover", "发现"],
  ["collection", "收藏"],
  ["reader", "沉浸阅读"],
] as const;
type Scene = (typeof scenes)[number][0];

export function App() {
  const [scene, setScene] = useState<Scene>("reader");
  const [night, setNight] = useState(false);
  const [settings, setSettings] = useState(defaultReadingSettings);
  const [books, setBooks] = useState<ShelfBook[]>([]);
  const [shelfState, setShelfState] = useState<{ loading: boolean; error?: string }>({ loading: true });
  const [filter, setFilter] = useState("");
  const [collection, setCollection] = useState<"pinned" | "history">("pinned");
  const [request, setRequest] = useState<{ bookId: string; chapterId?: string }>();
  const [result, setResult] = useState<{ request: typeof request; chapter?: LocalChapter; error?: string }>();
  const [catalogOpen, setCatalogOpen] = useState(false);
  const [layoutOpen, setLayoutOpen] = useState(false);
  const shelfRequest = useRef(0);

  async function loadShelf() {
    const requestId = ++shelfRequest.current;
    setShelfState({ loading: true });
    try {
      const { books, settings } = await readShelf();
      if (shelfRequest.current !== requestId) return;
      setBooks(books);
      setSettings(settings);
      setNight(settings.night);
      setShelfState({ loading: false });
    } catch (error) {
      if (shelfRequest.current === requestId) setShelfState({ loading: false, error: String(error) });
    }
  }

  useEffect(() => {
    void loadShelf();
    return () => { shelfRequest.current += 1; };
  }, []);

  useEffect(() => {
    if (!request) return;
    let current = true;
    readChapter(request.bookId, request.chapterId).then(
      (chapter) => { if (current) setResult({ request, chapter }); },
      (error: unknown) => { if (current) setResult({ request, error: String(error) }); },
    );
    return () => { current = false; };
  }, [request]);

  const chapter = result?.request === request ? result?.chapter : undefined;
  const chapterError = result?.request === request ? result?.error : undefined;
  const reading = scene === "reader" && chapter;

  function selectChapter(chapterId: string) {
    if (chapter && chapter.chapter_id !== chapterId) setRequest({ bookId: chapter.book_id, chapterId });
    setCatalogOpen(false);
  }

  useEffect(() => {
    if (!reading || catalogOpen || layoutOpen) return;
    function onKey(event: KeyboardEvent) {
      if (!chapter || event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
      if (event.target instanceof Element && event.target.closest("button, a, input, select, textarea, [contenteditable]")) return;
      if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
      const index = chapter.catalog.findIndex(({ id }) => id === chapter.chapter_id);
      const entry = chapter.catalog[index + (event.key === "ArrowLeft" ? -1 : 1)];
      if (entry) {
        event.preventDefault();
        setRequest({ bookId: chapter.book_id, chapterId: entry.id });
      }
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [reading, chapter, catalogOpen, layoutOpen]);

  useLayoutEffect(() => {
    document.documentElement.dataset.theme = night ? "night" : "paper";
  }, [night]);

  return (
    <div className="desktop">
      <header className="toolbar">
        <div className="brand"><BookOpen aria-hidden="true" />栖读</div>
        <nav className="scene-navigation" aria-label="主导航">
          {scenes.map(([id, label]) => (
            <Button key={id} variant="ghost" aria-pressed={scene === id} onClick={() => setScene(id)}>
              {label}
            </Button>
          ))}
        </nav>
        <div className="actions">
          {reading && <>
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
            <Popover.Root open={layoutOpen} onOpenChange={setLayoutOpen}>
              <Popover.Trigger asChild><Button aria-label="排版" title="排版" size="icon" variant="ghost"><Type /></Button></Popover.Trigger>
              <Popover.Portal><Popover.Content className="layout-panel" align="end" sideOffset={10}>
                <label>字号 <output>{settings.font_size}px</output>
                  <input aria-label="字号" type="range" min="16" max="28" value={settings.font_size} onChange={(event) => setSettings({ ...settings, font_size: event.target.valueAsNumber })} />
                </label>
              </Popover.Content></Popover.Portal>
            </Popover.Root>
          </>}
          <Button aria-label="夜间模式" aria-pressed={night} size="icon" variant="ghost" onClick={() => setNight(!night)}>
            {night ? <Sun aria-hidden="true" /> : <Moon aria-hidden="true" />}
          </Button>
        </div>
      </header>

      <main className="workspace" key={scene}>
        {reading ? <LocalReader chapter={chapter} settings={settings} onSelect={selectChapter} /> : scene === "reader" && request ? (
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
            <p className="eyebrow">本地书库 · 只读预览</p>
            <h1>我的收藏</h1>
            <div className="shelf-filters">
              <Button variant="ghost" aria-pressed={collection === "pinned"} onClick={() => setCollection("pinned")}>收藏</Button>
              <Button variant="ghost" aria-pressed={collection === "history"} onClick={() => setCollection("history")}>阅读历史</Button>
              <input aria-label="查找本地书籍" placeholder="查找书名或作者" value={filter} onChange={(event) => setFilter(event.target.value)} />
            </div>
            {shelfState.loading ? <p role="status">正在读取书库…</p> : shelfState.error ? (
              <><p role="alert">{shelfState.error}</p><Button onClick={() => void loadShelf()}>重试</Button></>
            ) : <Shelf books={books.filter((book) => (collection === "pinned" ? book.pinned : book.position) && `${book.title} ${book.author}`.toLowerCase().includes(filter.trim().toLowerCase()))}
              onOpen={(bookId) => { setRequest({ bookId }); setScene("reader"); }} />}
          </section>
        ) : (
          <section className="empty-scene">
            <p className="eyebrow">桌面开发预览</p>
            <h1>发现书城</h1>
            <p>当前预览尚未连接在线书城。</p>
            <Button onClick={() => setScene("collection")}><BookOpen aria-hidden="true" />打开本地书库</Button>
          </section>
        )}
      </main>
      <footer className="status"><span>栖读 · 桌面开发预览</span><span>{reading ? "本地阅读 · 只读" : scene === "reader" && !request ? "示例章节" : "独立预览"}</span></footer>
    </div>
  );
}

function Shelf({ books, onOpen }: { books: ShelfBook[]; onOpen: (id: string) => void }) {
  if (!books.length) return <p>没有符合条件的本地书籍。</p>;
  return <ul className="shelf-books">{books.map((book) => (
    <li key={book.id}>
      <div><h2>{book.title}</h2><p>{[book.author, book.position?.chapter_title].filter(Boolean).join(" · ")}</p></div>
      <Button aria-label={`${book.position ? "继续阅读" : "开始阅读"}《${book.title}》`} onClick={() => onOpen(book.id)}>{book.position ? "继续阅读" : "开始阅读"}</Button>
    </li>
  ))}</ul>;
}
