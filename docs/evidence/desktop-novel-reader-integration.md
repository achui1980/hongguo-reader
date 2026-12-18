# Desktop novel reader integration

## Status

The production chapter-loading branch now uses the pure Rust novel protocol and
the existing chapter decryptor. The changes are present in both the isolated
`rust-novel-protocol` worktree and `/Users/portz/soft/hongguo-reader-demo`, where
the current desktop frontend was built into a macOS application.

Real backend and desktop-command tests passed. Automated inspection of the
visible desktop window remains **unverified** because Orca Computer Use returns
an Accessibility permission error, even though its permission setup reports
both Accessibility and screenshots granted. An explicitly authorized restart
of only its helper did not resolve that inconsistency. No UI success is inferred
from the process being running or from backend tests.

## Integration boundary

- `src/worker.rs`: production `LiveBackend::load_chapter` delegates to
  `load_protocol_chapter`; test-origin fixtures retain the previous backend.
- `src/novel_protocol/client.rs`: `open_with_ca` accepts the existing runtime's
  explicit CA without changing process-wide environment variables or disabling
  certificate verification.
- `src/novel_protocol/reader.rs`: validates the matching key version, unwraps the
  registered key, decrypts and converts HTML using the existing `src/crypto.rs`
  functions. No replacement chapter decryption algorithm was introduced.
- The new protocol profile is a sibling of the existing runtime directory,
  named `<runtime-directory-name>-novel-protocol`; old identity and keys are not
  overwritten or mixed with the new profile's key binding.
- Only an explicit key-registration challenge triggers one guarded content-key
  registration followed by another chapter request. Other failures do not cause
  identity rotation or automatic POST retries.
- Book details and the complete existing catalog remain on the previous backend.
  This intentionally preserves catalog behavior rather than substituting the
  SDK's observed 500-entry response as though it were a complete directory.
- The existing Tauri online-reader commands, frontend, library, cache and reading
  position interfaces were not rewritten. The application's metadata/catalog
  backend still uses its existing Java signer; only chapter fetching is replaced.

## Real acceptance

1. `default_runtime_decrypts_first_chapter` passed after the integration. It
   obtained a real chapter and nonempty readable plaintext through the production
   worker. Chapter content was not logged.
2. The existing Tauri test
   `live_preview_searches_loads_reads_pins_and_resumes_in_copied_root` passed. It
   searched a real book, loaded its details/catalog/chapter, pinned it, persisted
   a reading position, reopened the preview bridge and resumed that chapter.
   Library and position writes were confined to a copied, isolated runtime.
3. The new ignored test `desktop_worker_switches_chapters_and_reopens` in
   `tests/novel_reader_live.rs` passed with an isolated runtime. It read two
   distinct real chapters, asserted nonempty and different plaintext, recreated
   the worker, selected the book again and freshly fetched the second chapter.
   It uses no disk chapter cache and does not log plaintext or identifiers.

The isolated live tests avoid competing with the running desktop application's
existing metadata signer lease and do not clear the user's identity, library or
cache. Creating a new worker requires selecting/loading a book before requesting
its chapter; the restart test follows this existing selection contract.

## Build and offline checks

Original desktop checkout:

```sh
rtk cargo test --locked
rtk cargo test --locked --manifest-path desktop/src-tauri/Cargo.toml
```

Desktop directory:

```sh
rtk npm test
rtk npm run build
rtk npm run tauri -- build --debug --bundles app
```

The final core suite reported **281 passed, 13 ignored**. The desktop Rust suite
reported **75 passed, 3 ignored**; frontend unit tests reported **13 passed**.
The frontend build and macOS debug application bundle build passed.

Application artifact:

```text
/Users/portz/soft/hongguo-reader-demo/desktop/src-tauri/target/debug/bundle/macos/栖读.app
```

The application was launched without replacing an installed copy in
`/Applications`. Opening a book and observing rendered text in its visible
window remains the manual UI acceptance step.

## Preservation and provenance

Before copying integration changes into the original checkout, `src/lib.rs` and
`src/worker.rs` were verified byte-for-byte against their original Git versions.
Only our new protocol, fixtures, tests and license files were added. Later syncs
verified the previous copied-file SHA-256 values before writing, so unexpected
edits would abort the sync. Existing user changes in the desktop/Tauri UI files
were preserved. No Git commit, merge, push or broad cleanup was performed.

The fixed SDK reference and Apache-2.0 attribution remain documented in
`third_party/openhongguo/PROVENANCE.md`. Development fixtures are synthetic;
production identities, cookies, keys and chapter content are not committed.
