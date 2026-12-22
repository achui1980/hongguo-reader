import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { BookOpen, Download, History, List, Maximize2, Minimize2, Moon, Search, Sparkles, Sun, Type, Volume2, X } from "lucide-react";
import { Dialog, Popover } from "radix-ui";
import { Button } from "./components/ui/button";
import { LocalReader, type ReaderHandle } from "./LocalReader";
import { ReaderAloud } from "./ReaderAloud";
import { DownloadMenuPopover, DownloadTaskBar, DownloadTaskCenter, Mp3ExportDialog, TxtExportDialog, type Mp3ExportDialogMode } from "./ReaderDownloads";
import { ReaderFind } from "./ReaderFind";
import { ReaderAuxDialogs } from "./ReaderAuxDialogs";
import { ChapterSummaryPanel } from "./ChapterSummaryPanel";
import { ApplicationManagement } from "./ApplicationManagement";
import { matchStillValid, type TextMatch } from "./text-find";
import { HongguoDiscover } from "./HongguoDiscover";
import { Bookmarks } from "./Bookmarks";
import { BookCover } from "./BookCover";
import { BackupRestoreDialog, BookImportDialog, GroupManager, RemovalConfirmDialog, SourceConfigDialog, type GroupFilter } from "./ShelfTools";
import { WeeklyReportDialog } from "./WeeklyReportDialog";
import { cancelDownloadTask, chapterSummaryCancel, defaultReadingSettings, dismissDownloadTask, downloadOfflineChapter, flushReadingStats, moveShelfBookGroup, observeReaderActivity, readAloudOptions, readAloudState, readChapter, readDownloadTaskState, readPowerState, readShelf, savePosition, saveSettings, setChapterRead, setPowerActive, setReadAloudSleepTimer, setReadAloudSpeed, setReadAloudVoice, setShelfPin, shutdownDownloadTask, shutdownHeatmap, startBookAudioExport, startBookTextDownload, startChapterAudioExport, startReadAloud, startTxtExport, stopReadAloud, toggleReadAloudPause, type BookSource, type DownloadRetryRequest, type DownloadSnapshot, type DownloadStatus, type LocalChapter, type Position, type ReadAloudSnapshot, type ReadingSettings, type ShelfBook, type SleepTimerMode, type VoiceOption } from "./local-library";
import { checkOnlineUpdates, clearOnlineCache, readOnlineChapter, saveOnlinePosition } from "./online-library";
import { SaveQueue, type SaveState } from "./persistence";
import { formatWordCount } from "./word-count";

const scenes = [
  ["discover", "发现"],
  ["collection", "收藏"],
  ["reader", "沉浸阅读"],
] as const;
type Scene = (typeof scenes)[number][0];
type AutoScrollTimerMode = "off" | "minutes15" | "minutes30" | "chapter_end";
type ReadingReturn = { bookId: string; bookTitle: string; origin: BookSource; chapterId: string; position: Position };

export function App() {
  const [scene, setScene] = useState<Scene>("collection");
  const [night, setNight] = useState(false);
  const [writable, setWritable] = useState(false);
  const [saveState, setSaveState] = useState<SaveState>({ pending: false });
  const [settings, setSettings] = useState(defaultReadingSettings);
  const [books, setBooks] = useState<ShelfBook[]>([]);
  const [groups, setGroups] = useState<string[]>([]);
  const [hongguoName, setHongguoName] = useState("红果");
  const [defaultBackupPath, setDefaultBackupPath] = useState("");
  const [groupFilter, setGroupFilter] = useState<GroupFilter>("all");
  const [importOpen, setImportOpen] = useState(false);
  const [sourceOpen, setSourceOpen] = useState(false);
  const [backupOpen, setBackupOpen] = useState(false);
  const [managementOpen, setManagementOpen] = useState(false);
  const [weeklyReportOpen, setWeeklyReportOpen] = useState(false);
  const weeklyReportButton = useRef<HTMLButtonElement>(null);
  const [windowFocused, setWindowFocused] = useState(() =>
    typeof document === "undefined"
      ? true
      : document.visibilityState !== "hidden" && (typeof document.hasFocus !== "function" || document.hasFocus())
  );
  const readerWasVisible = useRef(false);
  const [removeCandidate, setRemoveCandidate] = useState<string>();
  const [shelfNotice, setShelfNotice] = useState<string>();
  const [updates, setUpdates] = useState<{ bookId?: string; loading?: boolean; message?: string; error?: string }>({});
  const checkingUpdates = useRef(false);
  const [cacheState, setCacheState] = useState<{ loading?: boolean; message?: string; error?: string }>({});
  const clearingCache = useRef(false);
  const [shelfState, setShelfState] = useState<{ loading: boolean; error?: string }>({ loading: true });
  const [filter, setFilter] = useState("");
  const [collection, setCollection] = useState<"pinned" | "history" | "all">("pinned");
  const [request, setRequest] = useState<{ bookId: string; origin?: BookSource; chapterId?: string; position?: Position; find?: TextMatch & { query: string } }>();
  const [readingHistory, setReadingHistory] = useState<ReadingReturn[]>([]);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [historyError, setHistoryError] = useState<string>();
  const returningHistory = useRef(false);
  const [result, setResult] = useState<{ request: typeof request; chapter?: LocalChapter; error?: string; findError?: string }>();
  const [catalogOpen, setCatalogOpen] = useState(false);
  const activeCatalogChapter = useRef<HTMLButtonElement>(null);
  const [layoutOpen, setLayoutOpen] = useState(false);
  const [bookmarksOpen, setBookmarksOpen] = useState(false);
  const [focusMode, setFocusMode] = useState(false);
  const [autoScroll, setAutoScroll] = useState<"off" | "running" | "paused">("off");
  const [autoScrollTimer, setAutoScrollTimer] = useState<AutoScrollTimerMode>("off");
  const [autoScrollDeadline, setAutoScrollDeadline] = useState<number>();
  const [findOpen, setFindOpen] = useState(false);
  const [auxOverlayOpen, setAuxOverlayOpen] = useState(false);
  const [summaryOpen, setSummaryOpen] = useState(false);
  const [openAiSettingsSignal, setOpenAiSettingsSignal] = useState(0);
  const [summaryRefreshSignal, setSummaryRefreshSignal] = useState(0);
  const summaryButton = useRef<HTMLButtonElement>(null);
  const summaryPrimaryAction = useRef<HTMLButtonElement>(null);
  const wasInReader = useRef(false);
  const prevBookId = useRef<string | undefined>(undefined);
  const prevChapterKey = useRef<string | undefined>(undefined);
  const [readStateError, setReadStateError] = useState<string>();
  const [readStateBusy, setReadStateBusy] = useState(false);
  const [findFocus, setFindFocus] = useState(0);
  const [findTarget, setFindTarget] = useState<{ bookId: string; chapterId: string; match: TextMatch }>();
  const findButton = useRef<HTMLButtonElement>(null);
  const aloudButton = useRef<HTMLButtonElement>(null);
  const [aloudVoices, setAloudVoices] = useState<VoiceOption[]>([]);
  const [aloudOpen, setAloudOpen] = useState(false);
  const [aloudStarting, setAloudStarting] = useState(false);
  const [aloudState, setAloudState] = useState<ReadAloudSnapshot>({ supported: false, status: "idle", sleep_timer: "off" });
  const [powerSupported, setPowerSupported] = useState(false);
  const [powerError, setPowerError] = useState<string>();
  const aloudRevision = useRef(0);
  const aloudTarget = useRef<{ bookId: string; chapterId: string } | undefined>(undefined);
  const [downloadMenuOpen, setDownloadMenuOpen] = useState(false);
  const [downloadCenterOpen, setDownloadCenterOpen] = useState(false);
  const [downloadRetryRequest, setDownloadRetryRequest] = useState<DownloadRetryRequest>();
  const [downloadRetryError, setDownloadRetryError] = useState<string>();
  const [mp3ExportMode, setMp3ExportMode] = useState<Mp3ExportDialogMode>(null);
  const [txtExportMode, setTxtExportMode] = useState<Mp3ExportDialogMode>(null);
  const [savingChapterText, setSavingChapterText] = useState(false);
  const [startingBookText, setStartingBookText] = useState(false);
  const startingBookTextRef = useRef(false);
  const [chapterDownloadNotice, setChapterDownloadNotice] = useState<{ text: string; error?: boolean }>();
  const downloadButton = useRef<HTMLButtonElement>(null);
  const downloadPollRevision = useRef(0);
  const [downloadEpoch, setDownloadEpoch] = useState(0);
  const prevDownloadStatus = useRef<DownloadStatus>("idle");
  const chapterNoticeRevision = useRef(0);
  const bumpDownloadPoll = useCallback(() => {
    const next = ++downloadPollRevision.current;
    setDownloadEpoch(next);
    return next;
  }, []);
  const [downloadState, setDownloadState] = useState<DownloadSnapshot>({
    supported_audio: false,
    default_download_dir: "",
    status: "idle",
    done: 0,
    total: 0,
    unit: "章",
    cancelling: false,
  });
  const shelfRequest = useRef(0);
  const settingsInitialized = useRef(false);
  const workspaceRef = useRef<HTMLElement>(null);
  const [saves] = useState(() => new SaveQueue(setSaveState));
  const reader = useRef<ReaderHandle>(null);
  const pendingSettings = useRef<ReadingSettings | undefined>(undefined);
  const settingsTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const powerQueue = useRef(Promise.resolve());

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

  async function retryDownloadTask() {
    const retry = downloadRetryRequest;
    if (!retry || downloadState.status === "running") return;
    setDownloadRetryError(undefined);
    try {
      flushSettings();
      await saves.flush();
      const snap = retry.kind === "book_text"
        ? await startBookTextDownload({ book_id: retry.book_id, origin: retry.origin })
        : retry.kind === "txt_export"
          ? await startTxtExport(retry.request)
          : retry.kind === "chapter_audio"
            ? await startChapterAudioExport(retry.request)
            : await startBookAudioExport(retry.request);
      setDownloadState(snap);
      bumpDownloadPoll();
    } catch (error) {
      setDownloadRetryError(String(error));
    }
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
    setShelfNotice(undefined);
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
    setShelfNotice(undefined);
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
    const onFocus = () => setWindowFocused(document.visibilityState !== "hidden");
    const onBlur = () => setWindowFocused(false);
    const onVisibility = () => {
      if (document.visibilityState === "hidden") {
        setWindowFocused(false);
        capture();
      } else if (typeof document.hasFocus !== "function" || document.hasFocus()) {
        setWindowFocused(true);
      }
    };
    window.addEventListener("focus", onFocus);
    window.addEventListener("blur", onBlur);
    window.addEventListener("pagehide", capture);
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      capture();
      window.removeEventListener("focus", onFocus);
      window.removeEventListener("blur", onBlur);
      window.removeEventListener("pagehide", capture);
      document.removeEventListener("visibilitychange", onVisibility);
    };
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
        await stopReadAloud().catch(() => {});
        await setPowerActive(false).catch((error: unknown) => {
          setPowerError(`无法释放系统防休眠：${String(error)}`);
        });
        await observeReaderActivity({ visible: false, focused: false }).catch(() => {});
        await flushReadingStats().catch(() => {});
        downloadPollRevision.current += 1;
        await shutdownDownloadTask().catch(() => {});
        await shutdownHeatmap().catch(() => {});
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
    if (applySettings && !settingsInitialized.current) setShelfState({ loading: true });
    try {
      const { books, groups = [], hongguo_name = "红果", default_backup_path = "", settings, writable } = await readShelf();
      if (shelfRequest.current !== requestId) return;
      setBooks(books);
      setGroups(groups);
      setHongguoName(hongguo_name);
      setDefaultBackupPath(default_backup_path);
      setGroupFilter((current) => current.startsWith("group:") && !groups.includes(current.slice(6)) ? "all" : current);
      if ((applySettings || !settingsInitialized.current) && !pendingSettings.current) {
        settingsInitialized.current = true;
        const normalizedSort = settings.shelf_sort === 1 || settings.shelf_sort === 2 ? settings.shelf_sort : 0;
        setSettings({ ...defaultReadingSettings, ...settings, shelf_sort: normalizedSort });
        setNight(settings.night);
      }
      setWritable(writable);
      setShelfState({ loading: false });
      return books;
    } catch (error) {
      if (shelfRequest.current === requestId) setShelfState({ loading: false, error: String(error) });
      return undefined;
    }
  }

  const flushBeforeShelfMutation = useCallback(async () => {
    flushSettings();
    if (isTauri()) await flushReadingStats().catch(() => {});
    await saves.retry();
  }, [flushSettings, saves]);

  const stopAloud = useCallback((closeBar = false) => {
    aloudRevision.current += 1;
    aloudTarget.current = undefined;
    setAloudStarting(false);
    setAloudState((prev) => ({ supported: prev.supported, status: "idle", sleep_timer: "off" }));
    if (closeBar) setAloudOpen(false);
    if (isTauri()) void stopReadAloud().catch(() => {});
  }, []);

  useEffect(() => {
    let active = true;
    void readAloudOptions().then((options) => {
      if (!active) return;
      setAloudVoices(options.voices);
      setAloudState((prev) => ({ ...prev, supported: options.supported }));
    }).catch(() => {});
    void readPowerState().then((snapshot) => {
      if (active) setPowerSupported(snapshot.supported);
    }).catch((error: unknown) => {
      if (active) setPowerError(`无法读取防休眠支持状态：${String(error)}`);
    });
    void readDownloadTaskState().then((snap) => {
      if (active) setDownloadState(snap);
    }).catch(() => {});
    void loadShelf(true);
    return () => { active = false; shelfRequest.current += 1; };
  }, []);

  useEffect(() => {
    if (!request) return;
    const activeRequest = request;
    let current = true;
    const load = activeRequest.origin === "hongguo" ? readOnlineChapter : readChapter;
    const historyReturn = returningHistory.current;
    if (!historyReturn) setHistoryError(undefined);
    async function loadRequest() {
      try {
        flushSettings();
        await saves.flush();
      } catch (error) {
        if (!current) return;
        if (historyReturn) {
          returningHistory.current = false;
          setHistoryError(`无法返回到该阅读位置：保存当前位置失败（${String(error)}），请修复保存问题后重试。`);
        }
        setResult({ request, error: String(error) });
        return;
      }
      try {
        const chapter = await load(activeRequest.bookId, activeRequest.chapterId);
        if (!current) return;
        if (historyReturn) {
          returningHistory.current = false;
        }
        setHistoryError(undefined);
        const invalid = activeRequest.find && !matchStillValid(chapter.chapter_text, activeRequest.find, activeRequest.find.query);
        setResult({ request: activeRequest, chapter: activeRequest.position && !invalid ? { ...chapter, position: activeRequest.position } : chapter, findError: invalid ? "章节正文已变化，请重新查找。" : undefined });
      } catch (error) {
        if (!current) return;
        if (historyReturn) {
          returningHistory.current = false;
          setHistoryError(`无法返回到该阅读位置：${String(error)}。书籍或章节可能已删除，或暂时无法读取。`);
        }
        setResult({ request: activeRequest, error: String(error) });
      }
    }
    void loadRequest();
    return () => { current = false; };
  }, [request, saves, flushSettings]);

  const chapter = result?.request === request ? result?.chapter : undefined;
  useLayoutEffect(() => {
    if (catalogOpen) activeCatalogChapter.current?.scrollIntoView({ block: "center" });
  }, [catalogOpen, chapter?.chapter_id]);
  const chapterError = result?.request === request ? result?.error : undefined;
  const reading = scene === "reader" && chapter;
  const currentCatalogIndex = chapter ? chapter.catalog.findIndex((item) => item.id === chapter.chapter_id) : -1;
  const currentChapterTitle = chapter ? (chapter.catalog[currentCatalogIndex]?.title ?? chapter.chapter_id) : "";
  const focusedReader = scene === "reader" && focusMode;
  const idleAloudOpen = aloudOpen && aloudState.status === "idle";
  const readerBodyReady = Boolean(reading && chapter && chapter.chapter_text.trim().length > 0 && !chapterError && writable);

  useEffect(() => {
    if (!isTauri()) return;
    if (readerBodyReady && chapter) {
      readerWasVisible.current = true;
      void observeReaderActivity({
        visible: true,
        focused: windowFocused,
        book_id: chapter.book_id,
        book_title: chapter.book_title,
        chapter_id: chapter.chapter_id,
        human_scroll: false,
      }).catch(() => {});
    } else if (readerWasVisible.current) {
      readerWasVisible.current = false;
      void observeReaderActivity({ visible: false, focused: windowFocused })
        .then(() => flushReadingStats())
        .catch(() => {});
    }
  }, [readerBodyReady, chapter?.book_id, chapter?.book_title, chapter?.chapter_id, windowFocused]);

  async function beginReadAloud(targetChapter = chapter) {
    if (!targetChapter || aloudStarting || !targetChapter.chapter_text.trim()) return;
    const anchor = reader.current?.speechStartAnchor() ?? 0;
    const rev = ++aloudRevision.current;
    aloudTarget.current = { bookId: targetChapter.book_id, chapterId: targetChapter.chapter_id };
    setAloudOpen(true);
    setAloudStarting(true);
    setAloudState((prev) => ({
      supported: prev.supported,
      status: "loading",
      book_id: targetChapter.book_id,
      chapter_id: targetChapter.chapter_id,
      sleep_timer: "off",
    }));
    try {
      const snap = await startReadAloud({
        book_id: targetChapter.book_id,
        chapter_id: targetChapter.chapter_id,
        origin: targetChapter.origin ?? request?.origin,
        anchor,
        voice: settings.read_aloud_voice,
      });
      if (aloudRevision.current === rev) {
        setAloudState(snap);
      } else if (!aloudTarget.current && snap.status !== "idle" && isTauri()) {
        void stopReadAloud().catch(() => {});
      }
    } catch (error) {
      if (aloudRevision.current === rev) {
        setAloudState((prev) => ({ supported: prev.supported, status: "idle", sleep_timer: "off", error: String(error) }));
      }
    } finally {
      if (aloudRevision.current === rev) setAloudStarting(false);
    }
  }

  useEffect(() => {
    if (!request) {
      if (aloudState.status !== "idle" || aloudState.error || aloudOpen) stopAloud(true);
      return;
    }
    const target = aloudTarget.current;
    if (
      (aloudState.status !== "idle" || Boolean(aloudState.error))
      && target
      && (request.bookId !== target.bookId || (request.chapterId && request.chapterId !== target.chapterId))
    ) {
      stopAloud(false);
    }
  }, [request, aloudState.status, aloudState.error, aloudOpen, stopAloud]);

  useEffect(() => {
    const target = aloudTarget.current;
    if (
      chapter
      && (aloudState.status !== "idle" || Boolean(aloudState.error))
      && target
      && (chapter.book_id !== target.bookId || chapter.chapter_id !== target.chapterId)
    ) {
      stopAloud(false);
    }
  }, [chapter, aloudState.status, aloudState.error, stopAloud]);

  useEffect(() => {
    if (scene !== "reader" || !isTauri() || aloudState.status === "idle") return;
    const rev = aloudRevision.current;
    let inFlight = false;
    const timer = setInterval(() => {
      if (inFlight || aloudRevision.current !== rev) return;
      inFlight = true;
      void readAloudState()
        .then((snap) => {
          if (aloudRevision.current === rev) setAloudState(snap);
        })
        .catch((error: unknown) => {
          if (aloudRevision.current === rev) {
            setAloudState((prev) => ({ supported: prev.supported, status: "idle", sleep_timer: "off", error: String(error) }));
          }
        })
        .finally(() => { inFlight = false; });
    }, 120);
    return () => clearInterval(timer);
  }, [scene, aloudState.status]);

  useEffect(() => {
    chapterNoticeRevision.current += 1;
    setChapterDownloadNotice(undefined);
  }, [scene, request?.bookId, request?.chapterId]);

  useEffect(() => {
    const wasRunning = prevDownloadStatus.current === "running";
    prevDownloadStatus.current = downloadState.status;
    if (wasRunning && downloadState.status === "finished" && downloadState.kind === "book_text") {
      void loadShelf(false);
    }
  }, [downloadState.status, downloadState.kind]);

  useEffect(() => {
    if (!isTauri() || downloadState.status !== "running") return;
    let active = true;
    const rev = downloadPollRevision.current;
    let inFlight = false;
    const timer = setInterval(() => {
      if (inFlight || !active || downloadPollRevision.current !== rev) return;
      inFlight = true;
      void readDownloadTaskState()
        .then((snap) => {
          if (active && downloadPollRevision.current === rev) setDownloadState(snap);
        })
        .catch(() => {})
        .finally(() => { inFlight = false; });
    }, 120);
    return () => { active = false; clearInterval(timer); };
  }, [downloadState.status, downloadEpoch]);

  async function handleDownloadChapterText(targetChapter: LocalChapter) {
    if (savingChapterText) return;
    const noticeRev = chapterNoticeRevision.current;
    setSavingChapterText(true);
    setChapterDownloadNotice(undefined);
    try {
      flushSettings();
      await saves.flush();
      const msg = await downloadOfflineChapter({
        book_id: targetChapter.book_id,
        chapter_id: targetChapter.chapter_id,
        origin: targetChapter.origin ?? request?.origin,
      });
      if (chapterNoticeRevision.current === noticeRev) {
        setChapterDownloadNotice({ text: msg });
      }
      await loadShelf(false);
    } catch (err) {
      if (chapterNoticeRevision.current === noticeRev) {
        setChapterDownloadNotice({ text: err instanceof Error ? err.message : String(err), error: true });
      }
    } finally {
      setSavingChapterText(false);
    }
  }

  async function handleStartBookTextDownload(targetChapter: LocalChapter) {
    if (startingBookTextRef.current || downloadState.status === "running") return;
    startingBookTextRef.current = true;
    setStartingBookText(true);
    const noticeRev = chapterNoticeRevision.current;
    setChapterDownloadNotice(undefined);
    try {
      flushSettings();
      await saves.flush();
      const snap = await startBookTextDownload({
        book_id: targetChapter.book_id,
        origin: targetChapter.origin ?? request?.origin,
      });
      setDownloadRetryRequest({
        kind: "book_text",
        book_id: targetChapter.book_id,
        origin: targetChapter.origin ?? request?.origin,
      });
      bumpDownloadPoll();
      setDownloadState(snap);
      await loadShelf(false);
    } catch (err) {
      if (isTauri()) {
        const rev = bumpDownloadPoll();
        void readDownloadTaskState()
          .then((snap) => { if (downloadPollRevision.current === rev) setDownloadState(snap); })
          .catch(() => {});
      }
      if (chapterNoticeRevision.current === noticeRev) {
        setChapterDownloadNotice({ text: err instanceof Error ? err.message : String(err), error: true });
      }
    } finally {
      startingBookTextRef.current = false;
      setStartingBookText(false);
    }
  }

  function closeFind() { setFindOpen(false); setFindTarget(undefined); reader.current?.locate(undefined); findButton.current?.focus(); }

  const anyModalOrPopoverOpen = catalogOpen || layoutOpen || bookmarksOpen || historyOpen || downloadMenuOpen || downloadCenterOpen || mp3ExportMode !== null || txtExportMode !== null || weeklyReportOpen || auxOverlayOpen;

  useEffect(() => {
    if (scene !== "reader" || chapterError) {
      setAutoScroll("off");
      setAutoScrollDeadline(undefined);
    }
    else if (anyModalOrPopoverOpen || findOpen || aloudState.status !== "idle" || !windowFocused) {
      setAutoScroll((current) => current === "running" ? "paused" : current);
    }
  }, [scene, chapterError, anyModalOrPopoverOpen, findOpen, aloudState.status, windowFocused]);

  useEffect(() => {
    if (autoScroll === "off" || !autoScrollDeadline) return;
    const expire = () => {
      if (Date.now() >= autoScrollDeadline) {
        setAutoScroll("off");
        setAutoScrollDeadline(undefined);
      }
    };
    expire();
    const timer = setInterval(expire, 250);
    return () => clearInterval(timer);
  }, [autoScroll, autoScrollDeadline]);

  useEffect(() => {
    if (!isTauri()) return;
    const active = settings.prevent_sleep && (
      (autoScroll === "running" && windowFocused)
      || aloudState.status === "playing"
    );
    const operation = powerQueue.current.then(() => setPowerActive(active));
    powerQueue.current = operation.then(() => undefined, () => undefined);
    void operation.then((snapshot) => {
      setPowerSupported(snapshot.supported);
      setPowerError(undefined);
    }).catch((error: unknown) => {
      setPowerError(`无法${active ? "启用" : "释放"}系统防休眠：${String(error)}`);
    });
  }, [settings.prevent_sleep, autoScroll, aloudState.status, windowFocused]);

  useEffect(() => {
    const nextBookId = request?.bookId;
    if (prevBookId.current && prevBookId.current !== nextBookId) {
      setSummaryOpen(false);
      if (isTauri()) void chapterSummaryCancel().catch(() => {});
    }
    prevBookId.current = nextBookId;
  }, [request?.bookId]);

  useEffect(() => {
    const nextKey = chapter ? `${chapter.book_id}\0${chapter.chapter_id}` : undefined;
    if (prevChapterKey.current && nextKey && prevChapterKey.current !== nextKey) {
      if (isTauri()) void chapterSummaryCancel().catch(() => {});
    }
    prevChapterKey.current = nextKey;
  }, [chapter?.book_id, chapter?.chapter_id]);

  useEffect(() => {
    if (scene !== "reader") {
      stopAloud(true);
      setFocusMode(false);
      setSummaryOpen(false);
      if (wasInReader.current) {
        wasInReader.current = false;
        if (isTauri()) void chapterSummaryCancel().catch(() => {});
      }
      setCatalogOpen(false);
      setBookmarksOpen(false);
      setLayoutOpen(false);
      setDownloadMenuOpen(false);
      setMp3ExportMode(null);
      setTxtExportMode(null);
      setChapterDownloadNotice(undefined);
      return;
    }
    wasInReader.current = true;
    const onF11 = (event: KeyboardEvent) => {
      if (event.repeat || document.body.inert || event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
      if (event.key === "F11") {
        event.preventDefault();
        setCatalogOpen(false);
        setBookmarksOpen(false);
        setLayoutOpen(false);
        setDownloadMenuOpen(false);
        setMp3ExportMode(null);
        setTxtExportMode(null);
        setFocusMode((value) => {
          const next = !value;
          if (next) setSummaryOpen(false);
          return next;
        });
      }
    };
    window.addEventListener("keydown", onF11);
    return () => window.removeEventListener("keydown", onF11);
  }, [scene, stopAloud]);

  useEffect(() => {
    if (!focusedReader || findOpen || idleAloudOpen || summaryOpen || anyModalOrPopoverOpen) return;
    const onEscape = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !event.defaultPrevented && !document.body.inert) {
        event.preventDefault();
        setFocusMode(false);
      }
    };
    window.addEventListener("keydown", onEscape);
    return () => window.removeEventListener("keydown", onEscape);
  }, [focusedReader, findOpen, idleAloudOpen, summaryOpen, anyModalOrPopoverOpen]);

  useEffect(() => {
    if (!summaryOpen || !reading || anyModalOrPopoverOpen || findOpen || idleAloudOpen) return;
    const close = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !document.body.inert && !event.defaultPrevented) {
        event.preventDefault();
        setSummaryOpen(false);
        requestAnimationFrame(() => summaryButton.current?.focus());
      }
    };
    window.addEventListener("keydown", close);
    return () => window.removeEventListener("keydown", close);
  }, [summaryOpen, reading, anyModalOrPopoverOpen, findOpen, idleAloudOpen]);

  useEffect(() => {
    if (!idleAloudOpen || scene !== "reader" || findOpen || anyModalOrPopoverOpen) return;
    const onEscape = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !event.defaultPrevented && !document.body.inert) {
        event.preventDefault();
        setAloudOpen(false);
        aloudButton.current?.focus();
      }
    };
    window.addEventListener("keydown", onEscape);
    return () => window.removeEventListener("keydown", onEscape);
  }, [idleAloudOpen, scene, findOpen, anyModalOrPopoverOpen]);

  useEffect(() => {
    if (!findOpen || scene !== "reader" || anyModalOrPopoverOpen) return;
    const escape = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !event.defaultPrevented && !document.body.inert) {
        event.preventDefault(); closeFind();
      }
    };
    window.addEventListener("keydown", escape);
    return () => window.removeEventListener("keydown", escape);
  }, [findOpen, scene, anyModalOrPopoverOpen]);

  useEffect(() => {
    if (!reading || anyModalOrPopoverOpen) return;
    const find = (event: KeyboardEvent) => {
      if (!document.body.inert && !event.defaultPrevented && !event.altKey && (event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "f") {
        event.preventDefault(); setFindOpen(true); setFindFocus((value) => value + 1);
      }
    };
    window.addEventListener("keydown", find);
    return () => window.removeEventListener("keydown", find);
  }, [reading, anyModalOrPopoverOpen]);

  async function persistChapterRead(target: LocalChapter, read: boolean) {
    if (!writable || readStateBusy) return;
    setReadStateBusy(true);
    setReadStateError(undefined);
    try {
      await setChapterRead(target.book_id, target.chapter_id, read);
      setResult((current) => {
        if (!current || current.request !== request || current.chapter?.chapter_id !== target.chapter_id) return current;
        return { ...current, chapter: { ...current.chapter, is_read: read } };
      });
    } catch (error) {
      setReadStateError(String(error));
    } finally {
      setReadStateBusy(false);
    }
  }

  function recordReadingReturn() {
    if (!chapter) return;
    const position = reader.current?.capture();
    if (!position) return;
    setHistoryError(undefined);
    setReadingHistory((history) => [
      {
        bookId: chapter.book_id,
        bookTitle: chapter.book_title,
        origin: chapter.origin ?? request?.origin ?? "local",
        chapterId: chapter.chapter_id,
        position,
      },
      ...history,
    ].slice(0, 10));
  }

  function returnToReadingLocation(location: ReadingReturn) {
    reader.current?.capture();
    setAutoScroll("off");
    setAutoScrollDeadline(undefined);
    if (aloudState.status !== "idle" || aloudState.error) stopAloud(false);
    setHistoryError(undefined);
    returningHistory.current = true;
    setRequest({
      bookId: location.bookId,
      origin: location.origin,
      chapterId: location.chapterId,
      position: location.position,
    });
    setHistoryOpen(false);
  }

  async function selectChapter(chapterId: string, markCurrentRead = false, saveReturn = false) {
    if (saveReturn) recordReadingReturn();
    setFindTarget(undefined);
    if (!markCurrentRead) {
      setAutoScroll("off");
      setAutoScrollDeadline(undefined);
    }
    if (chapter && chapter.chapter_id !== chapterId) {
      if (isTauri()) void chapterSummaryCancel().catch(() => {});
      if (markCurrentRead && !chapter.is_read && chapter.chapter_text.trim()) {
        await persistChapterRead(chapter, true);
      }
      setRequest({ bookId: chapter.book_id, origin: chapter.origin ?? request?.origin, chapterId });
    }
    setCatalogOpen(false);
  }

  useEffect(() => {
    if (!reading || anyModalOrPopoverOpen) return;
    function onKey(event: KeyboardEvent) {
      if (document.body.inert) return;
      if (!chapter || event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
      if (event.target instanceof Element && event.target.closest("button, a, input, select, textarea, [contenteditable]")) return;
      if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
      const index = chapter.catalog.findIndex(({ id }) => id === chapter.chapter_id);
      const entry = chapter.catalog[index + (event.key === "ArrowLeft" ? -1 : 1)];
      if (entry) {
        event.preventDefault();
        if (isTauri()) void chapterSummaryCancel().catch(() => {});
        setFindTarget(undefined);
        setRequest({ bookId: chapter.book_id, origin: chapter.origin ?? request?.origin, chapterId: entry.id });
      }
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [reading, chapter, request, anyModalOrPopoverOpen]);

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
        <label>阅读主题
          <select aria-label="阅读主题" value={settings.reading_theme} onChange={(event) => changeSettings({ ...settings, reading_theme: event.target.value as ReadingSettings["reading_theme"] })}>
            <option value="paper">纸白</option><option value="green">护眼绿</option><option value="sepia">暖纸</option>
          </select>
        </label>
        <p className="layout-hint">夜间模式开启时使用夜间配色；字体随系统可用情况回退。</p>
        <label>阅读字体
          <select aria-label="阅读字体" value={settings.reading_font} onChange={(event) => changeSettings({ ...settings, reading_font: event.target.value as ReadingSettings["reading_font"] })}>
            <option value="serif">宋体</option><option value="sans">黑体</option><option value="kai">楷体</option>
          </select>
        </label>
        <label>正文对齐
          <select aria-label="正文对齐" value={settings.reading_align} onChange={(event) => changeSettings({ ...settings, reading_align: event.target.value as ReadingSettings["reading_align"] })}>
            <option value="left">左对齐</option><option value="justify">两端对齐</option>
          </select>
        </label>
        <label className="layout-checkbox">
          <input aria-label="首行缩进" type="checkbox" checked={settings.reading_indent} onChange={(event) => changeSettings({ ...settings, reading_indent: event.target.checked })} />
          首行缩进
        </label>
        <label>阅读亮度 <output>{settings.reading_brightness}%</output>
          <input aria-label="阅读亮度" type="range" min="50" max="100" value={settings.reading_brightness} onChange={(event) => changeSettings({ ...settings, reading_brightness: event.target.valueAsNumber })} />
        </label>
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
          <input aria-label="防止系统休眠" type="checkbox" checked={settings.prevent_sleep} disabled={!powerSupported} onChange={(event) => changeSettings({ ...settings, prevent_sleep: event.target.checked })} />
          防止系统休眠{!powerSupported && "（仅 macOS 支持）"}
        </label>
        {powerError && <p role="alert" className="save-error">{powerError}</p>}
        <label className="layout-checkbox">
          <input aria-label="夜间模式" type="checkbox" checked={night} onChange={(event) => changeSettings({ ...settings, night: event.target.checked })} />
          夜间模式
        </label>
      </Popover.Content></Popover.Portal>
    </Popover.Root>
  );

  const autoScrollControl = (
    <div className="auto-scroll-controls">
      <Button variant="ghost" aria-label={autoScroll === "off" ? "自动滚动" : autoScroll === "running" ? "暂停自动滚动" : "继续自动滚动"} onClick={() => {
        if (autoScroll === "running") setAutoScroll("paused");
        else {
          if (autoScroll === "off") {
            const duration = autoScrollTimer === "minutes15" ? 15 * 60_000 : autoScrollTimer === "minutes30" ? 30 * 60_000 : undefined;
            setAutoScrollDeadline(duration ? Date.now() + duration : undefined);
          }
          setAutoScroll("running");
        }
      }}>
        {autoScroll === "running" ? "暂停滚动" : autoScroll === "paused" ? "继续滚动" : "自动滚动"}
      </Button>
      <label>定时停止
        <select aria-label="自动滚动定时" value={autoScrollTimer} onChange={(event) => {
          const timer = event.target.value as AutoScrollTimerMode;
          setAutoScrollTimer(timer);
          const duration = timer === "minutes15" ? 15 * 60_000 : timer === "minutes30" ? 30 * 60_000 : undefined;
          setAutoScrollDeadline(autoScroll !== "off" && duration ? Date.now() + duration : undefined);
        }}>
          <option value="off">关闭定时</option>
          <option value="minutes15">15 分钟</option>
          <option value="minutes30">30 分钟</option>
          <option value="chapter_end">本章结束</option>
        </select>
      </label>
      {autoScroll !== "off" && <label>速度 <input aria-label="自动滚动速度" type="range" min="10" max="100" step="5" value={settings.auto_scroll_speed} onChange={(event) => changeSettings({ ...settings, auto_scroll_speed: event.target.valueAsNumber })} /></label>}
    </div>
  );

  const readingHistoryControl = (
    <Popover.Root open={historyOpen} onOpenChange={(open) => { setHistoryOpen(open); if (open) setHistoryError(undefined); }}>
      <Popover.Trigger asChild>
        <Button aria-label="阅读位置历史" title="阅读位置历史" size="icon" variant="ghost" disabled={!readingHistory.length}>
          <History />
        </Button>
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Content className="layout-panel position-history-panel" align="end" sideOffset={10}>
          <strong>最近跳转前的位置</strong>
          {historyError && <p role="alert" className="save-error">{historyError}</p>}
          <ol>{readingHistory.map((location, index) => (
            <li key={`${location.bookId}/${location.chapterId}/${location.position.text_anchor?.[0] ?? location.position.scroll}/${index}`}>
              <Button variant="ghost" onClick={() => returnToReadingLocation(location)}>
                《{location.bookTitle}》 · {location.position.chapter_title}
              </Button>
            </li>
          ))}</ol>
        </Popover.Content>
      </Popover.Portal>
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
          <Button aria-label="下载任务中心" title="下载任务中心" size="icon" variant="ghost" onClick={() => setDownloadCenterOpen(true)}>
            <Download />
          </Button>
          {reading && <>
            {autoScrollControl}
            {readingHistoryControl}
            {aloudState.supported && (
              <Button
                ref={aloudButton}
                aria-label="听书"
                title="听书：从当前段落或选中文字开始（Edge TTS 需要联网）"
                size="icon"
                variant="ghost"
                aria-pressed={aloudOpen || aloudState.status !== "idle"}
                disabled={!chapter.chapter_text.trim() && aloudState.status === "idle" && !aloudOpen}
                onClick={() => {
                  if (aloudState.status !== "idle") stopAloud(true);
                  else if (aloudOpen) setAloudOpen(false);
                  else void beginReadAloud(chapter);
                }}
              >
                <Volume2 />
              </Button>
            )}
            <Button ref={findButton} aria-label="查找" title="查找 (⌘/Ctrl+F)" size="icon" variant="ghost" aria-pressed={findOpen} onClick={() => {
              if (findOpen) closeFind(); else { setFindOpen(true); setFindFocus((value) => value + 1); }
            }}><Search /></Button>
            <Bookmarks key={chapter.book_id} chapter={chapter} open={bookmarksOpen} onOpenChange={setBookmarksOpen} writable={writable} saves={saves}
              snapshot={() => reader.current?.capture()} onJump={(position) => { recordReadingReturn(); setAutoScroll("off"); setAutoScrollDeadline(undefined); if (aloudState.status !== "idle" || aloudState.error) stopAloud(false); setFindTarget(undefined); setRequest({ bookId: chapter.book_id, origin: chapter.origin ?? request?.origin, chapterId: position.item_id, position }); }} />
            <DownloadMenuPopover
              open={downloadMenuOpen}
              onOpenChange={setDownloadMenuOpen}
              triggerRef={downloadButton}
              writable={writable}
              origin={chapter.origin ?? request?.origin ?? "local"}
              chapterReady={Boolean(chapter.chapter_text.trim())}
              bookReady={chapter.catalog.length > 0}
              supportedAudio={downloadState.supported_audio || aloudState.supported}
              taskRunning={downloadState.status === "running" || startingBookText}
              savingChapter={savingChapterText}
              onDownloadChapterText={() => void handleDownloadChapterText(chapter)}
              onOpenChapterAudio={() => setMp3ExportMode("chapter")}
              onDownloadBookText={() => void handleStartBookTextDownload(chapter)}
              onOpenBookAudio={() => setMp3ExportMode("book")}
              onOpenChapterTxt={() => setTxtExportMode("chapter")}
              onOpenBookTxt={() => setTxtExportMode("book")}
            />
            <ReaderAuxDialogs
              bookId={chapter.book_id}
              bookTitle={chapter.book_title}
              chapterId={chapter.chapter_id}
              chapterTitle={currentChapterTitle}
              origin={chapter.origin ?? request?.origin ?? "local"}
              isRead={chapter.is_read}
              writable={writable}
              onToggleRead={() => persistChapterRead(chapter, !chapter.is_read)}
              onJump={selectChapter}
              onOverlayChange={setAuxOverlayOpen}
              openSettingsSignal={openAiSettingsSignal}
              settingsReturnFocusRef={summaryPrimaryAction}
              onSettingsSaved={() => setSummaryRefreshSignal((v) => v + 1)}
            />
            <Button
              ref={summaryButton}
              variant="ghost"
              size="icon"
              aria-label="本章总结"
              title="本章总结"
              aria-pressed={summaryOpen}
              onClick={() => setSummaryOpen((open) => !open)}
            >
              <Sparkles />
            </Button>
            <Dialog.Root open={catalogOpen} onOpenChange={setCatalogOpen}>
              <Dialog.Trigger asChild><Button aria-label="目录" title="目录" size="icon" variant="ghost"><List /></Button></Dialog.Trigger>
              <Dialog.Portal>
                <Dialog.Overlay className="catalog-overlay" />
                <Dialog.Content className="catalog-panel" aria-describedby={undefined} onOpenAutoFocus={() => activeCatalogChapter.current?.scrollIntoView({ block: "center" })}>
                  <header><Dialog.Title>目录</Dialog.Title><Dialog.Close asChild><Button aria-label="关闭目录" size="icon" variant="ghost"><X /></Button></Dialog.Close></header>
                  <ol>{chapter.catalog.map(({ id, title }) => (
                    <li key={id}><Button ref={id === chapter.chapter_id ? activeCatalogChapter : undefined} variant="ghost" aria-current={id === chapter.chapter_id ? "true" : undefined} onClick={() => void selectChapter(id, false, true)}>{title}</Button></li>
                  ))}</ol>
                </Dialog.Content>
              </Dialog.Portal>
            </Dialog.Root>
            {layoutControl}
            <Button aria-label="专注阅读" title="专注阅读 (F11)" size="icon" variant="ghost" onClick={() => { setCatalogOpen(false); setBookmarksOpen(false); setLayoutOpen(false); setDownloadMenuOpen(false); setMp3ExportMode(null); setTxtExportMode(null); setSummaryOpen(false); setFocusMode(true); }}><Maximize2 /></Button>
          </>}
          <Button aria-label="夜间模式" aria-pressed={night} size="icon" variant="ghost" onClick={() => changeSettings({ ...settings, night: !night })}>
            {night ? <Sun aria-hidden="true" /> : <Moon aria-hidden="true" />}
          </Button>
        </div>
      </div> : (
        <div className="focus-controls">
          {reading && <Button aria-label="下载任务中心" title="下载任务中心" size="icon" variant="ghost" onClick={() => setDownloadCenterOpen(true)}><Download /></Button>}
          {reading && !findOpen && !aloudOpen && aloudState.status === "idle" && autoScrollControl}
            {reading && readingHistoryControl}
          {reading && layoutControl}
          <Button aria-label="退出专注" title="退出专注 (F11 / Esc)" size="icon" variant="ghost" onClick={() => { setLayoutOpen(false); setFocusMode(false); }}><Minimize2 /></Button>
        </div>
      )}
      {scene === "reader" && request && aloudState.supported && (
        <ReaderAloud
          open={aloudOpen || aloudState.status !== "idle"}
          voices={aloudVoices}
          voice={settings.read_aloud_voice}
          speed={settings.read_aloud_speed}
          follow={settings.read_aloud_follow}
          canStart={Boolean(chapter?.chapter_text.trim())}
          starting={aloudStarting}
          state={aloudState}
          onVoiceChange={(voice) => {
            changeSettings({ ...settings, read_aloud_voice: voice });
            if (isTauri()) {
              const rev = aloudRevision.current;
              void setReadAloudVoice(voice)
                .then((snap) => { if (aloudRevision.current === rev) setAloudState(snap); })
                .catch(() => {});
            }
          }}
          onSpeedChange={(speed) => {
            changeSettings({ ...settings, read_aloud_speed: speed });
            if (isTauri()) {
              const rev = aloudRevision.current;
              void setReadAloudSpeed(speed)
                .then((snap) => { if (aloudRevision.current === rev) setAloudState(snap); })
                .catch((error: unknown) => {
                  if (aloudRevision.current === rev) setAloudState((prev) => ({ ...prev, error: String(error) }));
                });
            }
          }}
          onFollowChange={(follow) => changeSettings({ ...settings, read_aloud_follow: follow })}
          onStart={() => void beginReadAloud()}
          onTogglePause={() => {
            const rev = aloudRevision.current;
            void toggleReadAloudPause()
              .then((snap) => { if (aloudRevision.current === rev) setAloudState(snap); })
              .catch(() => {});
          }}
          onSleepTimerChange={(timer: SleepTimerMode) => {
            const rev = aloudRevision.current;
            void setReadAloudSleepTimer(timer)
              .then((snap) => { if (aloudRevision.current === rev) setAloudState(snap); })
              .catch(() => {});
          }}
          onStop={() => stopAloud(false)}
          onClose={() => { setAloudOpen(false); aloudButton.current?.focus(); }}
        />
      )}
      {scene === "reader" && request && <ReaderFind key={request.bookId} bookId={request.bookId} chapter={chapter} cachedOnly={request.origin === "hongguo"} open={findOpen} focusKey={findFocus} onClose={closeFind}
        jumpError={result?.request === request ? result.findError : undefined}
        onLocate={(match) => { if (!match) setFindTarget(undefined); reader.current?.locate(match); }} onJump={(hit, query) => {
          recordReadingReturn();
          setAutoScroll("off");
          setAutoScrollDeadline(undefined);
          if (aloudState.status !== "idle" || aloudState.error) stopAloud(false);
          setFindTarget({ bookId: request.bookId, chapterId: hit.chapter_id, match: { start: hit.start, end: hit.end } });
          setRequest({ bookId: request.bookId, origin: request.origin, chapterId: hit.chapter_id, find: { start: hit.start, end: hit.end, query }, position: { item_id: hit.chapter_id, chapter_title: hit.chapter_title, text_anchor: [hit.start, 0], scroll: 0 } });
        }} />}
      {!focusedReader && (
        <DownloadTaskBar
          task={downloadState}
          chapterNotice={scene === "reader" ? chapterDownloadNotice : undefined}
          onCancel={() => {
            if (!isTauri()) return;
            const rev = bumpDownloadPoll();
            void cancelDownloadTask()
              .then((snap) => { if (downloadPollRevision.current === rev) setDownloadState(snap); })
              .catch(() => {});
          }}
          onDismiss={() => {
            if (!isTauri()) {
              setDownloadState((prev) => ({ ...prev, status: "idle", message: undefined, error: undefined }));
              return;
            }
            const rev = bumpDownloadPoll();
            void dismissDownloadTask()
              .then((snap) => { if (downloadPollRevision.current === rev) setDownloadState(snap); })
              .catch(() => {});
          }}
          onClearNotice={() => setChapterDownloadNotice(undefined)}
        />
      )}
      <DownloadTaskCenter
        open={downloadCenterOpen}
        onOpenChange={setDownloadCenterOpen}
        task={downloadState}
        retryAvailable={Boolean(downloadRetryRequest)}
        retryError={downloadRetryError}
        onRetry={() => void retryDownloadTask()}
        onCancel={() => {
          if (!isTauri()) return;
          const rev = bumpDownloadPoll();
          setDownloadRetryError(undefined);
          void cancelDownloadTask()
            .then((snap) => { if (downloadPollRevision.current === rev) setDownloadState(snap); })
            .catch((error: unknown) => setDownloadRetryError(String(error)));
        }}
        onDismiss={() => {
          if (!isTauri()) {
            setDownloadState((previous) => ({ ...previous, status: "idle", message: undefined, error: undefined }));
            setDownloadRetryRequest(undefined);
            return;
          }
          const rev = bumpDownloadPoll();
          void dismissDownloadTask()
            .then((snap) => {
              if (downloadPollRevision.current === rev) setDownloadState(snap);
              setDownloadRetryRequest(undefined);
              setDownloadRetryError(undefined);
            })
            .catch((error: unknown) => setDownloadRetryError(String(error)));
        }}
      />
      {reading && (
        <TxtExportDialog
          mode={txtExportMode}
          onClose={() => setTxtExportMode(null)}
          returnFocusRef={downloadButton}
          bookId={chapter.book_id}
          bookTitle={chapter.book_title}
          chapterId={chapter.chapter_id}
          chapterTitle={chapter.catalog.find((c) => c.id === chapter.chapter_id)?.title ?? chapter.book_title}
          origin={chapter.origin ?? request?.origin ?? "local"}
          defaultDir={settings.export_directory || downloadState.default_download_dir}
          beforeStart={async () => { flushSettings(); await saves.flush(); }}
          onStarted={(snap, retry) => { bumpDownloadPoll(); setChapterDownloadNotice(undefined); setDownloadState(snap); setDownloadRetryRequest(retry); }}
        />
      )}
      {reading && (
        <Mp3ExportDialog
          mode={mp3ExportMode}
          onClose={() => { setMp3ExportMode(null); downloadButton.current?.focus(); }}
          returnFocusRef={downloadButton}
          bookId={chapter.book_id}
          bookTitle={chapter.book_title}
          chapterId={chapter.chapter_id}
          chapterTitle={chapter.catalog.find((c) => c.id === chapter.chapter_id)?.title ?? chapter.book_title}
          chapterCount={chapter.catalog.length}
          origin={chapter.origin ?? request?.origin ?? "local"}
          defaultDir={settings.export_directory || downloadState.default_download_dir}
          voices={aloudVoices}
          defaultVoice={settings.read_aloud_voice}
          beforeStart={async () => {
            flushSettings();
            await saves.flush();
          }}
          onStarted={(snap, retry) => {
            bumpDownloadPoll();
            setChapterDownloadNotice(undefined);
            setDownloadState(snap);
            setDownloadRetryRequest(retry);
          }}
        />
      )}
      </header>

      <div className={reading && summaryOpen ? "workspace-row with-summary" : "workspace-row"}>
      <main className="workspace" ref={workspaceRef} data-reading-theme={reading ? settings.reading_theme : undefined} style={reading && settings.reading_brightness < 100 ? { filter: `brightness(${settings.reading_brightness / 100})` } : undefined}>
        {reading && readStateError && <p role="alert" className="reader-state-error">{readStateError}</p>}
        {reading && historyError && <p role="alert" className="reader-state-error">{historyError}</p>}
        {reading ? <LocalReader key={`${chapter.book_id}/${chapter.chapter_id}`} ref={reader} chapter={chapter} settings={settings} autoScrolling={autoScroll === "running"} stopAtChapterEnd={autoScrollTimer === "chapter_end"} onPauseAutoScroll={() => setAutoScroll((current) => current === "running" ? "paused" : current)} onStopAutoScroll={() => { setAutoScroll("off"); setAutoScrollDeadline(undefined); }} overlayOpen={anyModalOrPopoverOpen || findOpen} spokenRange={aloudState.status !== "idle" && aloudState.book_id === chapter.book_id && aloudState.chapter_id === chapter.chapter_id ? aloudState.active_range : undefined} followSpoken={Boolean(aloudState.status === "playing" && settings.read_aloud_follow && !anyModalOrPopoverOpen && aloudState.book_id === chapter.book_id && aloudState.chapter_id === chapter.chapter_id)} initialMatch={findOpen && !result?.findError && findTarget?.bookId === chapter.book_id && findTarget.chapterId === chapter.chapter_id ? findTarget.match : undefined} onSelect={selectChapter} onPosition={onPosition} onHumanScroll={() => {
          if (isTauri() && writable && windowFocused) {
            void observeReaderActivity({
              visible: true,
              focused: true,
              book_id: chapter.book_id,
              book_title: chapter.book_title,
              chapter_id: chapter.chapter_id,
              human_scroll: true,
            }).catch(() => {});
          }
        }} /> : scene === "reader" && request ? (
          <section className="empty-scene" aria-busy={!chapterError}>
            <h1>{chapterError ? "章节加载失败" : "正在读取章节"}</h1>
            {chapterError && <><p role="alert">{chapterError}</p>{historyError && <p role="alert">{historyError}</p>}<Button onClick={() => setRequest({ ...request })}>重试</Button></>}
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
            {shelfNotice && <p role="status">{shelfNotice}</p>}
            {updates.loading && <p role="status">正在检查目录更新…</p>}
            {updates.message && <p role="status">{updates.message}</p>}
            {updates.error && <div><p role="alert">{updates.error}</p><Button onClick={() => void checkUpdates(updates.bookId!, true)}>重试检查更新</Button></div>}
            {cacheState.loading && <p role="status">正在清理阅读缓存…</p>}
            {cacheState.message && <p role="status">{cacheState.message}</p>}
            {cacheState.error && <div><p role="alert">{cacheState.error}</p><Button onClick={() => void clearCache(true)}>重试清除缓存</Button></div>}
            {writable && (
              <div className="shelf-tools">
                <Button variant="ghost" onClick={() => setManagementOpen(true)}>应用管理</Button>
                <Button ref={weeklyReportButton} variant="ghost" onClick={() => setWeeklyReportOpen(true)}>阅读周报</Button>
                <Button variant="ghost" onClick={() => setImportOpen(true)}>导入书籍…</Button>
                <Button variant="ghost" onClick={() => setSourceOpen(true)}>书源管理…</Button>
                <Button variant="ghost" onClick={() => setBackupOpen(true)}>备份与恢复…</Button>
                <Button variant="ghost" onClick={() => setRemoveCandidate("")}>清理未收藏记录…</Button>
                <Button variant="ghost" disabled={!!updates.loading || !!cacheState.loading} title="清除已缓存的在线目录和正文；书架与阅读进度会保留。" onClick={() => void clearCache()}>清除阅读缓存</Button>
              </div>
            )}
            <div className="shelf-filters">
              <Button variant="ghost" aria-pressed={collection === "pinned"} onClick={() => setCollection("pinned")}>收藏</Button>
              <Button variant="ghost" aria-pressed={collection === "history"} onClick={() => setCollection("history")}>阅读历史</Button>
              <Button variant="ghost" aria-pressed={collection === "all"} onClick={() => setCollection("all")}>全部记录</Button>
              <select aria-label="书架分组" value={groupFilter} onChange={(event) => setGroupFilter(event.target.value as GroupFilter)}>
                <option value="all">所有分组</option>
                <option value="ungrouped">未分组</option>
                {groups.map((name) => <option key={name} value={`group:${name}`}>{name}</option>)}
              </select>
              {writable && <GroupManager groups={groups} selected={groupFilter} writable={writable} beforeWrite={flushBeforeShelfMutation} onGroupsChanged={async () => { await loadShelf(false); }} onSelect={setGroupFilter} />}
              <select aria-label="书架排序" value={String(settings.shelf_sort ?? 0)} onChange={(event) => changeSettings({ ...settings, shelf_sort: Number(event.target.value) })}>
                <option value="0">最近阅读</option>
                <option value="1">书名排序</option>
                <option value="2">作者排序</option>
              </select>
              <input aria-label="查找书架书籍" placeholder="查找书名或作者" value={filter} onChange={(event) => setFilter(event.target.value)} />
            </div>
            {shelfState.loading ? <p role="status">正在读取书库…</p> : shelfState.error ? (
              <><p role="alert">{shelfState.error}</p><Button onClick={() => void loadShelf(!settingsInitialized.current)}>重试</Button></>
            ) : <Shelf
              books={(() => {
                const filtered = books.filter((book) =>
                  (collection === "pinned" ? book.pinned : collection === "history" ? Boolean(book.position) : true)
                  && (groupFilter === "all" ? true : groupFilter === "ungrouped" ? !book.group : book.group === groupFilter.slice(6))
                  && `${book.title} ${book.author}`.toLowerCase().includes(filter.trim().toLowerCase())
                );
                const sort = settings.shelf_sort ?? 0;
                if (sort === 1) return [...filtered].sort((a, b) => a.title < b.title ? -1 : a.title > b.title ? 1 : 0);
                if (sort === 2) return [...filtered].sort((a, b) => a.author < b.author ? -1 : a.author > b.author ? 1 : 0);
                return filtered;
              })()}
              groups={groups}
              hongguoName={hongguoName}
              writable={writable}
              checking={!!updates.loading || !!cacheState.loading}
              onCheck={(book) => void checkUpdates(book.id)}
              onPin={(book, pinned) => {
                setBooks((current) => current.map((item) => item.id === book.id ? { ...item, pinned } : item));
                saves.enqueue(`pin:${book.id}`, async () => {
                  try {
                    const committed = await setShelfPin(book.id, pinned);
                    setBooks((current) => current.map((item) => item.id === book.id ? { ...item, pinned: committed } : item));
                  } catch (err) {
                    void loadShelf(false);
                    throw err;
                  }
                });
              }}
              onMoveGroup={(book, group) => {
                setBooks((current) => current.map((item) => item.id === book.id ? { ...item, group: group ?? undefined } : item));
                saves.enqueue(`group:${book.id}`, async () => {
                  try {
                    await moveShelfBookGroup(book.id, group);
                    setBooks((current) => current.map((item) => item.id === book.id ? { ...item, group: group ?? undefined } : item));
                  } catch (err) {
                    void loadShelf(false);
                    throw err;
                  }
                });
              }}
              onRemove={(book) => setRemoveCandidate(book.id)}
              onOpen={(book) => { setShelfNotice(undefined); setFindTarget(undefined); setRequest({ bookId: book.id, origin: book.origin ?? "local" }); setScene("reader"); }}
            />}
            <WeeklyReportDialog open={weeklyReportOpen} onOpenChange={setWeeklyReportOpen} returnFocusRef={weeklyReportButton} />
            <BookImportDialog open={importOpen} onOpenChange={setImportOpen} beforeWrite={flushBeforeShelfMutation} onImported={(bookId, title) => {
              setFilter("");
              setCollection("all");
              setGroupFilter("all");
              setShelfNotice(`已导入《${title}》`);
              void loadShelf(false);
              setFindTarget(undefined);
              setRequest({ bookId, origin: "local" });
              setScene("reader");
            }} />
            <SourceConfigDialog open={sourceOpen} currentName={hongguoName} onOpenChange={setSourceOpen} beforeWrite={flushBeforeShelfMutation} onSaved={async () => { setShelfNotice(undefined); await loadShelf(false); }} />
            <ApplicationManagement open={managementOpen} onOpenChange={setManagementOpen} directory={settings.export_directory} defaultDirectory={downloadState.default_download_dir} beforeWrite={flushBeforeShelfMutation} onDirectorySaved={(directory) => setSettings((current) => ({ ...current, export_directory: directory }))} onBackup={() => { setManagementOpen(false); setBackupOpen(true); }} onClear={() => { setManagementOpen(false); void clearCache(); }} />
            <BackupRestoreDialog open={backupOpen} defaultPath={defaultBackupPath} onOpenChange={setBackupOpen} beforeWrite={flushBeforeShelfMutation} onRestored={async () => {
              setShelfNotice(undefined);
              setRequest(undefined);
              setResult(undefined);
              setFindOpen(false);
              setFindTarget(undefined);
              const rev = bumpDownloadPoll();
              void readDownloadTaskState().then((snap) => { if (downloadPollRevision.current === rev) setDownloadState(snap); }).catch(() => {});
              await loadShelf(true);
            }} />
            <RemovalConfirmDialog candidate={removeCandidate} books={books} onCancel={() => setRemoveCandidate(undefined)} beforeWrite={flushBeforeShelfMutation} onRemoved={async (removedId) => {
              setShelfNotice(undefined);
              const wasActiveUnpinned = Boolean(request && !books.find((b) => b.id === request.bookId)?.pinned);
              setRemoveCandidate(undefined);
              const rev = bumpDownloadPoll();
              void readDownloadTaskState().then((snap) => { if (downloadPollRevision.current === rev) setDownloadState(snap); }).catch(() => {});
              const nextBooks = await loadShelf(false);
              if (request && (removedId === request.bookId || (removedId === "" && (nextBooks ? !nextBooks.some((b) => b.id === request.bookId) : wasActiveUnpinned)))) {
                setRequest(undefined);
                setResult(undefined);
                setFindOpen(false);
                setFindTarget(undefined);
              }
            }} />
          </section>
        ) : null}
        <HongguoDiscover active={scene === "discover"} writable={writable} sourceName={hongguoName} libraryError={shelfState.error} shelfBooks={books} beforeWrite={flushBeforeShelfMutation} onOpenCollection={() => setScene("collection")} onShelfChanged={async () => { await loadShelf(false); }}
          onRead={(bookId, chapterId) => { setShelfNotice(undefined); setFindTarget(undefined); setRequest({ bookId, origin: "hongguo", chapterId }); setScene("reader"); }} />
      </main>
      {reading && summaryOpen ? (
        <ChapterSummaryPanel
          bookId={chapter.book_id}
          chapterId={chapter.chapter_id}
          chapterIndex={Math.max(0, currentCatalogIndex)}
          chapterTitle={currentChapterTitle}
          origin={chapter.origin ?? request?.origin ?? "local"}
          previousChapterId={currentCatalogIndex > 0 ? chapter.catalog[currentCatalogIndex - 1]?.id : undefined}
          nextChapterId={currentCatalogIndex >= 0 && currentCatalogIndex + 1 < chapter.catalog.length ? chapter.catalog[currentCatalogIndex + 1]?.id : undefined}
          refreshSignal={summaryRefreshSignal}
          primaryActionRef={summaryPrimaryAction}
          onOpenSettings={() => setOpenAiSettingsSignal((v) => v + 1)}
          onOpenCatalog={() => setCatalogOpen(true)}
          onSelectChapter={(targetId) => {
            if (isTauri()) void chapterSummaryCancel().catch(() => {});
            void selectChapter(targetId);
          }}
          onClose={() => {
            setSummaryOpen(false);
            requestAnimationFrame(() => summaryButton.current?.focus());
          }}
        />
      ) : null}
      </div>
      {(!focusedReader || saveState.error) && <footer className="status"><span>栖读 · 私人的阅读时光</span>
        {saveState.error ? <span role="alert" className="save-error" title={saveState.error}>保存失败，更改尚未落盘 <button onClick={() => { flushSettings(); void saves.retry().catch(() => {}); }}>重试</button></span>
          : <span role="status">{writable ? saveState.pending ? "正在保存…" : "已连接书库 · 更改自动保存" : "未连接书库 · 设置仅当前会话"}</span>}
      </footer>}
    </div>
  );
}

function Shelf({
  books,
  groups,
  hongguoName,
  writable,
  onOpen,
  onCheck,
  onPin,
  onMoveGroup,
  onRemove,
  checking,
}: {
  books: ShelfBook[];
  groups: string[];
  hongguoName: string;
  writable: boolean;
  onOpen: (book: ShelfBook) => void;
  onCheck: (book: ShelfBook) => void;
  onPin: (book: ShelfBook, pinned: boolean) => void;
  onMoveGroup: (book: ShelfBook, group: string | null) => void;
  onRemove: (book: ShelfBook) => void;
  checking: boolean;
}) {
  if (!books.length) return <p>没有符合条件的书籍。</p>;
  return <ul className="shelf-books">{books.map((book) => (
    <li key={book.id}>
      <BookCover bookId={book.id} title={book.title} coverUrl={book.cover_url} />
      <div>
        <h2>{book.title}</h2>
        <p>{[book.origin === "hongguo" ? hongguoName : "本地", book.author, formatWordCount(book.words), book.group, book.position?.chapter_title].filter(Boolean).join(" · ")}</p>
        {!!book.unread_updates?.length && <strong>新增 {book.unread_updates.length} 章未读</strong>}
        {writable && (
          <div className="shelf-card-actions">
            <label className="shelf-pin-toggle">
              <input type="checkbox" checked={book.pinned} aria-label={`收藏《${book.title}》到书架`} onChange={(event) => onPin(book, event.target.checked)} />
              收藏到书架
            </label>
            <select aria-label={`《${book.title}》分组`} value={book.group ?? ""} onChange={(event) => onMoveGroup(book, event.target.value || null)}>
              <option value="">未分组</option>
              {groups.map((name) => <option key={name} value={name}>{name}</option>)}
            </select>
            {book.origin === "hongguo" && <Button variant="ghost" disabled={checking} aria-label={`检查《${book.title}》更新`} onClick={() => onCheck(book)}>检查更新</Button>}
            <Button variant="ghost" aria-label={`移除《${book.title}》…`} onClick={() => onRemove(book)}>移除…</Button>
          </div>
        )}
      </div>
      <Button aria-label={`${book.position ? "继续阅读" : "开始阅读"}《${book.title}》`} onClick={() => onOpen(book)}>{book.position ? "继续阅读" : "开始阅读"}</Button>
    </li>
  ))}</ul>;
}
