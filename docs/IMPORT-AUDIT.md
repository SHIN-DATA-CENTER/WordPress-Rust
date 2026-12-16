# Compare an import against the original file

Use this **after** the [WXR](MIGRATION.md) or [SQL](MYSQL-IMPORT.md) import, before editing the destination or publishing anything. The command reads an existing SQLite site with `SQLITE_OPEN_READ_ONLY`, `query_only` and one snapshot. It does not initialize or upgrade a database, run SQL from a dump, evaluate PHP, change post status, repair files or fetch remote media. SQLite may maintain its own WAL reader bookkeeping.

```text
wordpress-rust audit-import wxr original.xml
wordpress-rust audit-import mysql original.sql --prefix archive_ --source-permalinks --settings --strict
```

Use the same `WP_DATA_DIR`, `WP_SITE` and `WP_ORIGIN` that selected the destination at import. Match the original SQL table prefix, optional `--source-url URL` override, and `--source-permalinks` exactly. For an [explicitly selected Multisite source](MYSQL-IMPORT.md#select-one-public-multisite-blog) repeat `--blog-id N` with the network base prefix, not `--source-url`. With no prefix override the default is `wp_`. Use a trusted local file (UTF-8, ≤64 MiB, ordinary path without symlinks or reparse points). The normalized XML must also fit within 64 MiB. The source URL identifies the import; replacing it with the destination URL does not look up the same records.

## Reading the result

* A valid comparison prints one `wordpress-rust/import-audit-v1` JSON object: format, input kind, read-only flag, `needs_review`, optional SQL scope and aggregate checks. Neither full IDs nor row data, filenames, source URLs or file contents appear in the report. Keep the original export, database and any local logs private.
* By default an otherwise successful comparison exits successfully even with differences. With `--strict` it prints the same JSON **and exits unsuccessfully** if `needs_review` is true. Invalid exports, missing source mappings, ambiguous inputs, unreadable sites and wrong schema versions fail without a success report. Do not treat an empty output as a match.
* `source_by_kind` counts input items; `matched_by_kind` counts resolved targets by actual type. Custom and unlisted types share `other`. `remapped_ids`, `policy_private` and `rewritten_texts` are informational. A source password or unregistered post type is expected to become private. A missing media file or unverifiable date is still a review item. `now_public` compares publication states, not the result of every access-control policy.
* Differences may overlap. The command follows the import’s source-to-local IDs for parents, authors, posts, terms assigned to each item, featured media, nested block attributes and comments. It replays known URL rewrites and compares body, excerpt, normalized slug when present, publication instant, title, page attributes, discussion settings, sticky flag and ordered retained post/comment metadata (including duplicates). Saved comment byline fields and local account references, type and date are checked too. A changed modification or reply timestamp counts as drift if a source date can be interpreted. Some exports omit these dates: `modification_dates_omitted` and `reply_dates_omitted` count absent or unusable source dates, **not** successful comparisons. By default the attachment check asks only whether bytes exist. Use `--uploads` to compare decoded/re-encoded files and their expected image sizes. A missing post also prevents checking its replies.
* [Image-class checks](MIGRATION.md#which-urls-are-updated) compare the saved `wp-image-N` token with the mapped public source image, not just the block ID. `unmatched_image_classes` counts recognized tags with no single trusted match. `unmatched_caption_ids` separately flags classic `attachment_N` captions whose ID, image class and visible attachment URL cannot all be verified. It triggers `--strict` review even when the unchanged source class is still present. If a previous import rewrote the URL but left a class pointing at an unrelated local ID, the expected text now differs (`body_changes`, `excerpt_changes` or the corresponding reply/history difference). An audit never repairs it. Regressions: `cargo test --test import_audit attachments::`.
* The SQL path uses the same literal-row reader and WXR normalization as migration. The separate `mysql` object counts skipped transient posts, revisions excluded from the XML intermediary (checked separately below), ignored inserts and excluded options. It flags post metadata, comments or term relationships whose owner post is absent and terms lost to missing taxonomy rows. These are **not** counts of every record the original database may have held.

## Authors, terms and links

`checks.catalog` includes all declared creators, including those with no posts, implicit placeholders for undeclared creators and all exported categories, tags and other term definitions. An author must resolve to the expected disabled, generated subscriber with the same display label and two private source identity markers. No password hashes, identities or mail addresses are returned. Missing placeholders, changed profiles or shared mappings require review. An intentional transfer to a native author will still be visible as a byline change; the audit does not reverse it.

For terms the comparison includes taxonomy, normalized slug, label, description, same-taxonomy parent and retained metadata in order, including duplicates. A term with no source ID is matched by taxonomy and slug and counted separately. A local term reused by slug is **not** overwritten: an existing description or metadata difference remains visible. The audit checks missing and extra assignments, their relative order within each taxonomy and post format. Where a post had no category, compare with the destination's current default. A later settings change can therefore need review. Ambiguous author or term definitions fail rather than silently choose a match.

The SQL-only orphan check also counts absent post/comment authors, comment metadata without a comment, terms without a taxonomy, term metadata without a classified term, and parents missing from the same taxonomy. These counts can overlap. Native relationship order is dense from zero, preserving relative source `term_order` and using dump order for ties. The source numeric ranks themselves are not retained.

## Optional public path checks

```text
wordpress-rust audit-import wxr original.xml --public-paths --old-slugs --strict
wordpress-rust audit-import mysql original.sql --source-permalinks --public-paths --strict
```

`--public-paths` compares eligible published posts and pages against **anonymous local resolution** in the same read-only snapshot. SQL requires `--source-permalinks` so the source paths can be reconstructed. Add `--old-slugs` to check historical post slug candidates under the same restrictions as `import-redirects`. The report contains counts, not paths, hosts or IDs. It does not add aliases, open URLs or follow external redirects.

* `direct` is a path that resolves to the mapped object without redirection. `canonical_redirects` follows the native permalink resolver. `migration_redirects` additionally checks the registered alias's source, external ID, destination ID, type and current public canonical target. A stored redirect to a now private post is not credited.
* Ambiguous, reserved, missing, unavailable, misdirected and unsupported paths count as differences, including missing explicit password evidence for a published post or page. Drafts, protected items and unsupported types are excluded from path credit. Review `published_paths` and `excluded_items` before treating a clean result as meaningful.
* This checks the bounded pretty-path subset of the redirect importer, up to 2,000 source items; query strings, the root, some archive and extension routes and unresolvable SQL permalink patterns are not inferred. A public item with no usable source path needs review. No HTTP server, domain, browser, proxy, TLS or rendered destination is tested by this command. Pair it with real route tests and the separately reviewed `import-redirects` plan. Use `cargo test --test legacy_links` for synthetic before/after CLI and HTTP cases.

## SQL history and settings

The `checks.sql_history` section compares revision mappings, parent and author, normalized timestamp, remapped body, excerpt, title, supported footnote metadata and autosave policy. The importer turns an exported autosave into ordinary history; it must never become a working copy in the destination. Missing mappings, shared targets, invalid or unverified dates, unresolvable block references and unhandled revision notes count as differences. Earlier imports that retained literal source URLs in historical bodies or excerpts may also differ: existing history is **never** overwritten on retry.

Supported site logos include a matching active source theme's `custom_logo` ID when `site_logo` is absent. The [fallback policy](MYSQL-IMPORT.md#procedure) is the same in review, import and comparison. An inactive theme does not select a logo, and a changed destination option is reported, not repaired.

Use `--settings` for SQL only when the matching import used the same flag. It compares normalized, allow-listed options, respecting ID mapping, the timezone, settings validation and path collision rules. Unsupported values in this subset cause review, as do missing or changed expected options. It never replaces settings or builds icon sizes. Without this flag the option set is deliberately skipped. Source-only URL, sticky and upload-root parameters are used for interpretation rather than copied. The report does not echo names of private plugin options, identities, actual settings or history text.

## Compare original uploads

[Inherited attachments](MIGRATION.md#inherited-attachment-visibility) are
compared against the source and mapped destination parent. `policy_private`
includes media held for review. If a held file has since become public,
`now_public` and `status_changes` require review, including intentional releases.
This check never changes visibility or regenerates missing bytes.

Pass `--uploads DIR` to either input format. DIR must point to the same trusted tree used for import; the relative filenames come only from `_wp_attached_file`. No remote links are requested. Use a direct local path, without links or reparse points. Limit each run to 512 attachments, 10 MiB per original and 64 MiB in total.

This optional pass decodes recognized images, applies the current orientation and size policy, and re-encodes in memory, just as a fresh import would. The stored original is compared by type, dimensions and bytes, **not** filename. Derivatives are compared by registered size key, dimensions and bytes. A source matching the currently selected square site icon also checks its four expected icon renditions. Old generated icon renditions left on an unselected image appear as extra sizes and need review. Other supported media compare as exact original bytes. Missing source files, unsupported originals, original byte drift, missing/changed derivative rows and extra sizes are separate differences. A changed local size policy or encoder, an edited asset or sizes regenerated from an already re-encoded original can all cause legitimate drift. The command does not rewrite anything.

## Limits and safe follow-up

Zero reported differences is a match for these export-side checks only. This does not compare arbitrary plugin tables or behavior, all extra destination rows, source account credentials, unhandled revision metadata, options outside the selected subset, rendered layouts, externally served redirects, perceptual quality or playback. It cannot detect defects shared by both the importer and the comparison. Do not use it as the sole acceptance test. Pair it with [fixture and network restore checks](MIGRATION-ACCEPTANCE.md), media review, frontend URL checks, browser tests and the [open acceptance gates](CORE-ACCEPTANCE.md).

If differences are unexpected, keep the export and pre-import backup, inspect the mapping in a private staging copy, and compare before and after restoration there. A second import skips existing mapped records; it is not an overwrite or a repair operation.

```text
cargo test --locked --offline --test import_audit
```

The CLI suite compares synthetic SQL batches of 8, 128 and 1,024 items, exercises source-local dates, preexisting ID collisions, parent and byline remapping, duplicate metadata, private content, replies, missing records, unpaired SQL metadata, missing media, missing icon sizes, SQL history, settings drift and comment identity fields. It checks the site’s data version from another connection and inspects the JSON and exit status, not only an in-process helper.
