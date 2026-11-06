# Detail and catalog API contract evidence

## Verification status

Detail and catalog API contracts are **unverified**. No live request was made.
The chapter path `/reading/reader/full/v/` is previously verified, but does not
establish either of these endpoints.

| Endpoint | Method/path | Required query/body fields | Business code | Metadata/row fields | Pagination | Error shape |
|---|---|---|---|---|---|---|
| Book detail | Unknown | Unknown | Unknown | Title, author, and response field names unknown | Unknown | Unknown |
| Book catalog | Unknown | Unknown | Unknown | Chapter row fields and item ID field unknown | Unknown | Unknown |

No fallback endpoint, query key, response key, or error schema is asserted.

## Probe record

- Known book ID from the approved task: `7520196476979399705`
- Second-book probe: not run; no second ID was established by this task.
- Detail HTTP status/business code: not observed.
- Catalog HTTP status/business code: not observed.
- Title/author, chapter count, first/last item IDs, pagination-token presence:
  not observed.
- Error response shape: not observed.

The local probe utility currently validates only synthetic response envelopes
and explicitly does not send network requests. This record must be updated from
authorized, independently captured evidence before Rust detail/catalog models
or request builders are defined.
