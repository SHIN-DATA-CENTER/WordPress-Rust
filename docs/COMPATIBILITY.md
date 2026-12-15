# WordPress 7.2 compatibility ledger

Baseline: [WordPress 7.2 source](https://github.com/WordPress/WordPress/tree/7.2), [official releases](https://wordpress.org/download/releases/), [REST reference](https://developer.wordpress.org/rest-api/reference/), [REST authentication](https://developer.wordpress.org/rest-api/using-the-rest-api/authentication/). This is a behavioral reimplementation, not a PHP interpreter. **No claim of complete conversion, production readiness or full WordPress compatibility.**

| Area | Native implementation in this branch | Gaps |
|---|---|---|
| Installation, persistence | CLI or setup-key form, SQLite WAL, per-site file, consistency checks and online backups | Not MySQL/MariaDB storage compatible; do not point it at an existing database |
| Login, roles | Argon2id, opaque cookie sessions, REST nonce, revocable scoped-to-user application passwords, five built-in roles, operator-initiated reset, subscriber registration and session revocation | No WordPress cookie or password migration, recovery email or custom capabilities |
| Posts, pages | Publish, draft, pending, private, scheduled, trash, author, slug, featured image, taxonomy, revision and autosave records | Partial permalink and REST query semantics; no protected post passwords, parity with custom post types or full Gutenberg editing |
| Terms and comments | Categories, tags, relationships, moderation, public reply form | No custom taxonomy registration, pingbacks, moderation email or full anti-spam pipeline |
| Media | JPEG, PNG, GIF, WebP image upload, MIME checks, bounded dimensions, re-encoding and thumbnail variants | Image-only, static first frame, no EXIF preservation, no video or PDF support; uploads are public |
| Admin, themes | Rust-rendered shell, browser JS client, opt-in [official Gutenberg components](BLOCK-EDITOR.md) and two native CSS themes, [TypeScript/JS Theme API v1](THEMES.md), validated Rust layouts, trusted browser assets, CLI install/rollback, admin switching; basic settings and user administration | Not the complete WordPress UI, full block editor, customizer, theme.json pipeline or package updater |
| Public site | Archives, nested pages, search, [permalink settings and slug redirects](OPERATIONS.md), feeds, sitemap, robots directives, basic dynamic blocks and query loops | No full rewrite engine, translated catalogues or general dynamic block parity |
| REST | wp/v2 subset including authenticated block metadata and previews, _fields, selected _embed, pagination and application-password auth | Not schema-identical; not all filters, routes, errors, headers or complex field shapes |
| Scheduling and CLI | Runs every 30 seconds during serve; manual cron and backup commands | No general PHP callbacks, arbitrary plugin jobs or WP-CLI drop-in compatibility |
| Multisite | Separate SQLite files and paths at /sites/{slug}/ | No cross-site identities, domain mapping, shared plugins or network admin |
| Existing theme migration | [Offline theme converter](THEME-CONVERSION.md) for structural block layouts, basic classic tags, styles/tokens and local raster/font assets, generating TS or JS and an installable package | Partial layouts only; unhandled dynamic behavior and hooks require manual implementation. Not a general PHP transpiler. |
| Extensions | PHP distribution retained unchanged for reference only; no PHP execution | PHP plugins, themes, hooks and shortcodes require separate native implementations |
| Migration | Native SQLite backups, [WXR 1.2 import/export](MIGRATION.md), [offline MySQL/MariaDB dump import](MYSQL-IMPORT.md) with revisions and opt-in settings, dry run, local image import, ID and relationship remapping | No live MySQL/MariaDB backend, media outside supported image types, zero-loss differential fidelity and actual PHP import validation pending |

## Verification and next work

The live smoke test covers CLI install and refusal to overwrite an existing site, login, admin nonce, JSON creation, HTML rendering, restart persistence, online backup and refusal to overwrite a backup. Syntax checks alone do not verify browser interactions. HTTP integration tests cover role boundaries, nonce enforcement, the publishing lifecycle, revision restoration, settings, nested URLs, public feeds, isolated site paths, uploads, comment moderation and one-use password recovery. Synthetic WXR round-trip tests additionally verify XML fields against the bundled 7.2 exporter, migration rollback, local images, disabled authors and private handling. Priorities: expand REST and role tests, theme contracts, and fixture-based comparisons. Keep official PHP files unchanged and all work on the port branch.

Do not run the upstream PHP scripts through the Rust listener or expose repository files. The development server deliberately only binds loopback. Use manufactured content for testing; imports and backups need separate integrity and privacy checks.
