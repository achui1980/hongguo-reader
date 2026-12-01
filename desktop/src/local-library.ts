import { invoke, isTauri } from "@tauri-apps/api/core";

type Position = {
  item_id: string;
  chapter_title: string;
  scroll: number;
  text_anchor: [number, number] | null;
};

export type ShelfBook = {
  id: string;
  title: string;
  author: string;
  pinned: boolean;
  position: Position | null;
};

export type ReadingSettings = {
  font_size: number;
  line_height: number;
  text_width: number;
  paragraph_gap: number;
  night: boolean;
};

export type LocalChapter = {
  book_id: string;
  book_title: string;
  chapter_id: string;
  chapter_text: string;
  catalog: { id: string; title: string }[];
  position: Position | null;
};

export const defaultReadingSettings: ReadingSettings = {
  font_size: 21,
  line_height: 1.8,
  text_width: 720,
  paragraph_gap: 12,
  night: false,
};

export async function readShelf() {
  if (!isTauri()) return { books: [], settings: defaultReadingSettings };
  return invoke<{ books: ShelfBook[]; settings: ReadingSettings }>("local_shelf");
}

export function readChapter(bookId: string, chapterId?: string) {
  return invoke<LocalChapter>("local_chapter", { bookId, chapterId });
}
