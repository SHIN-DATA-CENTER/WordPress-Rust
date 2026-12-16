# Compare an import against the original file

Use this **after** the [WXR](MIGRATION.md) or [SQL](MYSQL-IMPORT.md) import, before editing the destination or publishing anything. The command reads an existing SQLite site with `SQLITE_OPEN_READ_ONLY`, `query_only` and one snapshot. It does not initialize or upgrade a database, run SQL from a dump, evaluate PHP, change post status, repair files or fetch remote media. SQLite may maintain its own WAL reader bookkeeping.

```text
wordpress-rust audit-import wxr original.xml
wordpress-rust audit-import mysql original.sql --prefix archive_ --source-permalinks --strict
```

Use the same `WP_DATA_DIR`, `WP_SITE` and `WP_ORIGIN` that selected the destination at import. Match the original SQL table prefix, optional `--source-url URL` override, and `--source-permalinks` exactly. With no prefix override the default is `wp_`. Use a trusted local file (UTF-8, ≤64 MiB, ordinary path without symlinks or reparse points). The normalized XML must also fit within 64 MiB. The source URL identifies the import; replacing it with the destination URL does not look up the same records.

## Reading the result

* A valid comparison prints one `wordpress-rust/import-audit-v1` JSON object: format, input kind, read-only flag, `needs_review`, optional SQL scope and aggregate checks. Neither full IDs nor row data, filenames, source URLs or file contents appear in the report. Keep the original export, database and any local logs private.
* By default an otherwise successful comparison exits successfully even with differences. With `--strict` it prints the same JSON **and exits unsuccessfully** if `needs_review` is true. Invalid exports, missing source mappings, ambiguous inputs, unreadable sites and wrong schema versions fail without a success report. Do not treat an empty output as a match.
* `source_by_kind` counts input items; `matched_by_kind` counts resolved targets by actual type. Custom and unlisted types share `other`. `remapped_ids`, `policy_private` and `rewritten_texts` are informational. A source password or unregistered post type is expected to become private. A missing media file or unverifiable date is still a review item. `now_public` compares publication states, not the result of every access-control policy.
* Differences may overlap. The command follows the import’s source-to-local IDs for parents, authors, posts, terms assigned to each item, featured media, nested block attributes and comments. It replays known URL rewrites and compares body, excerpt, normalized slug when present, publication instant, title, page attributes, discussion settings, sticky flag and ordered retained post/comment metadata (including duplicates). The check for attachments is that bytes exist, not a file hash or image-quality comparison. A missing post also prevents checking its replies.
* The SQL path uses the same literal-row reader and WXR normalization as migration. The separate `mysql` object counts skipped transient posts, excluded revisions, ignored inserts and excluded options. It flags post metadata, comments or term relationships whose owner post is absent and terms lost to missing taxonomy rows. These are **not** counts of every record the original database may have held.

## Limits and safe follow-up

Zero reported differences is a match for these export-side checks only. This does not compare arbitrary plugin tables or behavior, all extra destination rows, unassigned taxonomy metadata, comment author details, account credentials, revision fidelity, settings, rendered layouts, redirects or decoded media. It cannot detect defects shared by both the importer and the comparison. Do not use it as the sole acceptance test. Pair it with [fixture and network restore checks](MIGRATION-ACCEPTANCE.md), media review, frontend URL checks, browser tests and the [open acceptance gates](CORE-ACCEPTANCE.md).

If differences are unexpected, keep the export and pre-import backup, inspect the mapping in a private staging copy, and compare before and after restoration there. A second import skips existing mapped records; it is not an overwrite or a repair operation.

```text
cargo test --locked --offline --test import_audit
```

The CLI suite compares synthetic SQL batches of 8, 128 and 1,024 items, exercises source-local dates, preexisting ID collisions, parent and byline remapping, duplicate metadata, private content, replies, missing records, unpaired SQL metadata and missing media. It checks the site’s data version from another connection and inspects the JSON and exit status, not only an in-process helper.
