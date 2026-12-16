# Core acceptance gates · WordPress 7.2

[Compatibility ledger](COMPATIBILITY.md) · [Reference release](https://github.com/WordPress/WordPress/tree/7.2) · [Native CLI and server](OPERATIONS.md) · [Migration fixture](MIGRATION-ACCEPTANCE.md)

**Every row below is still open at the full-core level.** “Exercised” means the named narrow behavior has a repeatable regression test. It does not mean the whole row is compatible. Test counts, REST route counts and editor metadata are **not** percentages. Move a row to complete only with a reviewed reference fixture, repeatable comparison, recorded exceptions and a clean rollback run where state changes. A blocked item is not a pass.

Run the two read-only surface checks from the checkout with the pinned source present:

```text
cargo test --locked --offline --test reference_surface -- --nocapture
```

The first compares the names and eight metadata fields of **all 115** shipped `block.json` files with authenticated Rust discovery and prints the number flagged dynamic. Some static blocks rely on saved HTML. An empty server preview does not prove a dynamic block works. The second checks discovery visibility and seventeen index/OPTIONS schema pairs. Counts refer to **native route patterns**, not distinct PHP controllers, user workflows or client compatibility.

## P0 · before any cutover recommendation

| Gate | Exercised in the Rust implementation | Required to close the remaining gap |
|---|---|---|
| D1 · data, relationships and public URLs | SQL and WXR dry-run/retry, read-only reference comparison including taxonomy and identity catalogs, assignment order, optional anonymous path checks, SQL history, settings, reply identities and icon sizes (`audit-import`, `import_audit`), parent-scoped page paths, aliases, attachment recovery, portable bundles and network restoration. `mysql`, `wxr`, `page_paths`, `source_permalinks`, `legacy_links`, `attachment_recovery`, `bundle` plus [CLI acceptance](MIGRATION-ACCEPTANCE.md). | On fixed small, medium and large synthetic reference exports compare per-type counts, every old→new ID and reference, statuses, authors, timezone instants, serialized values, public URL/status/redirect maps and decoded media. No unexplained missing rows, overwritten edits, new public records or broken internal references. Second run has no unintended changes. Dry-run and forced rollback restore the same logical database fingerprints. |
| E1 · editor and recovery | Native editor, focused block navigation, adjacent sibling moves and isolated edits, scoped REST preview, draft recovery, revisions, patterns, saved block syntax and keyboard shortcuts. `blocks`, `unsaved_preview`, `pattern_files`, `pattern_sync`, `block_focus` and the admin Node cases. 18 saved-shape templates → 115 individual synthetic drafts: 108 editor labels, seven explicit source edits, one per registered name. `outline-acceptance.mjs` checks the pinned parser, autosave, anonymous denial, deliberate save, actual process restart and revision restore, not 115 distinct visual editing checks. | One representative document per pinned block, plus nesting, bindings, reusable content and custom templates, must open → edit → save → reopen without silent loss. Compare normalized saved trees in the reference parser, public/REST rendering, autosaves and revisions. Repeat stale saves from two sessions, role withdrawal and offline recovery in actual desktop/mobile browsers; keyboard and assistive-technology review required. Unknown blocks must retain recoverable source and give an explicit unsupported result. |
| R1 · REST and external clients | Representative reads/writes, discovery and OPTIONS, pagination, embedding, sessions, scoped application credentials, revisions and batches. `reference_surface`, `rest`, `rest_discovery`, `rest_users`, `rest_media`, `rest_comments`, `rest_terms`, `rest_catalog`, `rest_blocks`, `rest_batch`, `design_working`, `app_passwords`, `transport`. | Maintain reviewed request/response fixtures for each reference namespace, route pattern, method and role plus invalid inputs. Compare status, Allow, pagination and Link headers, shapes, context-specific fields, errors, permissions and resulting rows. Test each advertised method against the actual handler. No unexpected private data in anonymous responses. Track intentional native-only routes separately. |
| D2 · persistent storage | Native SQLite transactions, per-site databases, schema upgrades, verified online snapshots and [reviewed offline single-site restore](OPERATIONS.md#single-site-restore-drill). `storage_contract` compares committed vs. pending writes, optimistic edit races, restart, schema 3→4 and grant invalidation on the restored copy. Also `live`, `network`, `runtime` and `site_health`. SQL file ingestion is **not** a live storage adapter. | Exercise a supported MySQL/MariaDB adapter on disposable local databases with the same fixtures as SQLite. Compare unique-key semantics, Unicode/collation, date handling, isolation, concurrent writes, migrations, interruption, restore and read-after-restart. No live database credentials or production access. Until implemented, describe the server as SQLite-only. |
| A1 · identity and privacy | Five roles, password login, opt-in private recovery capture with concurrent and interrupted requests, session revocation, scoped application passwords, imported byline isolation, profile changes, a single-account export, reviewed account comment identity removal and per-ID guest export/anonymization with a separate operator attestation (`guest_privacy`). `accounts`, `recovery_outbox`, `live`, `user_sessions`, `app_passwords`, `imported_authors`, `privacy`. | Cover the full capability matrix, delivery-independent operator review, role changes, blocked access, expiry, consent and approved export/erasure for accounts and guests. Verify retained records and anonymization by owner, audit trail and idempotent retry; never send a real email in these tests. |

## P1 · broader functional equivalence

| Gate | Exercised | Required to close |
|---|---|---|
| T1 · site editor and themes | Offline TS and JS packaging, existing theme conversion, named templates, parts, [private working copies](SITE-EDITOR.md#private-working-copies), explicit stale recovery, styles, reviewed updates and rollback. `theme_conversion`, `theme_starters`, `template_hierarchy`, `site_editor`, `theme_history` and the SDK integration cases. | Render each bundled theme and supported variant against a shared view matrix (home, single, page, archive, search, 404, mobile/desktop). Compare hierarchy, layout, CSS, content, accessibility, variation changes and persisted site-editor edits. Report unsupported templates and patterns individually; an install alone is not a rendering pass. |
| P1 · public site, queries and media | Feeds, archives, terms, menus, comments, scheduled posts, local media and settings. `query_loop`, `term_archives`, `comment_threads`, `syndication`, `media`, `linked_blocks`, `rest_media`, `timezone`. | Compare public HTML landmarks and linked resources, feed entries and canonical redirects for every permalink setting, language, page, term hierarchy and protected state. Reconcile expected media sizes, missing-file policy, archive counts and scheduled publication at DST boundaries. |
| N1 · multisite and repeatable operations | Independent path-based sites, archive/unarchive, backup/restore, executable packaging. `network`, `runtime`, `live`. | Exercise shared identities, cross-site roles and super-admin boundaries, network plugin state, concurrent jobs, domain mapping and interruption recovery in an isolated multi-site fixture. Compare per-site content and visibility before and after restore on each supported platform. |
| X1 · extensions without PHP | Offline plugin inventory, typed fields, custom post types and terms, bounded shortcodes, dynamic native blocks and rollback. `plugin_inventory`, `plugin_releases`, `extensions`, `extension_blocks`. | For each agreed extension, document its data contract and replace required behavior natively. Test activation, update, deactivation, access, content parity and rollback. Keep unknown data inert. Unmodified PHP plugins, arbitrary callbacks and a PHP bridge are **outside** the PHP-free target, not pending work to enable. |

## Reproduce the local baseline

Use a disposable working copy with the locked dependencies already available. `WPR_BIN` selects a prebuilt executable when Cargo uses a custom output directory. Every case uses synthetic data; the only network listeners used by the CLI scenarios are temporary loopback listeners. None of these commands starts PHP.

```text
cargo fmt --check
cargo clippy --locked --offline --all-targets -- -D warnings
cargo test --locked --offline
node --test tests/outline-acceptance.mjs tests/admin-*.test.mjs tests/block-focus.test.mjs tests/public-tabs.test.mjs tests/public-playlist.test.mjs tests/migration-acceptance.mjs
npm --prefix themes test
npm --prefix themes run test:conversion
```

Reference evidence in this checkout is pinned source, packaged definitions, the hash-checked 7.2 JavaScript parser and fixed fixtures, **not** a recording of a visitor or a running PHP site. The browser, reference-response and multi-database tests described in the open criteria should not be reported as passed until they exist.
