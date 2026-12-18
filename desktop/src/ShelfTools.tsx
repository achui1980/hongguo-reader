import { useEffect, useRef, useState } from "react";
import { Dialog, Popover } from "radix-ui";
import { Button } from "./components/ui/button";
import {
  cancelLocalImport,
  clearUnpinnedShelfBooks,
  commitLocalImport,
  createShelfGroup,
  deleteShelfGroup,
  exportLibraryBackup,
  prepareLocalImport,
  prepareSourceConfig,
  removeShelfBook,
  renameShelfGroup,
  restoreLibraryBackup,
  saveSourceName,
  type ShelfBook,
} from "./local-library";

export type GroupFilter = "all" | "ungrouped" | `group:${string}`;

export function GroupManager({
  groups,
  selected,
  writable,
  beforeWrite,
  onGroupsChanged,
  onSelect,
}: {
  groups: string[];
  selected: GroupFilter;
  writable: boolean;
  beforeWrite: () => Promise<void>;
  onGroupsChanged: () => Promise<void>;
  onSelect: (next: GroupFilter) => void;
}) {
  const [open, setOpen] = useState(false);
  const [name, setName] = useState("");
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const activeGroup = selected.startsWith("group:") ? selected.slice(6) : undefined;

  async function runCreate() {
    if (busy || !writable) return;
    const trimmed = name.trim();
    setBusy(true);
    setError(undefined);
    try {
      await beforeWrite();
      await createShelfGroup(trimmed);
      await onGroupsChanged();
      onSelect(`group:${trimmed}`);
      setName("");
      setOpen(false);
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  }

  async function runRename() {
    if (busy || !writable || !activeGroup) return;
    const trimmed = name.trim();
    setBusy(true);
    setError(undefined);
    try {
      await beforeWrite();
      await renameShelfGroup(activeGroup, trimmed);
      await onGroupsChanged();
      onSelect(`group:${trimmed}`);
      setName("");
      setOpen(false);
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  }

  async function runDelete() {
    if (busy || !writable || !activeGroup) return;
    setBusy(true);
    setError(undefined);
    try {
      await beforeWrite();
      await deleteShelfGroup(activeGroup);
      await onGroupsChanged();
      onSelect("all");
      setConfirmDelete(false);
      setOpen(false);
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Popover.Root open={open} onOpenChange={(next) => { if (!next && busy) return; setOpen(next); if (!next) { setConfirmDelete(false); setError(undefined); } }}>
      <Popover.Trigger asChild>
        <Button variant="ghost" disabled={!writable}>管理分组</Button>
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Content className="layout-panel shelf-popover" align="start" sideOffset={8}>
          {confirmDelete && activeGroup ? (
            <div className="dialog-stack">
              <p>删除「{activeGroup}」？书籍将移至未分组。</p>
              {error && <p role="alert" className="save-error">{error}</p>}
              <div className="dialog-actions">
                <Button variant="ghost" disabled={busy} onClick={() => setConfirmDelete(false)}>取消</Button>
                <Button disabled={busy} onClick={() => void runDelete()}>确认删除分组</Button>
              </div>
            </div>
          ) : (
            <div className="dialog-stack">
              <input
                aria-label="分组名称"
                placeholder="输入分组名称"
                value={name}
                disabled={busy}
                onChange={(event) => { setName(event.target.value); setError(undefined); }}
              />
              {error && <p role="alert" className="save-error">{error}</p>}
              <div className="dialog-actions">
                <Button disabled={busy || !name.trim()} onClick={() => void runCreate()}>新建分组</Button>
                {activeGroup && groups.includes(activeGroup) && (
                  <>
                    <Button variant="ghost" disabled={busy || !name.trim()} onClick={() => void runRename()}>重命名当前分组</Button>
                    <Button variant="ghost" disabled={busy} onClick={() => setConfirmDelete(true)}>删除当前分组…</Button>
                  </>
                )}
              </div>
            </div>
          )}
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}

export function BookImportDialog({
  open,
  onOpenChange,
  beforeWrite,
  onImported,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  beforeWrite: () => Promise<void>;
  onImported: (bookId: string, title: string) => void;
}) {
  const [url, setUrl] = useState("");
  const [filePath, setFilePath] = useState("");
  const [title, setTitle] = useState("");
  const [draft, setDraft] = useState<{ ticket: number; author: string; chapters: number; format: string }>();
  const [busy, setBusy] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string>();
  const generation = useRef(0);

  function close() {
    if (saving) return;
    generation.current += 1;
    void cancelLocalImport().catch(() => {});
    setBusy(false);
    setDraft(undefined);
    setUrl("");
    setFilePath("");
    setTitle("");
    setError(undefined);
    onOpenChange(false);
  }

  async function runPrepare(request: { pick_file?: boolean; path?: string; url?: string }) {
    if (busy) return;
    const version = ++generation.current;
    setBusy(true);
    setError(undefined);
    try {
      const reply = await prepareLocalImport(request);
      if (version !== generation.current) return;
      if (reply.state === "ready") {
        setTitle(reply.title);
        setDraft({ ticket: reply.ticket, author: reply.author, chapters: reply.chapters, format: reply.format });
      }
    } catch (err) {
      if (version !== generation.current) return;
      setDraft(undefined);
      setError(String(err));
    } finally {
      if (version === generation.current) setBusy(false);
    }
  }

  async function runCommit() {
    if (!draft || busy || !title.trim()) return;
    setBusy(true);
    setSaving(true);
    setError(undefined);
    try {
      await beforeWrite();
      const committed = await commitLocalImport(draft.ticket, title);
      setDraft(undefined);
      setUrl("");
      setFilePath("");
      setTitle("");
      onOpenChange(false);
      onImported(committed.book_id, committed.title);
    } catch (err) {
      setError(String(err));
    } finally {
      setSaving(false);
      setBusy(false);
    }
  }

  return (
    <Dialog.Root open={open} onOpenChange={(next) => { if (!next) close(); else onOpenChange(true); }}>
      <Dialog.Portal>
        <Dialog.Overlay className="catalog-overlay" />
        <Dialog.Content className="modal-panel" aria-describedby={undefined}>
          <Dialog.Title>导入书籍</Dialog.Title>
          <p className="bookmark-hint">选择 TXT、EPUB 或 MOBI 文件，或粘贴单本书的下载链接。</p>
          <div className="dialog-stack">
            <div className="dialog-row">
              <Button variant="ghost" disabled={busy} onClick={() => void runPrepare({ pick_file: true })}>选择文件…</Button>
              <input aria-label="本地文件路径" placeholder="或粘贴本地文件路径" value={filePath} disabled={busy} onChange={(e) => setFilePath(e.target.value)} />
              {filePath.trim() && <Button variant="ghost" disabled={busy} onClick={() => void runPrepare({ path: filePath.trim() })}>读取路径</Button>}
            </div>
            <div className="dialog-row">
              <input aria-label="HTTP(S) 下载链接" placeholder="HTTP(S) 下载链接" value={url} disabled={busy} onChange={(e) => setUrl(e.target.value)} />
              <Button variant="ghost" disabled={busy || !url.trim()} onClick={() => void runPrepare({ url: url.trim() })}>读取链接</Button>
            </div>
            {draft && (
              <>
                <p role="status">{draft.chapters} 章 · {draft.author} · {draft.format.toUpperCase()}</p>
                <label className="dialog-field">
                  书名
                  <input aria-label="书名" value={title} disabled={busy} onChange={(e) => setTitle(e.target.value)} />
                </label>
                <Button disabled={busy || !title.trim()} onClick={() => void runCommit()}>确认导入</Button>
              </>
            )}
            {busy && <p role="status">{saving ? "正在保存导入书籍…" : "正在读取书籍…"}</p>}
            {error && <p role="alert" className="save-error">{error}</p>}
            <div className="dialog-actions">
              <Button variant="ghost" disabled={saving} onClick={close}>关闭</Button>
            </div>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

export function SourceConfigDialog({
  open,
  currentName,
  onOpenChange,
  beforeWrite,
  onSaved,
}: {
  open: boolean;
  currentName: string;
  onOpenChange: (open: boolean) => void;
  beforeWrite: () => Promise<void>;
  onSaved: () => Promise<void>;
}) {
  const [url, setUrl] = useState("");
  const [name, setName] = useState(currentName);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<string>();
  const [error, setError] = useState<string>();
  const generation = useRef(0);

  useEffect(() => {
    if (open) {
      setName(currentName);
      setUrl("");
      setMessage(undefined);
      setError(undefined);
    }
  }, [open, currentName]);

  async function runLoad() {
    if (busy || !url.trim()) return;
    const version = ++generation.current;
    setBusy(true);
    setError(undefined);
    setMessage(undefined);
    try {
      const prepared = await prepareSourceConfig(url.trim());
      if (version !== generation.current) return;
      setName(prepared);
      setMessage("配置已读取，确认名称后保存。");
    } catch (err) {
      if (version === generation.current) setError(String(err));
    } finally {
      if (version === generation.current) setBusy(false);
    }
  }

  async function runSave() {
    if (busy) return;
    setBusy(true);
    setError(undefined);
    try {
      await beforeWrite();
      await saveSourceName(name);
      await onSaved();
      setUrl("");
      setMessage(undefined);
      onOpenChange(false);
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog.Root open={open} onOpenChange={(next) => {
      if (!next && busy) return;
      generation.current += 1;
      if (next) { setName(currentName); setMessage(undefined); setError(undefined); }
      else { setUrl(""); setMessage(undefined); setError(undefined); }
      onOpenChange(next);
    }}>
      <Dialog.Portal>
        <Dialog.Overlay className="catalog-overlay" />
        <Dialog.Content className="modal-panel" aria-describedby={undefined}>
          <Dialog.Title>书源管理</Dialog.Title>
          <p className="bookmark-hint">内置红果书源 · 可直接改名，或通过配置链接导入显示名称。</p>
          <div className="dialog-stack">
            <div className="dialog-row">
              <input aria-label="书源配置链接" placeholder="书源配置链接" value={url} disabled={busy} onChange={(e) => setUrl(e.target.value)} />
              <Button variant="ghost" disabled={busy || !url.trim()} onClick={() => void runLoad()}>读取配置</Button>
            </div>
            <label className="dialog-field">
              书源显示名
              <input aria-label="书源显示名" value={name} disabled={busy} onChange={(e) => setName(e.target.value)} />
            </label>
            {message && <p role="status">{message}</p>}
            {error && <p role="alert" className="save-error">{error}</p>}
            <div className="dialog-actions">
              <Button disabled={busy} onClick={() => void runSave()}>保存名称</Button>
              <Button variant="ghost" disabled={busy} onClick={() => onOpenChange(false)}>关闭</Button>
            </div>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

export function BackupRestoreDialog({
  open,
  defaultPath,
  onOpenChange,
  beforeWrite,
  onRestored,
}: {
  open: boolean;
  defaultPath: string;
  onOpenChange: (open: boolean) => void;
  beforeWrite: () => Promise<void>;
  onRestored: () => Promise<void>;
}) {
  const [path, setPath] = useState(defaultPath);
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<string>();
  const [error, setError] = useState<string>();

  useEffect(() => {
    if (open) {
      setPath((current) => current || defaultPath);
      setConfirming(false);
      setMessage(undefined);
      setError(undefined);
    }
  }, [open, defaultPath]);

  async function runExport() {
    if (busy) return;
    setBusy(true);
    setMessage(undefined);
    setError(undefined);
    try {
      await beforeWrite();
      await exportLibraryBackup(path);
      setMessage("备份已导出");
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  }

  async function runRestore() {
    if (busy) return;
    setBusy(true);
    setMessage(undefined);
    setError(undefined);
    try {
      await beforeWrite();
      await restoreLibraryBackup(path);
      await onRestored();
      setConfirming(false);
      setMessage("备份已恢复");
    } catch (err) {
      setConfirming(false);
      setError(String(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog.Root open={open} onOpenChange={(next) => {
      if (!next && busy) return;
      if (next && !path) setPath(defaultPath);
      if (!next) { setConfirming(false); setMessage(undefined); setError(undefined); }
      onOpenChange(next);
    }}>
      <Dialog.Portal>
        <Dialog.Overlay className="catalog-overlay" />
        <Dialog.Content className="modal-panel" aria-describedby={undefined}>
          <Dialog.Title>备份与恢复</Dialog.Title>
          <p className="bookmark-hint">导出书架、进度、书签与设置。自动备份保留最近 5 次保存前的记录。</p>
          <div className="dialog-stack">
            <input aria-label="备份文件路径" value={path} disabled={busy} onChange={(e) => setPath(e.target.value)} />
            {!confirming ? (
              <div className="dialog-actions">
                <Button disabled={busy || !path.trim()} onClick={() => void runExport()}>导出备份</Button>
                <Button variant="ghost" disabled={busy || !path.trim()} onClick={() => { setConfirming(true); setMessage(undefined); setError(undefined); }}>从此文件恢复…</Button>
              </div>
            ) : (
              <div className="dialog-stack">
                <p>恢复将替换当前书架、进度、书签、阅读统计和设置，原记录会先自动备份。</p>
                <div className="dialog-actions">
                  <Button variant="ghost" disabled={busy} onClick={() => setConfirming(false)}>取消恢复</Button>
                  <Button disabled={busy} onClick={() => void runRestore()}>确认恢复</Button>
                </div>
              </div>
            )}
            {message && <p role="status">{message}</p>}
            {error && <p role="alert" className="save-error">{error}</p>}
            <div className="dialog-actions">
              <Button variant="ghost" disabled={busy} onClick={() => onOpenChange(false)}>关闭</Button>
            </div>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

export function RemovalConfirmDialog({
  candidate,
  books,
  onCancel,
  beforeWrite,
  onRemoved,
}: {
  candidate: string | undefined;
  books: ShelfBook[];
  onCancel: () => void;
  beforeWrite: () => Promise<void>;
  onRemoved: (removedId: string) => Promise<void>;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const open = candidate !== undefined;
  const clearAll = candidate === "";
  const targetBook = !clearAll && candidate ? books.find((b) => b.id === candidate) : undefined;

  useEffect(() => {
    setError(undefined);
  }, [candidate]);

  async function confirm() {
    if (candidate === undefined || busy) return;
    setBusy(true);
    setError(undefined);
    try {
      await beforeWrite();
      if (clearAll) await clearUnpinnedShelfBooks();
      else await removeShelfBook(candidate);
      await onRemoved(candidate);
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog.Root open={open} onOpenChange={(next) => { if (!next && !busy) { setError(undefined); onCancel(); } }}>
      <Dialog.Portal>
        <Dialog.Overlay className="catalog-overlay" />
        <Dialog.Content className="modal-panel" aria-describedby={undefined}>
          <Dialog.Title>{clearAll ? "清理未收藏记录？" : "从书架移除？"}</Dialog.Title>
          <div className="dialog-stack">
            {targetBook && <p>《{targetBook.title}》</p>}
            <p className="bookmark-hint">
              {clearAll
                ? "将移除全部未收藏书籍的阅读记录和进度，已收藏的书籍会保留。"
                : "将移除此书的收藏、阅读进度和更新记录。以后仍可从书城或搜索重新打开。"}
            </p>
            {error && <p role="alert" className="save-error">{error}</p>}
            <div className="dialog-actions">
              <Button variant="ghost" disabled={busy} onClick={() => { setError(undefined); onCancel(); }}>取消</Button>
              <Button disabled={busy} onClick={() => void confirm()}>确认移除</Button>
            </div>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
