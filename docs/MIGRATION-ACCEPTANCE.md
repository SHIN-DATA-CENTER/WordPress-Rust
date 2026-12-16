# Offline migration and restore acceptance

From a full checkout with the debug binary built (`cargo build --locked`) and Node >=24.4, run:

```text
node --test tests/migration-acceptance.mjs
```

Set `WPR_BIN` to select a different prebuilt executable. All eight cases must pass. No known mismatch is skipped. Uses temporary synthetic SQLite databases, local fixtures, the shipped Ipsum source and temporary loopback listeners. No PHP, npm packages, credentials, uploaded data or live sites are needed.

| Check | Expected | Observed with schema 4 |
| --- | --- | --- |
| SQL settings, DST overlap and retries | Ambiguous local date rejected, dry run rolled back, repeat after import skips six records; settings retry rejected | Pass, logical table fingerprints unchanged |
| Tokyo midnight and privacy | 2025-01-01 00:00 local equals 2024-12-31 15:00 UTC; protected and undated scheduled records private, 2099 schedule retained | Pass |
| WXR into a populated subsite | Six new items plus six existing; parent and numeric URL follow remapped IDs; retry unchanged | Pass, child 5 became 11 and parent 6 became 12 |
| Converted theme and routing | Ipsum only on subsite; child, date URL, REST, RSS and sitemap accessible; protected, private and future records not publicly readable | Pass for this fixture; conversion explicitly partial |
| Pinned starter syntax and live cards | Verify the WordPress 7.2 default JS parser hash before parsing generated Gutenberg blocks. Convert Ipsum with the original namespace, verify revision guards, import a synthetic SQL article, check rendered FAQ and JSON/XML cards over loopback, switch back to Paper. | Pass, source rows unchanged when switching themes |
| Replacement and recovery | Reinstall identical bytes, reject an incorrect digest without changing any table, swap both reviewed builds, reject a replay. | Passed: current asset URL restored after a fresh server start, replaced URL returned 404. |
| Standalone pattern JSON | Pinned parser → local preview → isolated draft → independent four-field JSON export | Pass; no implicit publication |
| Network rollback | Verify snapshot, copy only SQLite files to a new empty directory; both fingerprints identical; archived subsite gives 410 while main gives 200; unarchive restores page and theme | Pass |
| Independent SQL and WXR slug fixtures | Different parents preserve /map/north/ and /atlas/north/; same-parent duplicate becomes /map/north-2/; rerun stable | Pass for both imports; both parent paths appear in the sitemap and resolve to the expected content; only the sibling gains a suffix |

### WXR and SQL import sizes

Independent serializers create equivalent WXR and SQL records in opposite orders. Each run starts with three preoccupied IDs, repeating child slugs under different parents, one non-login byline, nested approved and held replies, and duplicate metadata containing serialized UTF-8 strings and source URLs. WXR supplies explicit UTC timestamps, while SQL intentionally includes zero GMT dates, local wall times in Asia/Tokyo and reversed comment order. The SQL-only comparison in `import_audit` separately runs at the same sizes.

| Items per format | Direct public paths | Draft / password quarantined | Replies | Ordered metadata values |
| ---: | ---: | ---: | ---: | ---: |
| 8 | 6 | 1 / 1 | 2 | 16 |
| 128 | 96 | 16 / 16 | 32 | 256 |
| 1,024 | 768 | 128 / 128 | 256 | 2,048 |

For **each size** and **both input formats**, a self-parent error and a dry run keep the original all-table fingerprint. On success, check every ID, parent, byline, status, creation and modification instant, numeric link, tag assignment, approved/held comment edge and ordered metadata value. Compare using source identities: local post and reply IDs may legitimately differ between databases. Run both `audit-import wxr` and `audit-import mysql` with `--public-paths --strict` against each database, and sample real anonymous loopback requests at both ends, including the publication boundary for comments and denial of non-public records. Test SQL→WXR→SQL and WXR→SQL→WXR: each overlapping import must skip all mapped rows with no logical change, including no duplicate comments. SQL is an offline input format, not a running MySQL backend.

Re-export all items including the three initial records and reimport into a clean second directory. Compare the content projection, paths and repeat-import fingerprints. A changed source title is subsequently reported but never applied to the previously imported item. These fixtures do not cover arbitrary media trees, custom plugin tables or an external site's rewrite configuration.

WordPress 7.2 [hierarchical slug rule](../wp-includes/post.php#L5870) scopes a page slug to its parent. Review changed paths before cutover. The tests use synthetic data and a hash-pinned upstream JavaScript syntax parser, not the upstream PHP runtime or a production migration. Parsing block delimiters and attributes does not verify the complete visual editor or browser behavior. No imported PHP or package JS is run by this test. Keep [native snapshots](NETWORK.md) separate from [portable exports](MIGRATION.md).
