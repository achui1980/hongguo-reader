import { useEffect, useRef, useState } from "react";
import { Bookmark, Trash2, X } from "lucide-react";
import { Dialog } from "radix-ui";
import { Button } from "./components/ui/button";
import { editBookmark, readBookmarks, type LocalChapter, type Position } from "./local-library";
import type { SaveQueue } from "./persistence";

let mutationId = 0;
type Props = {
  chapter: LocalChapter;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  writable: boolean;
  saves: SaveQueue;
  snapshot: () => Position | undefined;
  onJump: (position: Position) => void;
};

export function Bookmarks({ chapter, open, onOpenChange, writable, saves, snapshot, onJump }: Props) {
  const [marks, setMarks] = useState<Position[]>([]);
  const [loading, setLoading] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string>();
  const [reload, setReload] = useState(0);
  const jumping = useRef(false);

  useEffect(() => {
    if (!open) return;
    let active = true;
    jumping.current = false;
    setLoading(true);
    setError(undefined);
    saves.flush().then(() => readBookmarks(chapter.book_id)).then(
      (marks) => { if (active) { setMarks(marks); setLoading(false); } },
      (error: unknown) => { if (active) { setError(String(error)); setLoading(false); } },
    );
    return () => { active = false; };
  }, [open, chapter.book_id, saves, reload]);

  function edit(position: Position | undefined, remove: boolean) {
    if (!position || saving) return;
    setSaving(true);
    setError(undefined);
    // Commands are operations, not snapshots: never coalesce different edits.
    saves.enqueue(`bookmark:${++mutationId}`, async () => {
      try {
        const next = await editBookmark(chapter.book_id, position, remove);
        setMarks(next);
        setSaving(false);
        setError(undefined);
      } catch (error) {
        setError(`书签保存失败，可关闭面板后在底部重试：${String(error)}`);
        throw error;
      }
    });
  }

  return <Dialog.Root open={open} onOpenChange={onOpenChange}>
    <Dialog.Trigger asChild><Button aria-label="书签" title="书签" size="icon" variant="ghost"><Bookmark /></Button></Dialog.Trigger>
    <Dialog.Portal>
      <Dialog.Overlay className="catalog-overlay" />
      <Dialog.Content className="catalog-panel bookmarks-panel" aria-describedby={undefined} onCloseAutoFocus={(event) => { if (jumping.current) event.preventDefault(); }}>
        <header><Dialog.Title>书签</Dialog.Title><Dialog.Close asChild><Button aria-label="关闭书签" size="icon" variant="ghost"><X /></Button></Dialog.Close></header>
        <Button disabled={!writable || loading || saving || !chapter.chapter_text} onClick={() => edit(snapshot(), false)}>添加当前位置书签</Button>
        <p className="bookmark-hint">{saving ? "正在保存；失败时可在底部重试" : "保存到当前书库 · 最多 200 条"}</p>
        {error && <p role="alert" className="save-error">{error}</p>}
        {loading ? <p role="status">正在读取书签…</p> : error && !saving ? <Button variant="ghost" onClick={() => setReload((n) => n + 1)}>重新读取书签</Button> : !marks.length ? <p>暂无书签</p> : null}
        <ol>{marks.map((mark, index) => <li key={`${mark.item_id}/${JSON.stringify(mark.text_anchor)}/${index}`}>
          <Button variant="ghost" aria-label={`跳转书签 ${index + 1}：${mark.chapter_title} · 位置 ${mark.text_anchor?.[0] ?? 0}`} onClick={() => {
            if (!chapter.catalog.some(({ id }) => id === mark.item_id)) { setError("书签章节已不在目录中"); return; }
            jumping.current = true;
            onOpenChange(false);
            onJump(mark);
          }}>{mark.chapter_title}<span>位置 {mark.text_anchor?.[0] ?? 0}</span></Button>
          <Button aria-label={`删除书签 ${index + 1}`} title={`删除书签 ${index + 1}`} size="icon" variant="ghost" disabled={!writable || saving || loading} onClick={() => edit(mark, true)}><Trash2 /></Button>
        </li>)}</ol>
      </Dialog.Content>
    </Dialog.Portal>
  </Dialog.Root>;
}
