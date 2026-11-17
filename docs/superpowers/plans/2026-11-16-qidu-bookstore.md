# 栖读书城 Implementation Plan

> **For agentic workers:** Use executing-plans to implement this plan task-by-task in the current session.

**Goal:** Deliver the approved native category → more books → details → plaintext reading loop in the 栖读 visual language.

**Architecture:** Keep the existing serialized worker, identity store, signer and decoder. Add a focused bookstore module for wire parsing, validated queries and accumulated browsing state. Keep rendering in a separate app view module; preserve generation gating and the existing public reader actions.

**Tech Stack:** Rust, eframe/egui 0.37.0, existing reqwest/serde stack; no new dependencies.

**Spec:** Approved chat scope (2026-11-16) and `docs/evidence/category-pagination-contract.md`; visual reference `docs/reader-mockup.html`.

## Global Constraints

- First categories: landing 7 玄幻 and 6 奇幻; do not reuse legacy IDs or imply an exhaustive catalog.
- Support 综合/热门 and 全部/完结 using verified server values; page size 8, follow returned offset and has_more.
- Preserve loaded cards, filters and scroll when returning from reading. Reset pagination on filter changes.
- Existing runtime assets/identity/wrapping key remain private, outside git. No new device registration during acceptance.
- No commits unless requested. Preserve existing workspace changes; execute inline without subagents.
- Cover failures, empty results, stale responses, invalid cursors and duplicate book IDs with synthetic tests. Never log chapter text or security values.

## Task 1 — Bookstore contract and browsing state

**Files:** create `src/bookstore.rs`, expose in `src/lib.rs`; add endpoint in `src/api.rs`.

**Interfaces:** `BrowseQuery { category_id: u64, completed: bool, hot: bool, offset: u64 }`; `ListingBook { book: Book, description: String, word_number: String, status: String }`; `BrowsePage { books: Vec<ListingBook>, offset: u64, has_more: bool }`; `BrowseState` owns current query, accumulated books and pagination.

- [ ] Add failing parser/query/state tests using synthetic envelope data: string metadata, boolean has_more, numeric offset, positive IDs; mismatched media, non-progressing cursor, duplicate IDs and stale queries must be rejected or handled explicitly.
- [ ] Run `rtk cargo test bookstore` and observe failure before implementation.
- [ ] Implement serde wire conversion and query validation; append unique IDs, advance only on successful responses, retain previous pages on failure.
- [ ] Construct landing URL through EndpointBuilder's existing common parameters and tested business parameters. Verify exact query values synthetically.

## Task 2 — Serialized worker integration

**Files:** modify `src/worker.rs`, `tests/runtime_live.rs`.

**Interfaces:** `WorkerCommand::Browse { query: BrowseQuery }`, `WorkerEvent::BrowseLoaded { query: BrowseQuery, page: BrowsePage }`, `Stage::Browse`; Backend gets a browse operation using existing Session and ApiClient.

- [ ] Add a failing worker test for browse dispatch and retry, including stale-generation suppression.
- [ ] Implement browse using `ApiClient::get_json` and the same session/identity check as details. Validate page cursor against query before publishing.
- [ ] Allow browse retry targets without altering chapter selection. Keep fixed sanitized diagnostics.
- [ ] Run existing worker and parser tests.

## Task 3 — Native 栖读 experience

**Files:** modify `src/app.rs`, create `src/app_view.rs`, modify `src/main.rs`, extend `src/app_tests.rs`.

**Interfaces:** ReaderApp owns BrowseState and `Screen` (Store/Details/Reader); view methods call existing load_book/select_chapter and new browse actions. Selected listing retains description while existing BookLoaded supplies authoritative title/catalog.

- [ ] Add failing state tests for filter reset, append/retry, stale browse rejection, list → details → reader → store retention.
- [ ] Implement state transitions and matching pending-command checks. Keep manual book ID as an auxiliary entry.
- [ ] Render warm-paper/forest-green sidebar, responsive book cards with typographic covers, filter controls, load-more, details with synopsis/catalog, and centered reading body with adjustable font and theme. Use virtualized chapter/body rows.
- [ ] Load a local macOS Chinese font at window setup with fallback; no downloaded fonts required. First browse starts from the actual UI, not headless constructor side effects.
- [ ] Run app state tests and an egui synthetic layout pass at minimum and desktop widths; keep focus and error/retry controls usable.

## Task 4 — Acceptance and handoff

**Files:** extend `tests/runtime_live.rs`; update `docs/reader-runtime.md`.

- [ ] Exercise live Worker: first page → server-offset next page → select returned book → catalog → first plaintext chapter. Reuse old identity in isolated local state if App owns its signer lease. Assert content in memory only.
- [ ] Run `rtk cargo fmt --check`, `rtk cargo test`, `rtk cargo build`, `rtk git diff --check`.
- [ ] Document launch, visible feature scope and acceptance boundaries. Report tests and any runtime/UI verification limitations accurately.
