import { useEffect, useState } from "react";
import { Dialog } from "radix-ui";
import { Button } from "./components/ui/button";
import { AboutDetails } from "./ReaderAuxDialogs";
import { pickAudioExportFolder, readingStorageUsage, setExportDirectory } from "./local-library";

type Props = {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  directory: string;
  defaultDirectory: string;
  beforeWrite: () => Promise<void>;
  onDirectorySaved: (directory: string) => void;
  onBackup: () => void;
  onClear: () => void;
};

function formatBytes(bytes: number) {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KiB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MiB`;
}

export function ApplicationManagement({ open, onOpenChange, directory, defaultDirectory, beforeWrite, onDirectorySaved, onBackup, onClear }: Props) {
  const [draft, setDraft] = useState(directory);
  const [usage, setUsage] = useState<{ cache_bytes: number; offline_bytes: number }>();
  const [loadingUsage, setLoadingUsage] = useState(false);
  const [error, setError] = useState<string>();
  const [notice, setNotice] = useState<string>();
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!open) return;
    let active = true;
    setDraft(directory);
    setUsage(undefined);
    setLoadingUsage(true);
    setError(undefined);
    setNotice(undefined);
    readingStorageUsage().then((result) => { if (active) setUsage(result); })
      .catch((err) => { if (active) setError(`无法统计存储：${String(err)}`); })
      .finally(() => { if (active) setLoadingUsage(false); });
    return () => { active = false; };
  }, [open]);

  async function save() {
    setBusy(true);
    setError(undefined);
    setNotice(undefined);
    try {
      await beforeWrite();
      const saved = await setExportDirectory(draft.trim());
      onDirectorySaved(saved);
      setNotice("导出目录已保存");
    } catch (err) {
      setError(String(err));
    } finally { setBusy(false); }
  }

  async function browse() {
    setBusy(true);
    setError(undefined);
    try {
      const selected = await pickAudioExportFolder();
      if (selected) setDraft(selected);
    } catch (err) {
      setError(String(err));
    } finally { setBusy(false); }
  }

  return <Dialog.Root open={open} onOpenChange={onOpenChange}>
    <Dialog.Portal>
      <Dialog.Overlay className="catalog-overlay" />
      <Dialog.Content className="modal-panel reader-aux-dialog" aria-describedby={undefined}>
        <header className="reader-aux-heading">
          <Dialog.Title>应用管理</Dialog.Title>
          <Dialog.Close asChild><Button aria-label="关闭应用管理" size="icon" variant="ghost">×</Button></Dialog.Close>
        </header>
        <div className="dialog-stack management-sections">
          <section>
            <h2>存储</h2>
            {usage ? <>
              <p>临时阅读缓存：{formatBytes(usage.cache_bytes)}</p>
              <p>离线正文：{formatBytes(usage.offline_bytes)}</p>
            </> : loadingUsage ? <p>正在读取存储数据…</p> : null}
            <p className="bookmark-hint">统计正文和目录数据的大小，不含数据库额外空间。本地导入的书籍不计入。</p>
            <Button variant="ghost" disabled={busy} onClick={onClear}>清除阅读缓存</Button>
          </section>
          <section>
            <h2>导出目录</h2>
            <label htmlFor="export-directory">默认导出目录</label>
            <input id="export-directory" value={draft} onChange={(event) => setDraft(event.target.value)} placeholder={defaultDirectory || "留空使用默认下载目录"} disabled={busy} />
            <p className="bookmark-hint">留空使用系统默认目录；导出时仍可更改。当前用于 MP3，后续用于 TXT。</p>
            <div className="management-actions">
              <Button variant="ghost" disabled={busy} onClick={() => void browse()}>浏览…</Button>
              <Button disabled={busy} onClick={() => void save()}>保存目录</Button>
            </div>
          </section>
          <section>
            <h2>备份</h2>
            <Button variant="ghost" disabled={busy} onClick={onBackup}>备份与恢复</Button>
          </section>
          <section><h2>关于</h2><AboutDetails /></section>
          {error && <p role="alert">{error}</p>}
          {notice && <p role="status">{notice}</p>}
        </div>
      </Dialog.Content>
    </Dialog.Portal>
  </Dialog.Root>;
}
