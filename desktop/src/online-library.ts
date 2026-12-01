import { invoke } from "@tauri-apps/api/core";
import type { LocalChapter, Position } from "./local-library";

export type OnlineCard = {
  id: string;
  title: string;
  author: string;
  description: string;
  status: string;
  rating: string;
  category: string;
  words: string;
  reads: string;
};

export type OnlineSearchResponse = {
  query: string;
  books: OnlineCard[];
  next_offset: number;
  search_id: string;
  has_more: boolean;
};

export type OnlineBookView = {
  id: string;
  title: string;
  author: string;
  pinned: boolean;
  position: Position | null;
  catalog: { id: string; title: string }[];
  card: OnlineCard | null;
};

export function searchOnlineBooks(query: string, offset = 0, searchId = "") {
  return invoke<OnlineSearchResponse>("online_search", { query, offset, searchId });
}

export function readOnlineBook(bookId: string) {
  return invoke<OnlineBookView>("online_book", { bookId });
}

export function readOnlineChapter(bookId: string, chapterId?: string) {
  return invoke<LocalChapter>("online_chapter", { bookId, chapterId });
}

export function pinOnlineBook(bookId: string, pinned: boolean) {
  return invoke<boolean>("online_pin", { bookId, pinned });
}

export function saveOnlinePosition(bookId: string, position: Position) {
  return invoke<void>("save_online_position", { bookId, position });
}
