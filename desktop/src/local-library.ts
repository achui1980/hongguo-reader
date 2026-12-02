import { invoke, isTauri } from "@tauri-apps/api/core";

export type Position = {
  item_id: string;
  chapter_title: string;
  scroll: number;
  text_anchor: [number, number] | null;
};

export type BookSource = "local" | "hongguo";

export type ShelfBook = {
  unread_updates?: string[];
  cover_url?: string;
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
  night: boolean;
  preload: boolean;
  auto_next_chapter: boolean;
  shelf_sort: number;
};

export type LocalChapter = {
  book_id: string;
  book_title: string;
  chapter_id: string;
  chapter_text: string;
  catalog: { id: string; title: string }[];
  position: Position | null;
  origin?: BookSource;
};

export const defaultReadingSettings: ReadingSettings = {
  font_size: 21,
  line_height: 1.8,
  text_width: 720,
  paragraph_gap: 12,
  night: false,
  preload: true,
  auto_next_chapter: true,
  shelf_sort: 0,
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
  const { font_size, line_height, text_width, paragraph_gap, night, preload, auto_next_chapter, shelf_sort } = settings;
  return invoke<void>("save_reading_settings", { settings: { font_size, line_height, text_width, paragraph_gap, night, preload, auto_next_chapter, shelf_sort } });
}

export function readChapter(bookId: string, chapterId?: string) {
  return invoke<LocalChapter>("local_chapter", { bookId, chapterId });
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
