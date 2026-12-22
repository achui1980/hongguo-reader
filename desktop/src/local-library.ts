import { invoke, isTauri } from "@tauri-apps/api/core";

export type Position = {
  item_id: string;
  chapter_title: string;
  scroll: number;
  text_anchor: [number, number] | null;
};

export type BookSource = "local" | "hongguo";
export type BookOrigin = BookSource;

export type ShelfBook = {
  unread_updates?: string[];
  cover_url?: string;
  words?: string | null;
  id: string;
  title: string;
  author: string;
  pinned: boolean;
  group?: string;
  position: Position | null;
  origin?: BookSource;
};

export type ReadingSettings = {
  font_size: number;
  line_height: number;
  text_width: number;
  paragraph_gap: number;
  reading_theme: "paper" | "green" | "sepia";
  reading_font: "serif" | "sans" | "kai";
  reading_align: "left" | "justify";
  reading_indent: boolean;
  reading_brightness: number;
  export_directory: string;
  night: boolean;
  preload: boolean;
  auto_next_chapter: boolean;
  auto_scroll_speed: number;
  shelf_sort: number;
  read_aloud_voice: string;
  read_aloud_speed: number;
  prevent_sleep: boolean;
  read_aloud_follow: boolean;
};

export type LocalChapter = {
  book_id: string;
  book_title: string;
  chapter_id: string;
  chapter_text: string;
  is_read: boolean;
  catalog: { id: string; title: string }[];
  position: Position | null;
  origin?: BookSource;
};

export type AiConfigInput = { base_url: string; model: string; api_key: string };
export type AiSettingsPayload = AiConfigInput & {
  configured: boolean;
  endpoint: string | null;
  notice: string | null;
};
export type HeatmapChapter = {
  id: string;
  title: string;
  is_read: boolean;
  status: "unread" | "pending" | "missing" | "rated" | "failed" | "too_long";
  score: number | null;
};
export type HeatmapSnapshot = {
  book_id: string;
  configured: boolean;
  endpoint: string | null;
  running: boolean;
  completed: number;
  skipped: number;
  failed: number;
  notice: string | null;
  chapters: HeatmapChapter[];
};
export type ChapterPacing = "climax" | "plot" | "setup" | "filler";
export type CharacterBeat = {
  name: string;
  action: string;
};
export type ChapterSummaryData = {
  pacing: ChapterPacing;
  headline: string;
  events: string[];
  characters: CharacterBeat[];
};
export type ChapterSummaryStatus =
  | "unconfigured"
  | "ready"
  | "running"
  | "missing"
  | "too_long"
  | "failed";
export type ChapterSummarySnapshot = {
  book_id: string;
  chapter_id: string;
  chapter_title: string;
  configured: boolean;
  endpoint?: string | null;
  running: boolean;
  status: ChapterSummaryStatus;
  notice?: string | null;
  summary?: ChapterSummaryData | null;
};

export const defaultReadingSettings: ReadingSettings = {
  font_size: 21,
  line_height: 1.8,
  text_width: 720,
  paragraph_gap: 12,
  reading_theme: "paper",
  reading_font: "serif",
  reading_align: "left",
  reading_indent: false,
  reading_brightness: 100,
  export_directory: "",
  night: false,
  preload: true,
  auto_next_chapter: true,
  auto_scroll_speed: 30,
  shelf_sort: 0,
  read_aloud_voice: "xiaoxiao",
  read_aloud_speed: 1,
  prevent_sleep: false,
  read_aloud_follow: true,
};

export type ShelfReply = {
  books: ShelfBook[];
  groups?: string[];
  hongguo_name?: string;
  default_backup_path?: string;
  settings: ReadingSettings;
  writable: boolean;
};

export async function readShelf(): Promise<ShelfReply> {
  if (!isTauri()) return { books: [], groups: [], hongguo_name: "红果", default_backup_path: "", settings: defaultReadingSettings, writable: false };
  return invoke<ShelfReply>("local_shelf");
}

export function savePosition(bookId: string, position: Position) {
  return invoke<void>("save_local_position", { bookId, position });
}

export function saveSettings(settings: ReadingSettings) {
  // Shelf responses also include legacy preferences: send only this command's contract.
  const { font_size, line_height, text_width, paragraph_gap, reading_theme, reading_font, reading_align, reading_indent, reading_brightness, night, preload, auto_next_chapter, auto_scroll_speed, shelf_sort, read_aloud_voice, read_aloud_speed, prevent_sleep, read_aloud_follow } = settings;
  return invoke<void>("save_reading_settings", { settings: { font_size, line_height, text_width, paragraph_gap, reading_theme, reading_font, reading_align, reading_indent, reading_brightness, night, preload, auto_next_chapter, auto_scroll_speed, shelf_sort, read_aloud_voice, read_aloud_speed, prevent_sleep, read_aloud_follow } });
}

export function readingStorageUsage() {
  return invoke<{ cache_bytes: number; offline_bytes: number }>("reading_storage_usage");
}

export function setExportDirectory(directory: string) {
  return invoke<string>("set_export_directory", { directory });
}

export function readChapter(bookId: string, chapterId?: string) {
  return invoke<LocalChapter>("local_chapter", { bookId, chapterId });
}

export function setChapterRead(bookId: string, chapterId: string, read: boolean) {
  return invoke<boolean>("set_chapter_read", { bookId, chapterId, read });
}
export function getAiSettings() {
  return invoke<AiSettingsPayload>("ai_settings_get");
}
export function saveAiSettings(config: AiConfigInput) {
  return invoke<AiSettingsPayload>("ai_settings_save", { config });
}
export function probeAiSettings(config: AiConfigInput) {
  return invoke<string>("ai_settings_probe", { config });
}
export function getHeatmapState(bookId: string, origin?: BookSource) {
  return invoke<HeatmapSnapshot>("heatmap_state", { bookId, origin });
}
export function startHeatmap(bookId: string, origin?: BookSource) {
  return invoke<HeatmapSnapshot>("heatmap_start", { bookId, origin });
}
export function cancelHeatmap() {
  return invoke<HeatmapSnapshot>("heatmap_cancel");
}
export function shutdownHeatmap() {
  return invoke<void>("heatmap_shutdown");
}
export function chapterSummaryState(bookId: string, chapterId: string, origin?: BookOrigin) {
  return invoke<ChapterSummarySnapshot>("chapter_summary_state", { bookId, chapterId, origin });
}
export function chapterSummaryStart(bookId: string, chapterId: string, origin: BookOrigin | undefined, force = false) {
  return invoke<ChapterSummarySnapshot>("chapter_summary_start", { bookId, chapterId, origin, force });
}
export function chapterSummaryCancel() {
  return invoke<ChapterSummarySnapshot | null>("chapter_summary_cancel");
}

export function readBookmarks(bookId: string) {
  return invoke<Position[]>("local_bookmarks", { bookId });
}

export function editBookmark(bookId: string, position: Position, remove: boolean) {
  return invoke<Position[]>("edit_local_bookmark", { bookId, position, remove });
}

export type FindHit = { chapter_id: string; chapter_title: string; start: number; end: number; excerpt: string };
export type FindReport = { total: number; scanned: number; hits: FindHit[]; truncated: boolean };
export function findInBook(bookId: string, query: string) {
  return invoke<FindReport>("local_find", { bookId, query });
}
export function cancelBookFind() {
  return invoke<void>("cancel_local_find");
}

export type PrepareImportReply =
  | { state: "cancelled" }
  | { state: "ready"; ticket: number; title: string; author: string; chapters: number; format: string };

export function setShelfPin(bookId: string, pinned: boolean) {
  return invoke<boolean>("shelf_pin_book", { bookId, pinned });
}
export function removeShelfBook(bookId: string) {
  return invoke<void>("shelf_remove_book", { bookId });
}
export function clearUnpinnedShelfBooks() {
  return invoke<void>("shelf_clear_unpinned");
}
export function createShelfGroup(name: string) {
  return invoke<string[]>("shelf_create_group", { name });
}
export function renameShelfGroup(old: string, name: string) {
  return invoke<string[]>("shelf_rename_group", { old, name });
}
export function deleteShelfGroup(name: string) {
  return invoke<string[]>("shelf_delete_group", { name });
}
export function moveShelfBookGroup(bookId: string, group: string | null) {
  return invoke<void>("shelf_move_book_group", { bookId, group });
}
export function prepareLocalImport(request: { pick_file?: boolean; path?: string; url?: string }) {
  return invoke<PrepareImportReply>("prepare_local_import", { request });
}
export function commitLocalImport(ticket: number, title: string) {
  return invoke<{ book_id: string; title: string }>("commit_local_import", { ticket, title });
}
export function cancelLocalImport() {
  return invoke<void>("cancel_local_import");
}
export function prepareSourceConfig(url: string) {
  return invoke<string>("prepare_source_config", { url });
}
export function saveSourceName(name: string) {
  return invoke<string>("save_source_name", { name });
}
export function exportLibraryBackup(path: string) {
  return invoke<void>("export_library_backup", { path });
}
export function restoreLibraryBackup(path: string) {
  return invoke<void>("restore_library_backup", { path });
}

export type ReadAloudStatus = "idle" | "loading" | "playing" | "paused";
export type SleepTimerMode = "off" | "minutes15" | "minutes30" | "chapter_end";
export type VoiceOption = { id: string; label: string };
export type ReadAloudOptions = { supported: boolean; voices: VoiceOption[] };
export type SpokenRange = { start: number; end: number };
export type ReadAloudSnapshot = {
  supported: boolean;
  status: ReadAloudStatus;
  book_id?: string;
  chapter_id?: string;
  active_range?: SpokenRange;
  sleep_timer: SleepTimerMode;
  sleep_remaining_secs?: number;
  error?: string;
};

export async function readAloudOptions(): Promise<ReadAloudOptions> {
  if (!isTauri()) return { supported: false, voices: [] };
  return invoke<ReadAloudOptions>("read_aloud_options");
}
export function readAloudState() {
  return invoke<ReadAloudSnapshot>("read_aloud_state");
}
export function startReadAloud(request: { book_id: string; chapter_id: string; origin?: BookSource; anchor: number; voice?: string }) {
  return invoke<ReadAloudSnapshot>("read_aloud_start", { request });
}
export function toggleReadAloudPause() {
  return invoke<ReadAloudSnapshot>("read_aloud_toggle_pause");
}
export function setReadAloudVoice(voice: string) {
  return invoke<ReadAloudSnapshot>("read_aloud_set_voice", { voice });
}
export function setReadAloudSpeed(speed: number) {
  return invoke<ReadAloudSnapshot>("read_aloud_set_speed", { speed });
}
export function setReadAloudSleepTimer(timer: SleepTimerMode) {
  return invoke<ReadAloudSnapshot>("read_aloud_set_sleep_timer", { timer });
}
export function stopReadAloud() {
  return invoke<ReadAloudSnapshot>("read_aloud_stop");
}

export type DownloadTaskKind = "chapter_audio" | "book_text" | "book_audio" | "txt_export";
export type DownloadRetryRequest =
  | { kind: "book_text"; book_id: string; origin?: BookSource }
  | { kind: "txt_export"; request: { book_id: string; chapter_id: string | null; origin?: BookSource; path: string } }
  | { kind: "chapter_audio"; request: { book_id: string; chapter_id: string; origin?: BookSource; path: string; voice?: string } }
  | { kind: "book_audio"; request: { book_id: string; origin?: BookSource; folder: string; voice?: string } };
export type DownloadStatus = "idle" | "running" | "finished" | "failed" | "cancelled";

export type DownloadSnapshot = {
  supported_audio: boolean;
  default_download_dir: string;
  status: DownloadStatus;
  kind?: DownloadTaskKind;
  book_id?: string;
  book_title?: string;
  chapter_id?: string;
  chapter_title?: string;
  voice?: string;
  done: number;
  total: number;
  unit: string;
  cancelling: boolean;
  output_path?: string;
  message?: string;
  error?: string;
};

export { suggestedChapterMp3Path, suggestedTxtPath } from "./download-path";

export async function readDownloadTaskState(): Promise<DownloadSnapshot> {
  if (!isTauri()) {
    return {
      supported_audio: false,
      default_download_dir: "",
      status: "idle",
      done: 0,
      total: 0,
      unit: "章",
      cancelling: false,
    };
  }
  return invoke<DownloadSnapshot>("download_task_state");
}

export function downloadOfflineChapter(request: {
  book_id: string;
  chapter_id: string;
  origin?: BookSource;
}) {
  return invoke<string>("download_offline_chapter", { request });
}

export function startChapterAudioExport(request: {
  book_id: string;
  chapter_id: string;
  origin?: BookSource;
  path: string;
  voice?: string;
}) {
  return invoke<DownloadSnapshot>("start_chapter_audio_export", { request });
}

export function startBookTextDownload(request: {
  book_id: string;
  origin?: BookSource;
}) {
  return invoke<DownloadSnapshot>("start_book_text_download", { request });
}

export function startTxtExport(request: {
  book_id: string;
  chapter_id: string | null;
  origin?: BookSource;
  path: string;
}) {
  return invoke<DownloadSnapshot>("start_txt_export", { request });
}

export function startBookAudioExport(request: {
  book_id: string;
  origin?: BookSource;
  folder: string;
  voice?: string;
}) {
  return invoke<DownloadSnapshot>("start_book_audio_export", { request });
}

export function cancelDownloadTask() {
  return invoke<DownloadSnapshot>("download_task_cancel");
}

export function dismissDownloadTask() {
  return invoke<DownloadSnapshot>("download_task_dismiss");
}

export function shutdownDownloadTask() {
  return invoke<DownloadSnapshot>("download_task_shutdown");
}

export function pickAudioExportFile(defaultName?: string) {
  return invoke<string | null>("pick_audio_export_file", { defaultName });
}

export function pickAudioExportFolder() {
  return invoke<string | null>("pick_audio_export_folder");
}

export function pickTxtExportFile(defaultName?: string) {
  return invoke<string | null>("pick_txt_export_file", { defaultName });
}

export type ObserveReaderRequest = {
  visible: boolean;
  focused: boolean;
  book_id?: string;
  book_title?: string;
  chapter_id?: string;
  human_scroll?: boolean;
};

export type WeeklyDayReport = {
  weekday: string;
  date: string;
  date_mm_dd: string;
  reading_ms: number;
  listening_ms: number;
  total_ms: number;
  total_label: string;
};

export type WeeklyBookReport = {
  book_id: string;
  title: string;
  reading_ms: number;
  listening_ms: number;
  total_ms: number;
  total_label: string;
};

export type WeeklyReportPayload = {
  previous_week: boolean;
  start_date: string;
  end_date: string;
  active_days: number;
  reading_ms: number;
  listening_ms: number;
  total_ms: number;
  reading_label: string;
  listening_label: string;
  total_label: string;
  days: WeeklyDayReport[];
  books: WeeklyBookReport[];
};

export function observeReaderActivity(request: ObserveReaderRequest) {
  return invoke<void>("observe_reader_activity", { request });
}

export function flushReadingStats() {
  return invoke<void>("reading_stats_flush");
}

export type PowerSnapshot = { supported: boolean; active: boolean };
export async function readPowerState(): Promise<PowerSnapshot> {
  if (!isTauri()) return { supported: false, active: false };
  return invoke<PowerSnapshot>("power_state");
}
export function setPowerActive(active: boolean) {
  return invoke<PowerSnapshot>("power_set_active", { active });
}

export function readWeeklyReport(previousWeek = false) {
  return invoke<WeeklyReportPayload>("reading_weekly_report", { previousWeek });
}
