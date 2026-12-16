# WXR 1.2: portable content migration

## Compressed CLI input

Local text dumps may be plain UTF-8 or a single gzip member such as `news.xml.gz` or `backup.sql.gz`. The offline commands `import`, `import-mysql`, `audit-import`, `plugin-inventory`, `import-comments`, `import-redirects` and `import-widgets` use the same bounded reader. A .gz suffix requires gzip data. The reader recognizes gzip by its header even without that suffix. Input and expanded text are each limited to 64 MiB. CRC, length, framing and EOF are checked before parsing. Nested, concatenated, incomplete or trailing data is rejected. No shell, downloads, archive filenames or extracted files. Review hashes of the input text refer to the expanded bytes, **not** the gzip container. Other limits still apply.

```text
wordpress-rust import news.xml.gz --dry-run
wordpress-rust import-mysql backup.sql.gz --prefix wp_ --dry-run
```

This does **not** add support for ZIPs, compressed web uploads, compressed media files or altered bundle members. Use a direct local path without symlinks or directory traversal. Regression: `cargo test --locked --offline --lib --test import_audit`.

## Split WXR exports

[WP-CLI export](https://developer.wordpress.org/cli/commands/export/) can emit multiple WXR parts and may include some catalog sections only once. Importing the parts independently can leave a child with an unknown parent, or miss a link to a later attachment. For one consistent offline export, assemble the parts **before** the ordinary transaction. Use a restricted working directory outside the server and repository. Both parts and output may contain sensitive comment, author, metadata and password fields.

```sh
wordpress-rust join-wxr combined.xml batch-1.xml batch-2.xml.gz --dry-run
wordpress-rust join-wxr combined.xml batch-1.xml batch-2.xml.gz --apply PLAN_SHA256
wordpress-rust import combined.xml --dry-run
# After checking the report and taking a verified backup:
wordpress-rust import combined.xml
wordpress-rust audit-import wxr combined.xml --strict
```

- Pass 2–32 explicit files, in export order. No section probing, fetching, server credentials or database is required to join. Each input can be plain XML or one gzip member. The aggregate decoded XML and final output are each limited to 64 MiB. Each encoded file must fit the remaining input budget. Total XML nodes are capped at 1,000,000 and unique items, replies, terms and authors at 200,000 combined.
- The command checks one RSS 2.0 channel per document, WXR 1.2, source blog, channel namespace declarations and exact direct metadata bytes/order except export dates. The first channel's dates are used. Catalog rows can occur once or repeat with identical XML. Authors and terms require positive, consistent IDs and labels. Repeated post IDs, repeated comment IDs, same-login/different-ID authors and conflicting taxonomies or slugs are rejected. Ambiguous or independently generated exports need review rather than automatic merging. Ordinary channel comments and inter-record whitespace are not data.
- Output remains WXR, preserving item markup and CDATA. The report lists counts and fingerprints, not source values. Dry run is the default. Its digest covers the ordered decoded files and the absolute new output path. A changed file, order or destination requires new approval. No existing file is replaced. Use the resulting XML with the same uploads directory and follow-up audit, byline, plugin inventory and redirect workflows as a normal WXR input. Joining cannot supply missing originals, prove all parts were included, or reconcile an already partial import.
- Run `cargo test --test join_wxr` for a cross-part parent/link and ID-collision drill with gzip, repeated authors, once-only terms, dry-run, restart-safe reimport and comparison. The fixture is synthetic; it does not run WP-CLI or PHP.

## Migration workflow

After importing a local WXR or MySQL export, [compare the source with a read-only snapshot of the chosen site](IMPORT-AUDIT.md).

The baseline is [WordPress 7.2's exporter](https://github.com/WordPress/WordPress/blob/7.2/wp-admin/includes/export.php). This command reads an **existing, local** WordPress eXtended RSS file, not a live WordPress service. It does not connect to the source database or fetch URLs in the file.

The importer prefers GMT dates. If a timestamp is missing or zero, local-only dates are interpreted using the [destination timezone](OPERATIONS.md#timezones-and-publication-dates), so set it to the source timezone first. Check `local_dates_converted`, `dates_defaulted` and `scheduled_dates_quarantined` in a dry run. Ambiguous wall times require a valid GMT timestamp. A scheduled post with no usable publication time stays private. Export writes distinct local and GMT fields.

For an existing SQL data export instead, see the [offline MySQL/MariaDB reader](MYSQL-IMPORT.md). This WXR reader also remaps IDs in common Gutenberg references (patterns, navigation, media, taxonomy and query blocks). Unresolvable IDs become zero to prevent accidental references to unrelated destination records. Review `missing_block_ids` before migration. Unknown plugins' IDs, CSS class names and links in arbitrary markup are not automatically remapped.

A protected post exported by the Rust version becomes **private** in WXR; the password is neither stored in plaintext nor exported as a hash. The file still contains the article body, so keep it private. Similarly, imports containing a source post password are quarantined as private. Review the imported article and choose a new password before republishing it. For an exact native copy, use a private SQLite snapshot.

Included `wp_template`, `wp_template_part`, and `wp_global_styles` posts remain private pending [administrator review in the site editor](SITE-EDITOR.md#importing-saved-edits). The `design_records_private` count is included in (not added to) `unsupported_types_private`. Not every export includes these records. Active layout overrides and their native revision histories require a SQLite backup.

For an existing custom post type, review and activate its [native registration](EXTENSIONS.md) **before** import if the original publication states should be carried over. Verify any keys marked public against the source metadata. Neither WXR nor a SQL dump installs plugins. Without an active registration a custom type is kept private, including after later activation.

Use a new empty test site first (`WP_EMPTY=1` during installation). To protect a previously populated destination, stop writers, make a database backup and verify it separately. Do not store exports in source control or public directories: even WXR can contain private posts, email addresses and arbitrary metadata.

```text
wordpress-rust backup before.sqlite
wordpress-rust import site.xml --uploads LOCAL_UPLOADS_DIRECTORY --dry-run
wordpress-rust import site.xml --uploads LOCAL_UPLOADS_DIRECTORY
wordpress-rust check
wordpress-rust export new-site.xml
```

- `--uploads` is optional. It is the **local copy of wp-content/uploads**, not its parent. Use the same files in the dry run and actual import. Check every counter in the report before applying the import. Dry run performs the work in a transaction and explicitly rolls it back. Errors abort the transaction. Re-importing an existing source URL + post ID skips that record deliberately; it does not refresh old content or backfill an attachment skipped earlier. For missing originals, review [attachment reconciliation](#recover-missing-originals). To import later replies, review [the comments pass](#later-comments). For a different full import, restart from the clean backup or a fresh site.
- Posts retain the original numeric ID if free; relationships, comment parent IDs, featured images and taxonomy links are remapped. The source GUID and UTC timestamps are retained when available. Pages are assigned their final slugs only after parent IDs have been mapped, even for out-of-order items. Identical child names in different branches keep their URLs; see the [acceptance tests](MIGRATION-ACCEPTANCE.md). Slugs may change for sibling collisions, shared root names, reserved routes, or normalization; aliases and links inside arbitrary metadata are not automatically rewritten. Complete serialized values are preserved as opaque strings, not executable PHP objects.
- Authors become non-signing-in subscriber identities, never merged with existing logins. WXR does not carry authentication credentials. Link accounts only after verifying identity. Unknown post types, password-protected posts and incomplete attachments are quarantined as **private**. Original cleartext post passwords are not imported.
- Attached local JPEG, PNG, WebP and GIF files are decoded and re-encoded. Selected audio, video and PDF files are copied after signature checks; see [public media handling](OPERATIONS.md). See [which URLs are updated](#which-urls-are-updated) for the supported references. The importer does not fetch external media or PHP resources. Check responsive image sizes, links, non-image attachments, permissions and local paths separately. No media bytes are included in WXR export; it is **not** a database or media backup.
- UTF-8 WXR 1.2 only; 64 MiB XML, 1,000,000 XML nodes, no DTD. Image input up to 10 MiB, 16 million pixels, 8192 per side. Archive large sites in tested batches; relationships can only resolve to records already present or in the same batch. The current exporter loads XML into memory. Date defaults, absent parents, unknown types, unresolved media and ID collisions need review.
- This does not transfer WordPress settings, arbitrary plugin tables, mail queues, executable code, account passwords, revision records or active sessions. For a native clone, prefer the SQLite backup command and a separate verification copy. For rollback, stop the process and use a separate protected data directory with the verified backup as `main.sqlite`; do not overwrite the live SQLite file or mix stale WAL sidecars.

Query Loop block remapping covers author IDs (including comma-separated lists), category IDs, legacy flat taxonomy filters and nested `taxQuery.include` / `taxQuery.exclude` term lists. Check `remapped_block_ids` and `missing_block_ids`, then compare [rendered loops](BLOCK-EDITOR.md#paginated-query-loops) before cutover: missing filter references can change which public posts appear.

[Classic menu import](CLASSIC-MENUS.md) creates review-only private navigation snapshots in addition to preserving source rows. It never selects a new live header. Avatar block `userId` fields follow remapped authors; missing explicit references do not fall back to the administrator.

### Inherited attachment visibility

WXR, bundles and SQL imports share the same rule. When supported bytes exist,
detached (`post_parent=0`) files marked `inherit` can be public. For a nonzero
parent, the current source batch must show a published, unprotected post, page
or registered public type, and the mapped local parent must still be public,
unprotected and of the same type. Item order and local ID collisions do not
change this decision. This is deliberately stricter than the
[upstream missing-parent fallback](https://developer.wordpress.org/reference/functions/get_post_status/).
Use [split-WXR assembly](#split-wxr-exports) first if the parent is in another part.

`inherited_made_private` counts newly decoded or copied files held **with**
their bytes and derivatives for review. This is distinct from
`pending_attachments` without local bytes. It does not change prior imports.
The importer won't make held files public featured images or replace their
source URLs with public local URLs. Manually review old external URLs before
cutover. Use [audit-import](IMPORT-AUDIT.md) and review the Media Library;
a later editorial approval is not undone by a retry. This is a transfer
policy, not ongoing propagation of changes in a parent's status.

## Admin Tools: browser import and export

These PHP-free screens mirror the workflow of WordPress's [Tools > Import](https://wordpress.org/documentation/article/tools-import-screen/) and [Tools > Export](https://wordpress.org/documentation/article/tools-export-screen/). The WXR importer is built in. No importer plugin, shell command, remote fetch or source database access is involved.

1. First take a **full backup** and set the destination timezone. Sign in as an administrator of the **destination** site. Open **Tools → Import** (`/wp-admin/import.php`). Choose a trusted **UTF-8 WXR 1.2 file ≤ 1 MiB**. Use this page's offline commands for larger inputs (up to 64 MiB), matching uploads, MySQL dumps or media bundles.
2. Select **Preview import**. The server runs the same importer with no uploads directory, rolls back its transaction, and returns counts plus the XML SHA-256. Check published and scheduled status counts carefully: applying can publish immediately and schedule future articles. Original media are not fetched. Review any missing-file, private, disabled-author or URL adjustments before continuing. For a full migration report, use the CLI dry run.
3. After reviewing, check the acknowledgement box and re-enter your current administrator password. Select **Apply import**. The short-lived preview only covers the same session, site, exact XML and importer counts. A new preview in that session, changed counts at apply, eviction, another process handling the apply request, a restart or ten minutes of elapsed time requires previewing again. The importer repeats the work inside one transaction and checks the counts before committing. This is **not** a lock on all site content or a guarantee that unrelated edits have not occurred. If the response is interrupted, check the site first. Previewing again shows records already mapped, rather than overwriting them.
4. **Tools → Export** (`/wp-admin/export.php`) downloads `wordpress-export.xml` only after acknowledgement and fresh password confirmation. It uses the same [all-content WXR subset](https://developer.wordpress.org/reference/functions/export_wp/) as the CLI, not upstream category/date/author filters. Treat it as **private**: content, custom fields, author and comment data may be sensitive. It is not a site or media backup; use `export-bundle` for supported public originals.

The two POST operations require an interactive administrator cookie, the header nonce and JSON; application passwords are not supported. Only a temporary handle and digests are kept in a bounded process-local review queue (128 previews total). The XML is resubmitted for apply, not saved in a staging file. For multiple instances use sticky routing for preview and apply or use the offline CLI. Keep the admin origin on HTTPS outside loopback. Do not log request bodies, downloads or credentials.

## Later comments

Normal re-imports skip mapped posts, including replies that arrived since the first snapshot. To catch up without replacing content, use a newer **offline export from the same source** on a backed-up local copy. Keep the original site selection, `WP_ORIGIN`, `WP_DATA_DIR` and (for SQL) prefix/source URL. Do not mix exports from different sites. Stop writers during the review. A dry run is the default.

```text
wordpress-rust import-comments wxr newer.xml --dry-run
wordpress-rust import-comments mysql newer.sql --prefix wp_ --dry-run
```

1. Pick **one** format. Verify the source, site, target, source zone, local exclusions, omitted URLs and `to_moderate`. Keep exports and backups private. A dry run executes the full insert and mapping path then rolls back. Reports omit comment text, identities, email and metadata values. Rerun the same command replacing `--dry-run` with `--apply PLAN_SHA256` only after reviewing the plan. If any input, mapping or bound post version changes, start over from a fresh dry run. SHA-256 identifies the plan; it is not a signature or permission check.
2. In **Comments**, review the new queue, including any source-approved entries. New regular comments always start **on hold**; only local moderators can publish them via the usual controls. Check parent visibility before approving children. This does not run mail, callbacks, or PHP, merge account IDs, or grant anyone a login. Original author fields (including email), moderation text and retained metadata are stored locally. Unsafe or overlong author URLs are omitted; IP and user agent are not imported. New source flags never change existing local moderation or restore deleted rows.
3. Only mapped, published, unprotected posts and pages that also match the original type and GUID are eligible. Include explicit blank `post_password` fields for public posts. The same default GUID as the primary import is used if absent. No numeric-ID guessing. Comments on unmatched/private content, trackbacks, pingbacks, spam, trash, other types/statuses and descendants of excluded parents are not imported. Parent order within an export is irrelevant. An earlier mapped parent can be omitted. A missing parent, cross-post chain, duplicate ID, cycle or chain beyond 64 new reply edges aborts the batch. Provide valid source dates: GMT is preferred; otherwise SQL uses the dump zone when present and WXR uses the destination zone. Set this correctly first.
4. This is not bidirectional sync. It never overwrites posts or local comments. It remaps recognized public links present in the supplied snapshot, not arbitrary plugin data. Input caps: 64 MiB, 10,000 items and 25,000 comments. SQL is parsed as data, not executed. Re-run the dry run after success to confirm `to_moderate: 0`. A subsequent local deletion is treated as a tombstone. Restore the pre-import backup to undo the operation.

Field references: [WordPress comment records](https://developer.wordpress.org/reference/functions/wp_insert_comment/) and [moderation statuses](https://developer.wordpress.org/reference/functions/wp_set_comment_status/). Holding every new reply is a deliberate local policy, not the default behavior of a general WordPress import.

## Reassign reviewed bylines

WordPress [WP-CLI import](https://developer.wordpress.org/cli/commands/import/) offers author mapping. This port instead preserves untrusted identities as disabled subscribers and makes each transfer **after** import a separate local decision. Matching an email address or display name never grants a login or links a privileged account.

Stop writers and make a verified backup. Set the same `WP_DATA_DIR`, `WP_SITE` and `WP_ORIGIN` for the review and application below. Independently verify who owns the destination account, its role and which entries the person may control. Use the source home URL from the original import and **local**, not WordPress source, numeric user IDs.

```text
wordpress-rust user imported-authors https://old.example.test
wordpress-rust user list
wordpress-rust user reassign-import https://old.example.test FROM_ID TO_ID --dry-run
wordpress-rust user reassign-import https://old.example.test FROM_ID TO_ID --apply PLAN_SHA256
```

Without flags the command is a dry run. Review every entry ID, type, state and decision plus the destination and target slug. To include drafts, scheduled entries, private or protected material, **review again** with `--include-nonpublic` before `--dry-run`. Only if explicitly authorized, repeat that same flag before `--apply` with the new `plan_sha256`. Transferring ownership can give a user access to confidential text or media. The digest binds a reviewed batch to the local DB, site, target identity and entry snapshot; it is not proof that the target owns the source identity. Never share identity reports or put them in a public web root.

- The source must be an uncredentialed placeholder from this import, not an unattributed fallback, active user or pending reset. The target must be a different, verified native author, editor or administrator. Pages, shared blocks, menus and registered custom types require at least an editor. The command skips unmapped or ambiguous records, trash, unregistered types and missing media. Recover attachments separately before reassignment.
- Only eligible entries change their `post_author` and version. Publication state, timestamps, IDs, historical revision actors, comment users, passwords, sessions, roles and import mappings do not change. Public post permalinks that contain `%author%` receive a redirect from the old path; the old author archive is not redirected. A changed plan or failed update aborts the full transaction.
- A rerun of the same import keeps already moved entries. New entries from the same untrusted source are still assigned to the disabled placeholder and require a new review. Keep that placeholder; do not give it credentials, promote or delete it. This is **not** an account merge or persistent author trust rule.

## Recover missing originals

An ordinary import rerun does not repair a missing file. To fill **pending attachment records only** after WXR or SQL import, stop writers, take a verified backup and select the same destination `WP_DATA_DIR` and `WP_SITE`. Use a new private staging directory containing only `uploads/` and the intended originals at their exact `_wp_attached_file` relative paths. No URLs are fetched. Use trusted media, no links or junctions, at most 512 files, 10 MiB per file, 64 MiB total. Do not modify the directory during a run.

```text
wordpress-rust reconcile-attachments DIR --prepare https://old.example.test
wordpress-rust reconcile-attachments DIR --dry-run
wordpress-rust reconcile-attachments DIR --apply MANIFEST_SHA256
```

Use the exact source identity from the original import. Preparation creates a new `manifest.json`. Review its destination, source and remapped IDs, paths, lengths, MIME and SHA-256 digests. The second command validates the files and rolls the transaction back. If approved, pass the reviewed manifest digest, **not a path**, as the final argument. Hashes pin the reviewed bytes; they do not authenticate their sender. A changed file or mapping, ambiguous pending record or invalid media rejects the batch. A matching prior receipt skips an already recovered private original.

All restored media remain **private**: a missing public file cannot be distinguished from one that was private or protected on the source. No published text, parent links, featured image references or embedded URLs are rewritten by this repair. Only after a separate review of an individual public file, an editor with permission can query `GET /wp-json/wp/v2/media/{local_id}?context=edit` and submit authenticated `POST /wp-json/wp/v2/media/{local_id}` with `{"status":"inherit","version":CURRENT_VERSION}`. This makes that file publicly available **independently of its parent**. Do not do this for protected files.

## Portable media bundles

Ordinary WordPress [WXR exports](https://developer.wordpress.org/cli/commands/export/) describe attachments, not the files. To move articles **with local originals** between two Rust sites, use the following private directory format. It is not a WordPress ZIP, plugin, or encrypted backup. The XML includes nonpublic text and may include personal data or sensitive post metadata. Keep exports outside document roots and source control, restrict the parent folder to the operator, and use a private transfer channel.

1. With `WP_DATA_DIR`, `WP_ORIGIN` and (if applicable) `WP_SITE` set to the source, export into a **new** directory beneath an existing, trusted, writable parent. Use the correct origin so links match the source HTML.
2. Transfer the directory as a unit. Verify it offline; no site or database is opened by `verify-bundle`. A matching SHA-256 checks integrity against the accompanying manifest, not authorship. Obtain the manifest through a trusted channel and don't modify or swap files while importing.
3. Set the environment to the destination, stop writers, back up, compare the dry-run counts, then import if acceptable. Use a separate empty test site first. Check the rendered posts, comments, and media before switching traffic. Leave the source untouched.

```text
wordpress-rust export-bundle NEW_DIRECTORY
wordpress-rust verify-bundle NEW_DIRECTORY

# After switching to the destination:
wordpress-rust backup before-transfer.sqlite
wordpress-rust import-bundle NEW_DIRECTORY --dry-run
wordpress-rust import-bundle NEW_DIRECTORY
wordpress-rust check
```

`content.xml` and the public attachment originals in `uploads/` are read from the same SQLite snapshot. No pending, private or protected attachment bytes or image derivatives are bundled. Review `private_or_missing_attachments`. Images are re-encoded and sizes regenerated at import. A manifest written last records WXR and media byte lengths and hashes, MIME signatures, attachment IDs and filenames. Imports check the inventory before writing, check each new original again in the transaction, and reject missing or additional files and linked paths. Limits above apply; the manifest itself is limited to 16 MiB. An interrupted export can leave an incomplete, sensitive directory; protect it and start again under a fresh name. For a faithful native restore (including active theme and user settings), use a verified SQLite backup instead.

## Which URLs are updated?

During WXR, bundle and SQL imports the second pass maps public destination IDs **after** inserts, so forward references and ID collisions can be resolved. The same batch may include previously imported records to make them available for linking; it does not overwrite them.

- Exact same-site WXR item links and known numeric links (`?p=`, `?page_id=`, `?attachment_id=`) become destination numeric URLs. Root-relative forms are resolved against the old origin. SQL dumps lack individual canonical item links. Only an explicitly opted-in [source permalink reconstruction](MYSQL-IMPORT.md#optional-source-permalinks) derives links from reviewed core settings and the original rows.
- Exact attachment URLs become local URLs. This includes named sizes only when the matching width and height were regenerated; fragments and ordinary query suffixes on a mapped original are retained. Unknown URLs are not fetched.
- The scanner covers common quoted media and anchor attributes, simple `srcset` candidates, audio/video shortcode attributes, and selected core block URL fields in new post bodies, excerpts and comments. It is not a general HTML/CSS/JS parser. GUIDs, plain text, code/pre samples, arbitrary block fields and serialized metadata are not subject to blanket search/replace.
- For [local embed cards](REST.md#local-oembed-provider-and-cards), an exact mapping updates `core/embed`’s `url` and a standard adjacent `wp-block-embed__wrapper` only where it repeats the identical URL. A plain URL in a classic `[embed]…[/embed]` is also eligible. Captions, mismatched wrappers, escaped `[[embed]…[/embed]]` examples, and unrelated prose stay as supplied. Each changed URL occurrence is counted. Nothing is requested from the old site.
- A conventional saved `<img class="wp-image-N" src="…">` carries a second reference to an attachment, separate from the block’s JSON `id`. For [core image classes](../wp-includes/media.php), the importer changes the numeric class token **only** when a single quoted `src` maps to a public, decoded image from source ID N or one of its regenerated sizes. Class order, spacing, alt text, captions and unrelated tokens remain as written. This also works for classic images without block markers. It does not infer identity from an arbitrary filename, an HTML `data-id`, lazy-load attributes, `srcset` or a third-party CDN. It never treats the class as permission to publish media.
- For the [classic editor's caption shortcode](../wp-admin/includes/media.php), the importer additionally remaps the numeric suffix of `[caption id="attachment_N"]` or `[wp_caption ...]` if one quoted ID, one immediately enclosed image class and one mapped source URL agree. An optional surrounding link and a plain caption (up to 16 KiB of body lookahead) are supported. More complex markup, withheld source files, mismatched classes or repeated IDs keep their original caption ID and count under `unmatched_caption_ids`; `remapped_caption_ids` counts changes. This is saved-source compatibility, not full classic caption styling. Standard ID list attributes on gallery and playlist shortcodes, and the native audio/video list extension, use the same case-insensitive names as the renderer. Escaped double brackets and code samples are not ID lists.
- `remapped_image_classes` counts replacements. `unmatched_image_classes` counts recognized image tags that still need review (one per tag, not per token), such as conflicting IDs, multiple numeric tokens, withheld media or absent `src`. A matching unchanged ID is neither. Numeric classes are not matched by substring. These counts cover the same limited quoted markup scanner as URL rewriting, not arbitrary HTML or JavaScript. Reimports do not edit rows already present. [Audit](IMPORT-AUDIT.md) the destination and review earlier imports manually.
- Review `content_urls_rewritten`, `media_urls_rewritten`, `ambiguous_urls` (one source key mapped to conflicting targets), and `unresolved_media_urls` (recognized but unmapped paths on the old origin under `/wp-content/uploads/`). Ambiguous and unmatched links are left as supplied. Counts reflect occurrences, not unique items or a comprehensive broken-link check. Review other domains, CDN variants, posts not included in the file, unusual markup, and custom link formats separately.

## Reviewed inbound redirects

Body link rewrites do **not** set up redirects for visitors following old
bookmarks. To migrate old public paths separately after importing content,
back up the isolated destination and review a CLI plan. No network requests,
PHP, plugin callbacks, credentials, or rewrite rules are involved.

```sh
wordpress-rust import-redirects wxr export.xml --dry-run
wordpress-rust import-redirects wxr export.xml --apply PLAN_SHA256

# Or use a complete single-site SQL dump and its core permalink settings:
wordpress-rust import-redirects mysql dump.sql --prefix wp_ --dry-run
wordpress-rust import-redirects mysql dump.sql --prefix wp_ --apply PLAN_SHA256
```

- Run against the same destination site (including `WP_SITE` when relevant)
  and source identity used for the import. For SQL, repeat `--source-url`
  when the import required an override. The original import need not have
  rewritten the article bodies. SQL path reconstruction has the same
  [supported subset](MYSQL-IMPORT.md#optional-source-permalinks) and complete
  source requirements as `--source-permalinks`. WXR reads direct item
  `<link>` values and **never** uses GUIDs. Supply the unmodified trusted
  export, not a file generated by a visitor. Input is bounded to 64 MiB,
  2,000 items per review, and ordinary local files.
- The default operation is a dry run. Inspect every proposed path, mapped
  source and local ID and current URL, plus all skipped counts. Paths are
  **relative to the site root**: `https://old.test/blog/2025/example/`
  below source `https://old.test/blog` becomes `/2025/example/` on the
  destination. Both trailing-slash forms match. The command does not set
  up DNS, hosts, reverse proxies or redirects at the old domain.
- Apply only by replacing `PLAN_SHA256` with the reviewed digest. It
  covers the exact file, operation, source and destination site, decisions,
  mapped targets, versions and current URLs. An immediate write transaction
  recalculates the plan, rejects a mismatch and verifies each insert.
  Repeating a fresh review/apply adds no duplicate records.
- Only publicly readable posts or pages with a single unambiguous source
  path and an existing import mapping qualify. The exporter must explicitly
  include an empty password field. Excludes other origins, root and query
  links, media, admin/API/reserved routes, calendar paths, custom rewrite
  rules and ambiguous IDs. Supported path segments use Unicode letters,
  numbers, hyphens and underscores (up to 64 segments); percent-encoded
  segment text decodes once. Review unsupported or changed paths by hand.
- Existing local routes, slug history and numbered content pages win.
  New aliases return HTTP 301 to the **current** local canonical link,
  without forwarding query parameters. A later slug change updates the
  target, not the source path. A private, trashed, deleted or password-
  protected target no longer redirects. A later canonical page at the old
  path takes precedence. This supplements WordPress's
  [old-slug redirect](https://developer.wordpress.org/reference/functions/wp_old_slug_redirect/)
  for an offline migration; it is not PHP hook or rewrite API parity.
- To undo only matching migration aliases, rerun the same commands with
  `--remove --dry-run`, then `--remove --apply NEW_PLAN_SHA256`. Removal
  does not delete content or local edit history. It cannot evict an already
  cached 301 from a browser or intermediary. Native DB backups preserve
  these mappings; WXR content exports do not.

### Recover historical post names

The normal plan covers only the paths currently exported by WordPress. A separate
`--old-slugs` plan checks earlier names retained by
[WordPress](https://developer.wordpress.org/reference/functions/wp_check_for_changed_slugs/).
Use this **instead of** the normal mode for historical names only; it neither
adds nor removes current source paths. Use the same source file and selection.

```sh
wordpress-rust import-redirects wxr export.xml --old-slugs --dry-run
wordpress-rust import-redirects mysql dump.sql --prefix wp_ --old-slugs --dry-run
```

For each public non-password post, the decoded final component of its public
source URL must equal its nonnumeric `post_name`. The CLI tries substituting
one simple `_wp_old_slug` at a time while retaining the same directory.
The exact historical value must also be present in the imported local post’s
metadata. A source URL already claimed by another record, two histories
claiming the same path, local canonical pages and reserved routes all win
over the proposal. No page, guessed date, taxonomy, attachment, arbitrary
suffix, feed or external host is inferred. Exclusion counters include
`non_slug_link`, `repeated_slug` and `missing_history`. Limit 64 historical
values per post, 5,000 per input; URL and file limits above still apply.

Review the paths as **candidates**, not proof that those exact URLs were used.
To accept, replace `--dry-run` with `--apply PLAN_SHA256`. To reverse this
subset alone add `--remove` and review a fresh plan first. As with the
[core redirect](https://developer.wordpress.org/reference/functions/wp_old_slug_redirect/),
a present-day route takes precedence, and an eligible old path returns a 301
to the current local article. Unlike WordPress's general lookup this pass is
explicitly bounded to reviewed, stored paths.

Regression coverage: `cargo test --test legacy_links --test source_permalinks`
uses local synthetic WXR and SQL, the real CLI, a restarted router, canonical
and numbered-page precedence, UTF-8 paths, stale plans, visibility changes,
ID remapping, idempotence and removal.

Fixtures in `tests/fixtures` are manufactured, not user data. The tests compare WXR tags to the pinned PHP exporter, import nested records and a real locally generated PNG, verify private handling, rollback, remapping and repeated imports, and parse the emitted XML before a second import. They do not certify loading the result in the upstream PHP importer.
