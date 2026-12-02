import { invoke } from "@tauri-apps/api/core";
import type { LocalChapter, Position } from "./local-library";

export type OnlineCard = {
  cover_url?: string;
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

export function checkOnlineUpdates(bookId: string) {
  return invoke<{ book_id: string; unread: number; unread_ids: string[]; baseline: boolean }>("check_online_updates", { bookId });
}

export type DiscoveryQuery = { category_id: number; completed: boolean; hot: boolean; offset: number };
export type DiscoveryPage = { query: DiscoveryQuery; books: OnlineCard[]; next_offset: number; has_more: boolean };
export type DiscoveryCategory = { id: number; label: string };
export type TrendGroup = { title: string; entries: { keyword: string; heat: string }[] };

export function discoveryOptions() {
  return invoke<DiscoveryCategory[]>("online_discovery_options");
}
export function browseOnlineBooks(query: DiscoveryQuery) {
  return invoke<DiscoveryPage>("online_browse", { query });
}
export function readOnlineTrends() {
  return invoke<TrendGroup[]>("online_trends");
}
export type RankingQuery = { category_id: number; kind: "high_score" | "new_book" };
export type RankingView = { query: RankingQuery; title: string; description: string; total: number; books: OnlineCard[] };
export function readOnlineRankings(query: RankingQuery) {
  return invoke<RankingView>("online_rankings", { query });
}
