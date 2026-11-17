# Reader completion implementation plan

**Goal:** Add the remaining local reading tools and deliberate, guarded bottom loading for both lists and chapters.
**Architecture:** Keep local metadata in Library, network work in Worker, and scroll intent in a reusable latch. Never persist chapter bodies. Preserve existing identities and runtime configuration.
**Spec:** User-approved remaining-feature list and both bottom-loading behaviors in the conversation.

## Constraints
- Work inline on main; no commits or subagents.
- Preserve existing user data; validate imports before replacing local state.
- Do not auto-retry failed loads or navigate on initial layout/restored position.
- Search results are heterogeneous: retain only validated novels, advance by raw response count, deduplicate results and stop non-progressing pagination.
- Apple distribution signing/notarization requires an external developer account; local builds remain ad-hoc signed.

## Execution
- [x] Local tools: versioned export/import, rolling automatic backups, bookmarks, bounded search history; tests for round trips and rejected imports.
- [x] Discovery: paginated search, history, shelf sorting, additional server-verified categories, list-bottom loading with intent and request guards.
- [x] Reading: find text, progress, focus/shortcuts, bookmarks and explicit automatic-next-chapter setting; initial/restored/error/end gates prevent unsolicited requests.
- [x] Distribution: original icon, About, release bundle, full regression and controlled real-interface checks.

## Verification
Run focused behavioral tests before and after each implementation; then cargo fmt, cargo test, release packaging and codesign verification. Keep real request responses and chapter text out of logs and files.

## Acceptance record
- Real Worker search pagination passed with mixed-media filtering and raw-entry cursor advancement.
- Real bookstore two-page, cover, detail/catalog and chapter-decryption acceptance passed; prose was not logged.
- Synthetic pointer/wheel tests cover list-bottom append and chapter-bottom advance, no initial auto-load, momentum rejection and single in-flight dispatch.
- Imports reject unrelated JSON and empty versioned payloads without replacing existing state; automatic backups can be restored.
- Release 0.3.0 bundle uses the generated Qidu icon and local ad-hoc signing. No Apple account signing or notarization was performed.
