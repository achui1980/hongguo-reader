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
};

export async function readShelf() {
  if (!isTauri()) return { books: [], settings: defaultReadingSettings, writable: false };
  return invoke<{ books: ShelfBook[]; settings: ReadingSettings; writable: boolean }>("local_shelf");
}

export function savePosition(bookId: string, position: Position) {
  return invoke<void>("save_local_position", { bookId, position });
}

export function saveSettings(settings: ReadingSettings) {
  // Shelf responses also include legacy preferences: send only this command's contract.
  const { font_size, line_height, text_width, paragraph_gap, night, preload, auto_next_chapter } = settings;
  return invoke<void>("save_reading_settings", { settings: { font_size, line_height, text_width, paragraph_gap, night, preload, auto_next_chapter } });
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
