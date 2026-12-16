# Import a WordPress MySQL or MariaDB data dump

Classic sidebar settings are not imported here. You can separately [stage selected widget areas as draft patterns](WIDGETS.md) after migrating content.

This is an **offline content migration** into the native SQLite format, not live MySQL storage support. It reads one existing, local UTF-8 export. It never connects to a source server, executes dump SQL, evaluates PHP serialization, downloads files, or starts WordPress. Start with an empty disposable site; do not try it first on your only copy.

## Input

Use a privately stored, consistent data-only export from a single site. For a standard network see [explicit blog selection](#select-one-public-multisite-blog). Ask for **complete INSERTs** with column names, ordinary string and numeric literals and normal MySQL backslash escaping. See the [MySQL mysqldump documentation](https://dev.mysql.com/doc/refman/8.4/en/mysqldump.html) and [MariaDB dump reference](https://mariadb.com/docs/server/clients-and-utilities/backup-restore-and-import-clients/mariadb-dump). The reader also accepts multi-row VALUES and the exact implicit column order in the checked-in [WordPress 7.2 schema](https://github.com/WordPress/WordPress/blob/7.2/wp-admin/includes/schema.php). For schemas with extensions or other versions, use explicit columns.

- Supported tables: `posts`, `postmeta`, `terms`, `term_taxonomy`, `term_relationships`, `termmeta`, `comments`, `commentmeta`, selected `users` identity fields and selected `options`. Use the same prefix for all of them. Explicit post rows must contain at least ID, type, status and the password column so that protected records cannot accidentally be published.
- Prefer a minimal export. Never put a dump in the repository: it may contain account hashes, personal information, API keys, sessions and private material even when this reader discards those columns. Post, comment and term metadata can itself be sensitive and is preserved as inert data. Protect the destination and any later WXR exports as carefully as the source.
- Supported CLI input is UTF-8 or [one gzip member](MIGRATION.md#compressed-cli-input), up to **64 MiB** before and after decompression, 200,000 recognized table rows, 8 MiB per retained value plus the [WXR](MIGRATION.md) document and media limits. Keep enough memory for the dump, mapped rows and intermediate XML. No multiple databases, network-level multisite merge, custom SQL expressions, sql-mode emulation, binary blobs, hex constants or general DDL support. Comments and common schema/session wrappers are skipped; unknown table INSERTs are counted and never executed. Unsupported syntax aborts.

## Read-only InnoDB capture

For a stock **single site**, `mysql-capture-query` prints a SQL program for
review. It does not open a database, contact a network, run an external client
or require a local Rust site. This is an alternative to an unrestricted data
dump. The captured file contains framed data, **not executable SQL**.

1. Use a private directory outside the document root. Create new, protected
   files only. For example, in a fresh POSIX directory with `umask 077` and
   `set -C` (no clobber), generate the reader:
   `wordpress-rust mysql-capture-query --prefix wp_ > reader.sql`.
2. Review the reader. Use a separate, authorized **read-only** database client
   and the intended source database. Do not run this against a live site as
   part of a test. Work with a consistent isolated copy. Do not allow concurrent
   schema or engine changes. The source must expose the ten tables listed above
   as InnoDB base tables. The prefix is literal ASCII letters, digits and
   underscores, at most 46 bytes. The session uses a
   [read-only, repeatable-read snapshot](https://mariadb.com/docs/server/reference/sql-statements/transactions/start-transaction)
   and the client must stop on errors. Never put passwords or tokens on the
   command line. The [MariaDB client](https://mariadb.com/docs/server/clients-and-utilities/mariadb-client/mariadb-command-line-client)
   accepts `--batch --raw --skip-column-names --default-character-set=utf8mb4`.
   Read `reader.sql` on standard input. Save **only standard output** to a new
   private file such as `source.wpr`. Do not use verbose or continue-on-error
   options. Reject any failed client run or warnings; do not repair a partial
   capture by hand. No client connection is made by this project.
3. On a new, isolated Rust site, review counts, withheld items and local bytes
   with `wordpress-rust import-mysql source.wpr --prefix wp_ --uploads uploads --dry-run`.
   Omit `--uploads uploads` when there is no trusted local copy. Optional
   `--settings` follows the same fresh-site restriction as a regular SQL dump.
   When reviewed, repeat with only `--dry-run` removed, then run
   `wordpress-rust audit-import mysql source.wpr --prefix wp_ --uploads uploads --strict`
   with the same settings/media flags. Keep the original data and a rollback
   copy until cutover checks pass.

**Private data**: The reader selects content (including drafts and protected
bodies), post/term/comment metadata, commenter identities, author logins and
display names, and supported options. Such records can themselves contain
personal data or plugin secrets. Restrict access; never publish, log or commit
the capture. Hex is transport encoding, not encryption. User passwords, activation
keys, user email, usermeta, comment IPs and agents are not selected. A protection
flag replaces the post password. Plugin tables, widget options, serialized theme
settings (including implicit custom-logo selection), site network records and
unrecognized options are outside this projection. Use a separate reviewed
export for network, widget or plugin-inventory workflows.

The parser requires the declared prefix, all ten ordered sections, contiguous
row ordinals, SHA-256 per row, matching counts and a final completion marker.
It rejects malformed UTF-8, unsupported control bytes and non-InnoDB captures
before applying records. Checksums catch accidental corruption; they do not
authenticate a source. The same 64 MiB ceiling applies to the capture (including
hex framing) and its internal literal representation; large values must also
fit the source's SQL packet limit. Use a regular reviewed dump instead for
larger projections that fit that format. The source needs UTF-8 conversion,
window functions and SHA2. Tested against MariaDB Embedded 11.8.9, **not**
Oracle MySQL or a remote client/transport.

### Reproduce the MariaDB drill

`tests/mariadb-acceptance.mjs` is opt-in. On Linux, use Node 24.4 or later, an
unprivileged test user and a trusted MariaDB prefix containing
`bin/mariadb-install-db`, [`bin/mariadb-test-embedded`](https://mariadb.com/docs/server/reference/product-development/mariadb-internals/using-mariadb-with-your-programs-api/libmysqld/mariadb-test-and-mariadb-test-embedded),
the server and its support files. On Debian 13 these come from the server core,
client core, client and test packages. Set `WPR_MARIADB_PREFIX` to that prefix
and optionally `WPR_MARIADB_LIB` to a matching private library directory inside
its `lib/`. Run `cargo build --locked` and
`node --test tests/mariadb-acceptance.mjs`. Use `WPR_BIN` to choose another
verified test binary.

The test checks the pinned 7.2 schema file hash, extracts ten **DDL strings**
without PHP, and initializes a new private data directory with network, sockets
and local-file loads disabled in the embedded query process. It checks
collation-sensitive option uniqueness, transaction rollback, repeat reads
across restarts, Unicode, time zones, comments, parent links, revision and media
handling, private markers and unsupported-engine refusal. It compares a dry
run, strict audit, retry, public page and REST output on an isolated loopback
Rust process. These checks do **not** test PHP applications, client connection
settings, actual site content, concurrent DDL or a live storage adapter.

## Select one public Multisite blog

For a standard **post-MU, single-network** installation use a restricted offline export with one blog's content and the matching directory and user rows. This is a **one-blog transfer**, not live database access, account sign-in synchronization, domain mapping or a network merge. Prefer a dump limited to the required records. Keep it private. Never use real user or site data in automated tests.

Set `WP_DATA_DIR`, `WP_SITE` (for the destination subsite only) and `WP_ORIGIN` to an isolated, initialized test destination. `--prefix` is the **network base prefix**, not the blog-specific prefix. Choose the numeric ID in the source `blogs` table. In this example ID 3 uses `wp_3_posts` but `wp_users`, **not** `wp_3_users`. The main blog, ID 1, uses `wp_posts`. This follows [wpdb::get_blog_prefix](https://developer.wordpress.org/reference/classes/wpdb/get_blog_prefix/), the [7.2 network table schema](../wp-admin/includes/schema.php) and the default [upload directory logic](../wp-includes/functions.php). An installation using legacy `ms-files.php`, custom table routing, network aliases or different home/site addresses requires separate review.

```text
wordpress-rust import-mysql private.sql --prefix wp_ --blog-id 3 --settings --source-permalinks --uploads /private/uploads/sites/3 --dry-run
wordpress-rust import-mysql private.sql --prefix wp_ --blog-id 3 --settings --source-permalinks --uploads /private/uploads/sites/3 --apply-blog PLAN_SHA256
wordpress-rust audit-import mysql private.sql --prefix wp_ --blog-id 3 --settings --source-permalinks --uploads /private/uploads/sites/3 --public-paths --strict
```

* **Explicit selection:** include the matching `blogs` row with `blog_id`, `site_id=1`, `domain`, `path`, `public=1`, and `archived`, `mature`, `spam` and `deleted` all zero. Both `home` and `siteurl` must be ordinary matching HTTP(S) addresses for that blog. Non-public, archived, flagged, contradictory and missing identities are rejected, not silently published. Source URL override is disabled. A recognized network directory at the supplied base prefix also requires explicit selection when a numbered subsite prefix was supplied by mistake. A dump without the directory cannot prove its network of origin.
* **Shared bylines, not credentials:** include the selected posts' `post_author` and comments' `user_id` columns. Retain only shared user rows referenced by those records (including revisions). Supply `ID`, `user_login`, `display_name`, `spam=0` and `deleted=0`; supply `user_nicename` for author permalinks. The selector skips unrelated users, duplicate mappings are refused, and no global email, password, user metadata or privilege is copied. Existing comment bylines and comment emails are separate and remain sensitive. Imported authors use non-signing-in placeholders in this destination only. See `network_referenced_users`.
* **Local uploads:** point directly to the selected blog's private copy, for example `uploads/sites/3`. The default source URL adds `/sites/3` to the uploads base for a subsite. Provide an explicit, correct `upload_url_path` base in the source options if the site's origin differs from that URL. The main site does not append this suffix. No directory discovery, network requests or copying other blogs' uploads.
* **Review required:** with `--blog-id` the default is a rollback preview, even without `--dry-run`. Review counts, missing files and public statuses. `--apply-blog` accepts only the matching `blog_plan_sha256`. The digest binds the uncompressed dump bytes, prefix, chosen blog, relevant flags, upload-directory argument, resolved destination database name, target address, counts, source mappings, selected post state and stored original media bytes after processing. It is a change detector, not a signature or whole-site fingerprint. Keep writers stopped and the pre-import backup until acceptance. Changing the source or destination may require another preview. Use settings only on an empty site; omit `--settings` when checking or retrying a populated destination.
* **Follow-up:** use the same `--prefix` and `--blog-id` with `audit-import mysql`, `import-comments mysql` and `import-redirects mysql`. Append/redirect commands retain their separate `--apply` review procedures. The widget and plugin-inventory readers are separate: when appropriate give them the actual selected table prefix (e.g. `wp_3_`), not a blog selector. The size and row limits still apply, including examined global rows. This does not evaluate network plugins, transfer network settings, apply shared roles or validate unknown plugin tables.

`cargo test --locked --offline --test multisite_import` uses three synthetic blogs, colliding post IDs, a reordered user insert, a private record, an archived site, independent bylines, drift and local image changes.

## Optional source permalinks

A dump normally contains no canonical `link` for each item. By default the
importer maps known numeric links and media, not arbitrary pretty URLs. For
a complete single-site export using **core** rewrites, first check the old
site's known URLs and then try this on a disposable empty site:

```text
wordpress-rust import-mysql export.sql --source-permalinks --dry-run
```

Use the same prefix, source URL and upload flags as for the real trial below.
This switch is independent of `--settings`. It uses the **source** post ID,
stored local `post_date` (never the server clock or a GMT substitute), original
slug, first category by numeric term ID plus its parents, and public author
`user_nicename` as needed. The additional author slug projection is used only
in this mode and never substitutes a login. It does not import passwords.
Hierarchical pages use original parent IDs, even if a parent occurs later in
the dump. The original base path and trailing-slash convention are respected.
See [get_permalink](https://developer.wordpress.org/reference/functions/get_permalink/),
[get_page_link](https://developer.wordpress.org/reference/functions/get_page_link/)
and [the pinned source](../wp-includes/link-template.php).

- Review `source_permalinks_indexed` (candidates, not hits),
  `source_permalinks_unavailable` (eligible posts/pages lacking reliable
  components) and `source_front_pages_skipped`. Only public unprotected posts
  and pages qualify. The site root is deliberately never remapped.
- Selected links pass through [the existing WXR resolver](MIGRATION.md#which-urls-are-updated).
  Review `content.content_urls_rewritten` and `content.ambiguous_urls`; conflicting
  targets stay unchanged. Fragments are kept. No query suffix guessing, GUID
  fallback, source rewrite rules, plugin filters or HTTP requests. This changes
  links in imported content; it does not create server-wide redirects.
  For visitors with old bookmarks, separately review [inbound redirects](MIGRATION.md#reviewed-inbound-redirects)
  after import. This optional step uses the same complete source row requirements.
- The [native permalink subset](OPERATIONS.md#permalinks) must be present in
  the dump, use whole segments, and end in `%postname%` or `%post_id%`. Incomplete
  or unsupported structures are refused in this mode. URL components must
  be simple alphanumeric, hyphen or underscore slugs (also percent-encoded
  UTF-8). Paths are limited to 64 ancestors and 4096 bytes per absolute URL;
  the derived URL index is limited to 16 MiB. Do not rely on partial term
  data, custom redirects or guessed aliases.
- Compare a representative set of source and target paths after a real
  isolated trial. Re-importing an already imported item will not rewrite
  its contents. Start with a fresh site or restore a verified pre-import
  backup if the first trial omitted this option.
- `cargo test --test source_permalinks` covers an actual CLI dry run,
  ID collisions, local/GMT date boundaries, conflicting targets, public
  HTTP rendering with synthetic rows.

A repeated normal import intentionally leaves already mapped posts alone. To bring over
later comments without replacing posts or moderation decisions, use a new export
including the corresponding post rows, and the [reviewed comments pass](MIGRATION.md#later-comments).
Use the original prefix and source URL. For local times this pass prefers the source
SQL time zone. A missing post row, revision-only parent or transient parent is rejected.

## Procedure

1. Choose a protected, empty `WP_DATA_DIR`, initialize with `WP_EMPTY=1` and your own admin credentials. Set `WP_ORIGIN` to the intended local review URL. Stop other writers, and make a separately protected backup.
2. Keep an offline copy of the old uploads tree. Do not run code from the original site.
3. Compare report counts with the source inventory. Review missing relationships and references, unknown statuses, private fallback, skipped tables, and each rejected setting. Fix discrepancies on a fresh site before proceeding.

```text
wordpress-rust backup initial.sqlite
wordpress-rust import-mysql site.sql --prefix wp_ --uploads LOCAL_UPLOADS --settings --dry-run
wordpress-rust import-mysql site.sql --prefix wp_ --uploads LOCAL_UPLOADS --settings
wordpress-rust check
wordpress-rust serve
```

- Omit `--uploads` if unavailable; attachment records without usable supported local files stay private. With files present, [inherited attachment visibility](MIGRATION.md#inherited-attachment-visibility) still applies; check `content.inherited_made_private` before cutover. Source identity is the old `home` URL, then `siteurl`. Use `--source-url https://old.example.test` if absent. Keep the same source URL for subsequent batches.
- `--dry-run` performs the writes in a transaction and rolls them back, including revisions, metadata, images and settings. A failed run rolls back too. Without `--settings` a rerun skips previously imported records by source and ID; it does not update content or backfill earlier missing files. For pending private originals see [reconcile-attachments](MIGRATION.md#recover-missing-originals). Use a fresh verification copy if the source changes.
- `--settings` is opt-in and refuses destinations with existing posts. It considers site name, description, the [privacy-policy page](OPERATIONS.md#privacy-policy-page), front page and posts page, supported permalinks, default category, reading counts, week start, timezone, supported language and date/time formats, and search-engine preference. It **never** replaces the destination URL, login, active theme, administrator email, account registration policy or credentials. Source users become disabled subscriber identities. Account passwords, roles, activation keys, sessions and user metadata are not migrated. Verify identity separately before assigning access.
- Published content, drafts, pages, sticky flags, media association, taxonomy hierarchy, threaded comments, post revisions, shared blocks and basic navigation are reviewed through the WXR data path. Autosave history becomes ordinary revision history; existing working copies are not overwritten. Newly imported revision bodies and excerpts use the same known local link destinations as the current post, not arbitrary string replacement. Check their mappings and, optionally, settings with [the read-only audit](IMPORT-AUDIT.md#sql-history-and-settings) before allowing edits. Protected posts lose their cleartext password and stay private. Auto-drafts, cached previews, privacy requests and font records are omitted. Saved templates, parts and global styles are imported privately for [administrator review](SITE-EDITOR.md#importing-saved-edits), never applied automatically even with `--settings`. This does not convert theme/plugin logic, plugin tables or every embedded link. Standard block reference IDs are remapped; unresolvable IDs become zero and are counted.
- `--settings` also reads [category and tag bases](OPERATIONS.md#custom-category-and-tag-bases). Invalid fields are reported under `unsupported_settings`. A route collision declines the requested base pair together; default links remain available. Inspect the dry run before applying. The importer does not install rewrite rules or activate extensions.
- [Comment threading and paging](COMMENT-THREADS.md) settings are included only with `--settings`. Invalid depths and unbounded page sizes are reported instead of installed.
- Discussion preferences include `default_comment_status`, `comment_registration`, `close_comments_for_old_posts`, `close_comments_days_old` (0–36,500) and [reply/page controls](COMMENT-THREADS.md). If an enabled age limit has an explicitly invalid duration, both settings are reported unsupported rather than silently enabling the default. Destination moderation policy and guest name/email requirements stay in effect.
- With `--settings`, validated [image dimensions and thumbnail crop](OPERATIONS.md#image-size-settings) are applied inside the import transaction **before** processing local uploads. Invalid values are reported and left at destination defaults. A dry-run or failed import rolls back the policy and files together.
- When `--settings` is selected, explicit `site_icon` and `site_logo` options resolve through the imported attachment map. Pending or private files, nonimages and icons that are not square and at least 512 × 512 are skipped and reported. When `site_logo` is absent, [the pinned site-logo filter](../wp-includes/blocks/site-logo.php) falls back to `custom_logo`. This importer checks only the [active source stylesheet's](../wp-includes/theme.php) `theme_mods_STYLESHEET` row. An explicit `site_logo` wins, even zero. The fallback projects only an integer or canonical decimal ID; it never installs theme code, selects a theme or imports other modifications. A bounded scalar/array reader refuses objects, references, duplicate keys and ambiguous data. Review `site_logo_source: theme_mods` with `applied_settings` and `unsupported_settings`. A malformed active row, inaccessible attachment or ambiguous selection is not used as a logo. No active stylesheet match means no inferred assignment. Older `mods_NAME`, arbitrary theme paths and unsupported formats require manual selection in [Settings](OPERATIONS.md#site-logo-and-icon).
- A valid source `timezone_string` (or numeric `gmt_offset`) is used to interpret local-only timestamps even without `--settings`. If neither exists, set the destination timezone before importing. Missing GMT and local dates on a scheduled post cause private quarantine, not immediate publication. Invalid or ambiguous source timezone information can abort the transaction. [Time semantics](OPERATIONS.md#timezones-and-publication-dates).
- Verify homepage, representative permalinks, author attribution, images, comments, access controls and draft/revision privacy in the isolated copy. To revert, stop the test process and use a clean separate data directory with the verified initial backup, without stale WAL files.

The importer applies the same [targeted URL mapping](MIGRATION.md#which-urls-are-updated) as WXR for known numeric links and supported attachments. Without per-post canonical source URLs, review old pretty permalinks separately. It does not modify arbitrary URLs in serialized options or metadata.

Tests use only the synthetic `tests/fixtures/wordpress-7.2.sql` plus a generated local image. They check the pinned schema, CLI, rollback, repeated imports, collision remapping, anonymous pages, authentication isolation and revisions. They do not validate a real user's database or guarantee an identical migration for arbitrary exports.
