# 书城分类与字数 Implementation Plan

> **For agentic workers:** Execute inline, task by task, with test-first changes and verification. Preserve pre-existing workspace changes; do not make commits containing them.

**Goal:** Display server-provided subcategories and show available word counts in online lists, details and the shelf.

**Architecture:** Extend the existing query/page contract to carry subcategory identity and options, retaining generation-bound pagination. Carry detail word count through the worker and persist valid online metadata without overwriting existing valid counts; render a shared formatter in all three views.

**Tech Stack:** Rust, serde, Tauri, React, TypeScript, Node tests.

**Spec:** `docs/superpowers/specs/2026-12-18-category-word-count-design.md`

## Global Constraints

- Preserve existing user changes and legacy library fields; do not commit unrelated work.
- The aggregate category is local and is not a global all-novels feed; do not change rankings or perform further API research.
- Do not issue per-listing detail requests or fabricate counts for local imports.
- Avoid changing dependencies; run Rust and desktop tests/build, and do not claim new live verification.

---

### Task 1: Query-bound server subcategories

**Files:** `src/bookstore.rs`, `src/api.rs`, `src/worker.rs`, `src/app.rs`, `src/app_tests.rs`, `tests/bookstore.rs`, `tests/runtime_live.rs`, `desktop/src-tauri/src/online_discovery.rs`, `desktop/src/online-library.ts`, `desktop/src/HongguoBrowse.tsx`, `desktop/tests/browser/persistence.test.mjs`.

**Interfaces:** `BrowseQuery.sub_category_id: u64` (zero means no filter); `BrowsePage.sub_categories: Vec<SubCategory>`; `SubCategory { id: u64, label: String }`; desktop query and page use matching snake-case fields.

- [ ] Add failing parser, URL, invalid aggregate filter and stale-pagination tests in `tests/bookstore.rs`: verify that category 16 / subcategory 538 sends `sub_category_id=538`, missing or malformed rule yields an empty option list, and a response for subcategory 538 cannot be applied after selecting 1079.
- [ ] Run `rtk cargo test --test bookstore`; confirm the new assertions fail before implementation.
- [ ] Extend the query, URL, robust optional rule parser, pagination validation and aggregate-page constructors. Preserve server option order and prevent invalid IDs or labels from failing the book page. Ensure aggregate queries reject a nonzero subcategory.
- [ ] Extend desktop transport, clear the child selection on parent change, reset offset for every filter change, and apply options only to the matching current generation. Keep existing progress and retry behavior.
- [ ] Add a browser test selecting category 16 then 538, confirming next-page requests retain 538 and a late previous-category result cannot replace the options. Run `rtk cargo test --test bookstore`, `rtk cargo test` in `desktop/src-tauri`, and `rtk npm run test:browser` in `desktop`.

### Task 2: Detail and persisted word counts

**Files:** `src/worker.rs`, `src/model.rs`, `src/library.rs`, `src/app.rs`, `src/app_tests.rs`, `tests/runtime_live.rs`, `desktop/src-tauri/src/online_reader.rs`, `desktop/src-tauri/src/local_reader.rs`, `desktop/src/local-library.ts`, `desktop/src/online-library.ts` and related tests.

**Interfaces:** `WorkerEvent::BookLoaded` carries `word_number: Option<String>`; persisted online metadata and `OnlineBookView` and `ShelfBook` expose an optional word count, independently of a listing card.

- [ ] Add failing worker and persistence tests for detail `320000`, detail-without-listing, fallback to stored valid count, invalid or missing fresh value not overwriting a valid stored value, old books without the field, and preservation of unknown JSON fields.
- [ ] Run the affected tests to confirm failures. Carry the optional detail value through live fetch, worker result and desktop view, while handling older cached catalogs without inventing a count. Update test fakes and callers consistently.
- [ ] On save choose the first valid nonnegative integer among detail, fresh listing and stored count; preserve existing fields and values on invalid inputs. Local imports have no online count.
- [ ] Run root and desktop Rust tests to verify worker, offline-cache and serialization compatibility.

### Task 3: Shared presentation and end-to-end verification

**Files:** `desktop/src/word-count.ts`, `desktop/tests/word-count.test.ts`, `desktop/src/DiscoverBookCard.tsx`, `desktop/src/HongguoDiscover.tsx`, `desktop/src/app.tsx`, `desktop/tests/browser/persistence.test.mjs`.

**Interfaces:** `formatWordCount(value: string | null | undefined): string`, returning `字数暂无`, `N 字`, or `N 万字`.

- [ ] Write `desktop/tests/word-count.test.ts` cases for `320000 -> 32 万字`, zero, small counts, invalid strings, negatives, decimals and missing values; run `rtk npm test` in `desktop` and confirm failure.
- [ ] Implement the formatter using digit-only strings and safe numeric handling, then render it in list cards, detail even without a card, and saved shelf cards. No additional requests.
- [ ] Add browser assertions for all three surfaces and no-count fallback. Run `rtk npm test`, `rtk npm run test:browser`, and `rtk npm run build` in `desktop`; run `rtk cargo test` at the repository root and in `desktop/src-tauri`.
- [ ] Review `rtk git diff` and report precisely what passed or failed, including any pre-existing blockers. Do not claim live service testing.
