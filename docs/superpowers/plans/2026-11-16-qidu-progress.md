# Execution ledger — plan: 2026-11-16-qidu-bookstore.md

- Ruling: work directly on main, as explicitly requested by the user; preserve earlier uncommitted runtime repairs. No commits or subagents requested.
- Pre-flight: Task 1 query/page types feed Task 2 worker events and Task 3 app state; Task 4 exercises those same public worker commands. Keep one shared definition in bookstore.rs.
- Visual authority: approved HTML mockup; network authority: category-pagination-contract.md. Only categories 7/6 and verified filter values ship.
- Task 1: complete — wire-model, cursor/deduplication and URL contract tests: `cargo test --test bookstore`, 3 passed.
- Task 2: complete — worker browse dispatch/retry preserves the server cursor; `cargo test browse_dispatch`, 1 passed.
- Task 3: state regression GREEN — stale browse results rejected and loaded list/filter/cursor retained on return. Full current suite: 105 passed, 4 ignored.
- Task 3: complete — native store/detail/reader views; first-frame browse, minimum-window synthetic rendering and virtualized large-chapter tests pass. No speculative full-library navigation added.
- Task 4: live acceptance passed — `bookstore_two_pages_to_decrypted_chapter`, 1 passed: two category pages with no duplicate IDs, selected book detail/catalog and nonempty decrypted first chapter. Used the original identity with isolated signer state; no plaintext logged.
- Final review: author self-review; checked cursor typing/advancement, media-type guard, generation cancellation, retry routing and retained browse state. No subagent review requested. Remote cover artwork remains a typographic placeholder; persistent shelf/search/progress are outside this approved slice.
- Verification: `cargo fmt && cargo test && cargo build && git diff --check` passed: 106 passed, 5 ignored (opt-in live tests). Native window interaction is not claimed by the headless rendering and worker acceptance tests.
