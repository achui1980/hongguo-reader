import { invoke, Channel } from "@tauri-apps/api/core";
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
  words?: string;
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

export function clearOnlineCache() {
  return invoke<void>("clear_online_cache");
}

export type DiscoveryQuery = {
  category_id: number;
  sub_category_id: number;
  completed: boolean;
  hot: boolean;
  offset: number;
  book_status?: number | null;
  sort_by?: number | null;
  word_type?: number;
};

export function effectiveBookStatus(query: DiscoveryQuery): number {
  return query.book_status ?? (query.completed ? 0 : 2);
}

export function effectiveSortBy(query: DiscoveryQuery): number {
  return query.sort_by ?? (query.hot ? 24 : 0);
}

export function effectiveWordType(query: DiscoveryQuery): number {
  return query.word_type ?? 0;
}

export function sameDiscoveryFilter(a: DiscoveryQuery, b: DiscoveryQuery): boolean {
  return (
    a.category_id === b.category_id &&
    a.sub_category_id === b.sub_category_id &&
    effectiveBookStatus(a) === effectiveBookStatus(b) &&
    effectiveSortBy(a) === effectiveSortBy(b) &&
    effectiveWordType(a) === effectiveWordType(b)
  );
}

export type DiscoveryPage = { query: DiscoveryQuery; books: OnlineCard[]; next_offset: number; has_more: boolean; sub_categories: DiscoveryCategory[] };
export type DiscoveryProgress = { query: DiscoveryQuery; books: OnlineCard[]; completed: number; total: number };
export type DiscoveryCategory = { id: number; label: string };
export type TrendGroup = { title: string; entries: { keyword: string; heat: string }[] };

export function discoveryOptions() {
  return invoke<DiscoveryCategory[]>("online_discovery_options");
}
export async function browseOnlineBooks(query: DiscoveryQuery, progress?: (page: DiscoveryProgress) => void) {
  const onProgress = new Channel<DiscoveryProgress>();
  onProgress.onmessage = progress ?? (() => {});
  try { return await invoke<DiscoveryPage>("online_browse", { query, onProgress }); }
  finally {
    onProgress.onmessage = () => {};
    // Channel has no public dispose API. Its native end event normally unregisters
    // this callback, but pre-dispatch rejection has no Rust Channel to send one.
    const internals = (window as unknown as { __TAURI_INTERNALS__?: { unregisterCallback?: (id: number) => void } }).__TAURI_INTERNALS__;
    internals?.unregisterCallback?.(onProgress.id);
  }
}
export function readOnlineTrends() {
  return invoke<TrendGroup[]>("online_trends");
}
export type RankingKind =
  | "high_score"
  | "new_book"
  | "completed"
  | "chase"
  | "read"
  | "popular"
  | "recommend"
  | "dark_horse"
  | "hot_comment";
export const RANKING_OPTIONS: readonly { kind: RankingKind; label: string }[] = [
  { kind: "high_score", label: "高分榜" },
  { kind: "new_book", label: "新书榜" },
  { kind: "completed", label: "完本榜" },
  { kind: "chase", label: "追更榜" },
  { kind: "read", label: "阅读榜" },
  { kind: "popular", label: "人气榜" },
  { kind: "recommend", label: "推荐榜" },
  { kind: "dark_horse", label: "黑马榜" },
  { kind: "hot_comment", label: "热评榜" },
];
export type RankingQuery = { category_id: number; kind: RankingKind };
export type RankingView = { query: RankingQuery; title: string; description: string; total: number; books: OnlineCard[] };
export function readOnlineRankings(query: RankingQuery) {
  return invoke<RankingView>("online_rankings", { query });
}
