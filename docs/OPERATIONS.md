# Native site operations

## Site Health

After a rehearsal import, restore or configuration change, sign in as a site administrator and open **Site Health** (`/wp-admin/site-health.php`). The **Status** and **Info** tabs are rendered in Rust, work without JavaScript and use the administrator's language (English or Japanese). They mirror the purposes of the [WordPress Site Health screen](https://wordpress.org/documentation/article/site-health-screen/), not the complete set of PHP, hosting, update, REST or connectivity tests.

Run `wordpress-rust site-health` with the same `WP_DATA_DIR`, `WP_ORIGIN` and optional `WP_SITE` as the server. Standard output is one JSON object with the highest `status`, a `tests` array of `{test,status,affected}` records and aggregate `info`. No paths, URLs, post content, account identifiers or plugin names are included. `site-health --strict` also exits nonzero on `critical`, but still prints the report. Operational failures (missing site, archived site, unreadable registry, unsupported schema) fail without a partial report. A successful non-strict exit indicates that the inspection ran, **not** that the site passed. No results are cached.

| Test | Severity when affected | What is counted |
|---|---|---|
| `site_url` | Critical | Saved home/site URL options that do not match the configured origin and site path, ignoring trailing slashes. |
| `front_pages` | Critical | Invalid static front page or posts page assignments. The posts page is optional; when chosen it must be published and distinct. |
| `scheduled_events` | Critical | Scheduled records more than five minutes overdue in UTC. Compare [7.2's event checks](../wp-admin/includes/class-wp-site-health.php). This looks at native scheduled posts only, not PHP jobs. |
| `theme_fallback` | Recommended | Selected theme unresolved, with the built-in fallback in use. |
| `public_originals` | Critical | Public attachments without a nonempty original in local storage. |
| `pending_imports` | Recommended | Private, marked imports still missing originals. Use [reviewed recovery](MIGRATION.md#recover-missing-originals). |
| `image_sizes` | Recommended | Public, stored images missing one or more standard size rows, counted once per image. Use [Rebuild missing sizes](REST.md#attachments-and-missing-sizes). |
| `featured_images` | Recommended | Published entries whose featured media no longer resolves to a public local image. |

Each report reads one SQLite snapshot. It never runs cron, changes a setting, contacts an external service, decodes an image or repairs a file. It is not an integrity check, malware scan, backup verification or proof of production readiness. Use `check` separately for SQLite consistency and test restoring an independent backup. The CLI only inspects the selected active site, never the whole network.

## Single-site restore drill

A native database snapshot includes media bytes, options, installed theme and plugin manifests, private content **and credentials**. A WXR export, an SQL dump from WordPress or a content bundle is not a substitute. Use a private **local** disk and new filenames; do not put backups in the served tree. Avoid shared/untrusted writable folders, mapped drives and concurrent file operations. On Unix new files use mode 0600 and new directories 0700; on Windows prepare private ACLs on the parent first.

```text
wordpress-rust backup /private/drills/closed.sqlite
wordpress-rust verify-backup /private/drills/closed.sqlite --expect BACKUP_SHA256
wordpress-rust restore-backup /private/drills/closed.sqlite /private/drills/rehearsal --dry-run
wordpress-rust restore-backup /private/drills/closed.sqlite /private/drills/rehearsal --apply PLAN_SHA256
```

1. Only `backup` uses the current `WP_DATA_DIR` / `WP_SITE`. It takes a committed snapshot with [SQLite's online backup API](https://www.sqlite.org/backup.html), checks it, and prints a SHA-256. Keep the digest in a separately protected record; it is not proof of authorship. Stop heavy writes for a predictable backup window. Do not copy a live `.sqlite` file with a file manager.
2. Use only a **closed, trusted, standalone** native backup created by an operator. `verify-backup` checks required current-schema definitions, foreign keys, integrity, identity of the source bytes and an optional recorded digest; its JSON includes counts, not names, URLs, or credentials. It refuses journal/WAL/SHM neighbors, symbolic links, views, triggers and non-native schema versions. [Immutable read-only mode](https://www.sqlite.org/uri.html) assumes the file cannot change; never point it at a running site or remove sidecars to pass a check. Make a fresh proper backup instead. The command is not an arbitrary-file sandbox, a malware scan or a media decoder.
3. `restore-backup` defaults to a no-write plan. Review the source digest and inventory, `expire_on_restore` counts and exact target you supplied. The **plan** digest binds that snapshot to the new destination. Changing either requires another review. These two offline commands do not consult server settings, start a site, install anything, accept existing output or overwrite an old database. Only active root sites with matching root URLs can be restored here. For networks, archive state and subsite mappings use the complete `network backup` / `network verify` workflow instead. A restored root is not a complete network.
4. A matching `--apply` stages the copy privately, verifies it, invalidates sessions, application passwords, temporary post grants, password-reset markers and network-operator assignments **on the copy**, then rechecks the catalog and writes `main.sqlite` only for a successful drill. Login and post password hashes, site addresses and all editorial content remain sensitive. A failed operation can leave a partial file or a directory containing `pending.snapshot`: isolate it as carefully as the source, never serve or resume from it, and retry with a different unused name. Do not share or modify that directory while the command runs.
5. With the **new** directory selected via `WP_DATA_DIR`, `WP_SITE` unset and the original `WP_ORIGIN`, run `check` and `site-health`. Rehearse locally with the matching binary: sign in afresh, inspect important URLs, private content visibility, media and revisions. Reissue any needed application credentials and review grants separately. This tool performs no traffic cutover, rollback of the live database, URL migration or plugin execution.

## Native DB upgrades

New installs start on schema 4. A v1, v2 or v3 database from an earlier **Rust** build is not silently modified by HTTP, check or import. Stop **all** writers and the server before upgrading. Run `wordpress-rust upgrade-db /private/path/before-v4.sqlite` with the correct `WP_DATA_DIR` and `WP_SITE` for each existing site, using a separate new filename for each. This is **not** for a MySQL dump or a PHP WordPress database. The command creates and checks a private SQLite snapshot before applying the migration in a transaction; existing destinations and unknown versions are refused. Run `wordpress-rust check` and inspect a local preview before resuming writes. For rollback, keep the upgraded DB and its sidecars intact, restore a copy of the verified snapshot into a fresh private data directory and run the matching old binary. Keep backups protected like credentials.

Schema 4 adds one nullable [footnote snapshot](BLOCK-EDITOR.md#footnotes) to each revision and autosave. A site already on schema 3 uses [ADD COLUMN](https://www.sqlite.org/lang_altertable.html#alter_table_add_column) without rebuilding posts. Existing history gets no fabricated metadata. A modified native revisions table requires manual review.

Schema 3 scopes page names to their parent. The [SQLite table rebuild](https://www.sqlite.org/lang_altertable.html#making_other_kinds_of_table_schema_changes) retains IDs, the deleted-ID high watermark, relationships, passwords, grants and revisions. Custom post table definitions, extra indexes or triggers are not supported. Existing slugs are deliberately **not renamed**: the upgrade cannot distinguish an intentionally suffixed name from an older import's collision. Review old URLs before choosing to rename affected pages. A fresh trial import into a new site can compare both paths without modifying your old site.

## Protected posts and pages

Use the editor's password field or send a `password` string (12+ characters) on an authenticated REST save. Omit the key to retain the current password; send an empty string explicitly to remove it. Private visibility or sticky status cannot be combined with a password. Edit-capable users may view the content. A visitor submits the form at the article URL; the server stores an Argon2id hash and grants one article for an hour using an opaque, HttpOnly cookie. Opening another protected article replaces the active grant in this browser. Password rotation or removal revokes previous grants. Five failures pause new attempts for this post for five minutes; still apply perimeter rate controls.

The title, URL, author and taxonomy remain discoverable. The archive and public REST view withhold body and excerpt from locked readers. Search, feeds and dynamic query blocks omit protected content; associated comments require access. **Media URLs remain public**. This mode is for casual access control, not confidential documents. Passwords are never returned in REST or accepted as query parameters, and WordPress PHP cookies are not imported. See [migration notes](MIGRATION.md) before using WXR.

## Accounts

```text
wordpress-rust user list
wordpress-rust user create LOGIN EMAIL ROLE
wordpress-rust user set-password LOGIN
wordpress-rust user revoke LOGIN
wordpress-rust user reset-link LOGIN
```

`create` and `set-password` read `WP_USER_PASSWORD` from the current process environment. Set it for that invocation only and clear it afterwards. Passwords need at least 12 characters. The roles are administrator, editor, author, contributor and subscriber. Reset or role changes revoke existing sessions and application passwords. `user revoke` invalidates sessions, reset links and application passwords without changing the password.

`reset-link` prints a **secret, single-use URL** for a verified local operator. Do not paste it into logs, issues, screenshots or general chat. It expires in 15 minutes and a new link invalidates the previous one. Only its hash is stored. The service does not send email. A successful change invalidates all existing sessions, links and application passwords. Personal changes to email or password in the dashboard also require the current password.

### Isolated recovery capture

By default **Lost your password?** asks the user to contact the operator. For an isolated test service only, point `WP_RECOVERY_OUTBOX` at an **existing absolute private directory** when starting `serve` after installation. The service refuses overlapping site-data paths, non-direct paths and symbolic links/reparse points. Use a dedicated local disk, one service process and a trusted, non-public parent. On Unix restrict it to mode 0700 (new files use 0600). On Windows first set an owner-only ACL: new files inherit it and this build does **not** verify the ACL or detect mapped network drives. Keep the folder outside backups, cloud sync, static roots and log collectors. Remove the environment variable and restart to turn off capture.

1. Submit the login or email in the Japanese/English form at `wp-login.php?action=lostpassword` (also accepts the `retrievepassword` action). This follows the submitted `user_login` convention of [7.2 recovery](../wp-includes/user.php) but deliberately returns the same generic page for unknown, ineligible, throttled and captured requests. This is not a guarantee of identical response times.
2. Only the local operator can retrieve the randomly named JSON draft. Verify the recipient independently before using any draft. The site does **not** verify email ownership or send messages. The file contains a **live single-use secret** and address. Do not forward it automatically. The link uses the configured `WP_ORIGIN` and site prefix. **Never log query strings** on reset routes, including in a reverse proxy. Use only a private browser on the intended site. Dispose of expired drafts securely; the application never removes files.
3. No new draft replaces an active reset link (including operator links). A marker expires after 15 minutes. There are at most 12 active links per site for automatic capture, and no capture if the shared folder already has 64 entries. These limits are not rate limiting at the edge. The operator CLI can still issue a replacement at any time. A password or role change, successful reset, revocation or account email change invalidates an old link. Reissuing invalidates earlier drafts. A filesystem or commit interruption can leave an incomplete or inactive draft; check the actual form and request a replacement through the operator if needed.

Only unambiguous local Argon2id identities with a valid saved address qualify. Imported bylines and network operators receive no web draft. There is no mailbox integration, automatic delivery, verification of ownership, PHP recovery hook or live email test. The test-only `recovery_outbox` and `live` suites check the private fixture, configured site, literal binary startup and single use.

Public subscriber registration is disabled by default. When enabled in Settings, only subscriber accounts may self-register. No email ownership check is available, so use this in disposable testing only. WXR author placeholders are intentionally uncredentialed. A display name or a migrated email is not proof of account ownership.

To move imported bylines, [review the source, destination and plan digest](MIGRATION.md#reassign-reviewed-bylines). Do not sign in as, reset or grant permissions to a placeholder.

### Reviewing the user directory

In **Users** an administrator can search by name, username, slug or numeric ID, narrow by role, and sort by name, registration time or ID. The search term is in the admin page URL. Do not enter passwords, reset links or secrets. Search does not use email as a lookup column. Paging keeps the filters. Each role change shows the account, ID and old/new roles for confirmation; the optional native REST argument `wpr_expected_role` on a role update returns HTTP 409 if another administrator changed it first. After a successful role change the affected account's sessions, reset links and application passwords are revoked. This is a single-account operation, not a bulk change.

Administrator edit responses distinguish `wpr_account_kind` values `local`, `network_operator` and `imported_author`. A WXR/SQL placeholder still bearing the import-only marker is a byline, not a local account: role/profile edits, deletion, password changes and reset links are refused. This does not undo any manual credential changes made outside that state on an older installation. Review bylines with the migration commands above. The directory does not expose change controls for the signed-in operator or other protected network operators.

### Review local account removal

**Back up and verify the site first.** In Users, choose **Review account removal**, enter the new owner’s numeric ID and examine the accounts and counts. The owner must be able to edit every affected content type. Review nonpublic content, former paths and retained comments before proceeding. Have the owner save or export private work first. Only type the outgoing username and confirm if the result is intended. This is permanent. Undo requires a suitable backup.

- This is a narrow counterpart to [WordPress user reassignment](https://developer.wordpress.org/reference/functions/wp_delete_user/). A distinct local assignee (at least Author) is required. There is **no** option to delete the account's content. You cannot remove yourself, a protected network operator, the last administrator or an imported byline here.
- The account, local profile fields, sessions, reset grants and application passwords are removed. Content and ordinary revision authorship move in one transaction. Post versions advance to reject stale edits. Previously public, unprotected posts with author-dependent permalinks retain their former paths. Review these references separately if identity removal is required.
- **Private autosaves and template working copies never transfer.** If any exist, a current plan and explicit disposal acknowledgment are mandatory. The destination’s own copies are unaffected. A changed copy or assignment requires a fresh review.
- This is not a personal-data erasure workflow. Comment text, submitted names, addresses and links remain; only the account association clears. Previously published content, old paths, site metadata, backups and separately captured recovery messages can also retain identifying data. Complete any separately authorized privacy request before retiring an account.
- Admin REST: GET `users/ID?context=edit&wpr_reassign=NEW_ID&_fields=wpr_reassignment` under `/wp-json/wp/v2/`. For approved removal use DELETE `users/ID?force=true&reassign=NEW_ID&wpr_review=DIGEST`, taking `DIGEST` from `wpr_reassignment.plan_sha256`. Only add `wpr_discard_private=true` to confirm disposal when the report actually showed private copies. Legacy clients omitting the digest can still reassign accounts **without private copies**; use the reviewed flow to detect changed content. The digest binds the selection, source versions, working-copy set, site and actor, not an authorization grant.
- Repeat with `cargo test --test user_retirement --test role_matrix` and `node --test tests/admin-retirement.test.mjs` on disposable fixtures. Browser verification is separate.

## Privacy policy page

In **Settings**, use **Privacy policy page ID (0 = none)**. The [WordPress 7.2 setting](../wp-includes/option.php) is `page_for_privacy_policy` over `wp/v2/settings` and `wp_page_for_privacy_policy` in storage. Only administrators may assign an existing non-trashed page. The optional SQL `--settings` import maps the **source** page through its imported ID. It never assumes a numeric match.

A public, named, unprotected page gets a [privacy-policy link](https://developer.wordpress.org/reference/functions/get_privacy_policy_url/) on login/account forms, the default footer and the `{{privacyPolicyLink}}` theme slot. Titles are escaped as text. The link follows page URLs and is hidden for an unpublished or protected page and a page acting as the posts archive. Trashing or deleting the page clears the selection. Policy text is authored by the site owner, never autogenerated or uploaded.

## Local privacy requests

The [WordPress 7.2 request flow](../wp-includes/user.php) distinguishes pending and confirmed requests. The native alternative is **local signed-in consent**, not emailed links, anonymous claims or automatic fulfillment. Do not use it to infer control of a guest identity. Imported placeholders, linked child identities, application credentials and unsigned clients are not eligible. The approved scope is the selected site only.

- On **My profile → Privacy requests**, choose **View or refresh requests**. Existing profile edits and any freshly generated application key stay in place. **Request** either a personal report (`export`) or removal of the identity from eligible account comments (`anonymize-comments`). Review the scope before separately confirming. For the latter the author detaches, the comment text, dates, moderation, thread and metadata **remain**. No operation removes an account, all data, a guest record or a backup.
- Use the same signed-in session to **confirm**. The request expires 24 hours from creation or when the browser session ends, whichever comes first. Other logins for this account can see and withdraw the request but cannot confirm it. Withdrawal is possible until the operator commits. Active duplicate actions are refused. The site allows 12 new requests per account per rolling 24 hours.
- Both GET (last 50) and JSON POST at `/wp-admin/privacy-requests.php` require the account's cookie and `X-WP-Nonce` header, no query string. POST has exactly `operation` (`request`, `confirm`, `withdraw`) and `action`; include the original `request_id` for confirm/withdraw, and `retain_comment_text:true` for confirmation of comment anonymization. Responses omit emails, report paths, credentials, operator details, review proofs and other accounts.
- A local administrator still verifies identity and scope independently, lists confirmed requests, performs a dry-run, reviews withheld items and the destination, then supplies its digest. Use a separate empty location outside the site data directory. Keep the package private. No notification, download, dispatch, mail or automatic release takes place.

```text
wordpress-rust privacy requests --operator 1
wordpress-rust privacy export 42 --operator 1 /private/report42 --zip --request ID --dry-run
wordpress-rust privacy export 42 --operator 1 /private/report42 --zip --request ID --apply PLAN_SHA256
wordpress-rust privacy anonymize-comments 42 --operator 1 --request SEPARATE_ID --dry-run
wordpress-rust privacy anonymize-comments 42 --operator 1 --request SEPARATE_ID --apply SEPARATE_SHA256
```

The command rechecks the active session, identity, site, role and request under the database transaction. A digest for the existing off-line route **without** `--request` is not approval for this route, or vice versa. Those independent operator procedures remain available for requests verified out-of-band. Completed retries with the same request, operator and plan return old counts without applying changes or writing another directory. Only the database has atomic commit: if a filesystem write or commit fails, keep any new directory private, do not treat it as a completed request, check request status and use a fresh reviewed destination if still outstanding. The local ledger retains request ID, account, action, a one-way binding, timestamps and state; fulfillment also retains operator, digest and count. Account deletion cascades to its request rows; the separate anonymization receipts and backups follow their own policy. Expiry is computed even before a subsequent matching request records the expired state. No automatic pruning or legal retention policy is implied. The review queue refuses more than 500 currently confirmed, unexpired rows. `tests/privacy_requests.rs` uses synthetic local accounts; `tests/storage_contract.rs` checks that restored accounts must request and confirm again, leaving the original queue intact.

## Private account data export

This is an offline subset of the [WordPress personal-data exporter](https://wordpress.org/documentation/article/wordpress-privacy/), not an email service or a full legal-data inventory. Run it only as an authorized operator with direct database access. Verify identity and scope independently before creating or sharing a report. The operator ID is checked for a local administrator role but is **not** proof of identity.

```sh
wordpress-rust privacy export 42 --operator 1 /private/review-42 --dry-run
wordpress-rust privacy export 42 --operator 1 /private/review-42 --apply PLAN_SHA256
```

Choose a fresh directory under an existing, access-controlled, non-web-served parent outside `WP_DATA_DIR`. Keep both the plan digest and the report private. The preview reports only the selected ID, counts, skipped counts and a digest. Nothing is written by default. Application rechecks the site, operator, subject, destination and visible data from a read-only snapshot. A stale approval or existing target fails. No account records are changed. Unix directories and files are created with owner-only permissions; on Windows use a private parent with appropriate inherited ACLs.

Review **report.json**, the escaped and non-interactive **report.html**, and both hashes in **SHA256SUMS**. Treat missing files or a mismatch as incomplete. A local I/O error can leave partial files in that directory. The default is loose files. No public download URL, email, erasure, scheduled retention or third-party transmission is created.

- Profile: core account fields, native profile names and language. No credential material, reset links, sessions, application passwords, arbitrary plugin metadata or replacement of imported bylines with active users.
- Comments: approved or held records attributed to this local ID, with a matching or absent recorded email. Other accounts and guest comments are never selected by email alone. Mismatched attributions, spam and trash are withheld. Review comments and any user-authored text before handoff.
- Media: original URLs for public uploads attributed to that ID only. No bytes, private media or pending originals. Unattributed, guest, historic, reassigned, plugin and out-of-band records require a separate authorized review.
- Limit: 10,000 grouped entries including summary/profile or 4 MiB of field values; larger reports fail without a partial export. Each `WP_SITE` is separate.

### Private ZIP reports

For either account or guest export, put `--zip` **after the new directory name**
in both preview and apply commands. It is not available for anonymization.
A ZIP preview cannot approve loose files or vice versa.

```sh
wordpress-rust privacy export 42 --operator 1 /private/account-review --zip --dry-run
wordpress-rust privacy export 42 --operator 1 /private/account-review --zip --apply PLAN_SHA256
wordpress-rust privacy export-guest --operator 1 /private/guest-review --zip --dry-run < /private/review.json
wordpress-rust privacy export-guest --operator 1 /private/guest-review --zip --verified --apply GUEST_PLAN_SHA256 < /private/review.json
```

This writes two files inside a **new private directory**: `export.zip` and a
detached `SHA256SUMS` written last. Check the hash before use. The ZIP holds
only `export.json` and `index.html`, following the
[upstream entry names](https://developer.wordpress.org/reference/functions/wp_privacy_generate_personal_data_export_file/).
Their contents match the native loose files, with the same exclusions, escaped
HTML, row and field limits. The additional archive size limit is 32 MiB.
The file names and archive metadata do not identify a person.

The ZIP uses STORE, **not encryption**. Keep the directory outside the website,
protect access and verify the requester and each guest record before any
release. No web endpoint, public link, delivery, contact lookup or automatic
deletion is added. The CLI never prints the report. A failed write can leave
an incomplete private directory: do not send its contents.

## Reviewed guest comments

These are **separate, local** flows inspired by WordPress's [comment exporter](https://developer.wordpress.org/reference/functions/wp_comments_personal_data_exporter/) and [comment eraser](https://developer.wordpress.org/reference/functions/wp_comments_personal_data_eraser/). They never contact a visitor or look up all content for an email address. Mailing addresses supplied by unregistered visitors are unverified. Verify the person **and every selected comment** independently, including historic/reassigned records, before any export or change. Never infer ownership from a matching address or author name alone.

Use an existing parent directory with private permissions and a restricted local file outside the website and database directories. The command reads one JSON object from redirected standard input, **not** the process arguments, a browser or a terminal prompt. A synthetic example:

```json
{"email":"visitor@example.test","comment_ids":[10,11]}
```

```sh
wordpress-rust privacy export-guest --operator 1 /private/report --dry-run < /private/review.json
wordpress-rust privacy export-guest --operator 1 /private/report --verified --apply EXPORT_PLAN_SHA256 < /private/review.json
wordpress-rust privacy anonymize-guest --operator 1 --dry-run < /private/review.json
wordpress-rust privacy anonymize-guest --operator 1 --verified --apply SEPARATE_PLAN_SHA256 < /private/review.json
```

* Choose **one** operation according to the verified scope. The shell syntax above uses POSIX input redirection. Keep this file, digests, operator records, reports and backups private. `--verified` is the operator's attestation, not a built-in email challenge, identity proof or a grant of authorization.
* Supply one ASCII address (case-insensitive) and 1–256 distinct positive IDs, in up to 8 KiB. Every ID must be an unlinked ordinary approved or held comment with the same nonempty address, and no current local account may own that address. Ambiguity, a missing row, an account link, another address, a protected site or a non-administrator rejects the **whole** request. No inference is made about other comments. A reused address not listed in the request is not touched.
* The preview reports counts and a scoped digest only. It is bound to the operation, site, local operator, exact records, related comment metadata, language-dependent anonymous label and (for export) the new destination. Reordering the same IDs does not expand the scope. A fresh review is required after changes.
* Export uses the same three private files by default, or the [optional ZIP](#private-zip-reports) and detached checksum. It includes a site summary and only the selected guest's recorded author, address, website, date and comment text. It excludes profiles, attachments, discussion neighbors, parent posts and comment metadata. Review the actual text and audience before sharing; no delivery is performed.
* Identity removal is not full erasure. It clears the email and website and changes the author to Anonymous/匿名. It **retains** comment text, time, reply structure, visibility, annotations, older exports and backup history, which may still contain identifying details. The transaction records a scoped digest and completion count, never a request email in the receipt. The receipt remains pseudonymous, not anonymous. Reapplying the same approved request is a no-op. No rollback copy is generated: rehearse on a disposable copy and maintain a private pre-change backup. Run `cargo test --test guest_privacy --test privacy` with synthetic data to check the boundaries.

## Anonymize linked comment identities

Use this only for a verified request and an approved account on the selected site. This local CLI mirrors part of [WordPress 7.2 comment erasure](https://developer.wordpress.org/reference/functions/wp_comments_personal_data_eraser/). The preview makes no changes. Application is **irreversible** within the application. The operator must already have OS/database access. Neither `--operator` nor a digest establishes identity, authorization or consent.

```text
wordpress-rust privacy anonymize-comments 42 --operator 1 --dry-run
wordpress-rust privacy anonymize-comments 42 --operator 1 --apply PLAN_SHA256
```

1. Confirm `WP_DATA_DIR`, `WP_SITE` and `WP_ORIGIN`, the operator and the account ID. Review eligible, withheld and retained metadata counts. Handle any required private export or retention decision separately. Do not share the digest.
2. Only account-linked approved or held ordinary comments with matching or empty email qualify. This deliberately **does not** use WordPress's email-only selection. Guest comments, other people's accounts, mismatched addresses, spam, trash, non-comment types and imported placeholder accounts are not acted upon. A change to the account binding, site, locale, relevant comments or metadata invalidates a pending plan. Limits: 10,000 linked comments and 10,000 linked metadata rows per review.
3. Applying an approved plan sets the byline to `Anonymous` (日本語: `匿名`), clears the email and URL, and removes the user association in a single transaction. The native table stores neither IP address nor user agent. It does not remove comment bodies or attachments, alter thread positions, dates, moderation states or plugin metadata, or delete the user's account. Free text, plugin data, caches, backups and later imports may still contain identifying details and require a separate review.
4. A nonempty application records an internal digest, pseudonymous binding, operator ID, timestamp and changed count in `wpr_comment_privacy_receipts` in that transaction. A recognized retry reports `already_applied` and changes nothing, including later comments. Other requests require a fresh review. Keep access to the database and receipts restricted. The receipt is **not** a legal compliance record or a way to restore identities.

## Writing settings

**Settings** → **Default post format** preselects one of the ten [core post formats](../wp-includes/post-formats.php) in **new** editor posts. Editing existing posts retains the saved choice. Direct REST creation without a `format` remains standard. The settings field is `default_post_format`, where `"0"` means standard. Explicit changes maintain the `post_format` term relationship as well as the scalar, including a reset to standard. WXR export reconstructs a missing relation from the previous native scalar. Unknown imported format terms are not interpreted as native controls.

**Emoticons** is the `use_smilies` boolean, enabled by default. Rendered article text, excerpts, comments, feeds and attachment captions honor the [bundled core map](../wp-includes/functions.php) of 43 tokens. Boundaries are spaces, tabs, newlines, nonbreaking spaces or tag boundaries; normal words, HTML attributes, code, preformatted text and raw editor content are unchanged. The `:mrgreen:` image comes from this site; at most 4,096 such images are expanded in one pass. No emoji CDN, PHP filters or arbitrary images are loaded. SQL `--settings` recognizes both options.

`OPTIONS /wp-json/wp/v2/settings` describes fields and write arguments without exposing site values. The same schema appears in the route index with `context=help`. Reading and updating values still requires an administrator. `_fields` works on both reads and updates.

## HTTP and REST

See [REST client examples](REST.md) for discovery, filters, paging, linked resources, search, envelopes and method overrides.

- Submit `log` and `pwd` to `/wp-login.php`. The browser uses an opaque HttpOnly cookie. Authenticated REST requests additionally need `X-WP-Nonce`; the admin client gets its nonce from the authenticated shell. REST reads with only the cookie are deliberately treated as anonymous.
- To connect a trusted REST client, generate a named [application password](https://developer.wordpress.org/rest-api/using-the-rest-api/authentication/#basic-authentication-with-application-passwords) in **My profile**. Use the account username and application password with HTTP Basic over HTTPS. No browser cookie or REST nonce is required for that client. An application password has the account's REST permissions, not its own limited role, so use a dedicated account with the lowest role the client needs. Never use the interactive account password in a client script, or pass any credential in a URL.
- The server intentionally listens only on a loopback address. Set the exact public origin when testing behind a separately provisioned encrypted reverse proxy. Do not serve the checkout via PHP or as a static folder. This is a development build, not a hardened production deployment.

### Browser sessions

Use **My profile → Log out everywhere else** to end other active sessions
on this site without signing out of the current browser or submitting any
profile edits. An administrator can select **Users → Log out user** for
another account on that site, except a protected network operator. This
does not revoke application passwords, password reset links, network grants
or logins on other sites. For a wider revocation see the local CLI below.

This mirrors the target selection of WordPress 7.2's
[destroy-sessions action](https://developer.wordpress.org/reference/functions/wp_ajax_destroy_sessions/).
It accepts POST to the site's `/wp-admin/admin-ajax.php` with
`action=destroy-sessions`, a positive `user_id` and a browser cookie plus
the local session nonce in `X-WP-Nonce` or a POST field `nonce`. A query
string alone cannot authorize this action. The port uses an opaque local
nonce, not WordPress's PHP nonce algorithm. A successful response contains
the count of active sessions ended and whether the caller is the target,
never a session key or identifying device list. Application passwords cannot
perform this browser-only action. Already executing requests can finish;
new requests from a signed-out session require a new login.

### Managing application passwords

The owner can manage named credentials in **My profile** or through
[application-password endpoints](https://developer.wordpress.org/rest-api/reference/application-passwords/)
under `/wp-json/wp/v2/users/me/application-passwords`:

- `GET` lists metadata and `POST` creates a named credential. Set
  `name` (1–128 bytes) and optionally `app_id` (a UUID or empty string).
  The random secret is returned **once**; the database stores only a
  digest. A creation request that selects fields but omits `password`
  is rejected without creating a credential.
- `GET …/{uuid}` retrieves metadata, `POST`, `PUT` or `PATCH` updates
  `name` and/or `app_id` without rotating the secret. `DELETE …/{uuid}`
  revokes the credential and returns its prior metadata, never its secret.
  `DELETE` on the collection revokes **all** the current owner's application
  passwords and returns a count. The browser login is unaffected. Choose
  **Rename**, **Revoke** or **Revoke all application passwords** in the
  profile; the last two require confirmation.
- The above operations require the owner's browser session and nonce;
  other administrators cannot manage the owner's credentials. The only
  supported operation for a client using a named credential on these
  routes is `GET …/introspect`: metadata about **that authenticated
  credential only**, never a secret or another application's list.
- Treat `last_used` as approximate: successful use updates it at most
  once per day. Dates are in UTC. No client IP is recorded; `last_ip`
  is always null. `context=embed` omits usage and creation fields.
  `app_id` identifies a client, not a trusted role or a permission.
- Rotate by creating a second named credential, switching the client,
  then deleting the old one. `user revoke LOGIN` through the local CLI,
  role changes and password resets invalidate application passwords as
  well as interactive sessions. Credential labels here are local, and
  existing PHP hashes or WordPress browser cookies are not imported.

## Timezones and publication dates

The default is UTC. Change **Settings → Site timezone** or POST `{"timezone":"Asia/Tokyo","date_format":"Y年n月j日","time_format":"H:i","language":"ja"}` to the authenticated [Settings API](https://developer.wordpress.org/rest-api/reference/settings/). Use an [IANA identifier or a signed fixed offset](https://developer.wordpress.org/reference/functions/wp_timezone_string/), e.g. `America/New_York` or `+05:45`. A named zone follows regional offset changes using the locked [chrono-tz](https://docs.rs/chrono-tz/0.10.4/chrono_tz/) data; a fixed offset never changes. Timezone rule updates require a dependency update and rebuild. The REST index reports the zone and its current offset in hours.

- The post editor shows **site time**, not the browser's timezone. As in the [WordPress posts API](https://developer.wordpress.org/rest-api/reference/posts/), `date` and `modified` use site time. The `_gmt` variants use UTC. The same distinction applies to comments and post revisions. The native database and cron use UTC. Changing a timezone keeps scheduled instants fixed, but it can change a date-based URL or archive. Review links when switching.
- Input `date: "2025-01-01T00:00:00"` in Tokyo is `date_gmt: "2024-12-31T15:00:00"`. The API also accepts an explicit RFC 3339 offset. If both values are present, they must agree. A wall time occurring twice or not at all during a daylight-saving transition is rejected rather than guessed. Use an explicit offset or `date_gmt` to select a precise instant. A future publication date schedules a published post. UTC is used for RSS, Atom and sitemap instants.
- Local dates drive year/month/day archives, date permalink components, article bylines, comment timestamps, `core/post-date`, `core/archives`, `core/calendar` and latest-post dates. For a specific calendar month, include both `%year%` and `%monthnum%` in the permalink format and specify integer `year` and `month` block attributes. Settings include the first weekday, from Sunday (0) to Saturday (6).
- Archive URLs use `/2025/`, `/2025/03/`, `/2025/03/09/`, or the [date query](https://developer.wordpress.org/reference/classes/wp_query/#date-parameters) subset `?m=2025`, `?m=202503`, `?m=20250309`, `?year=2025&monthnum=3&day=9`. Add `&feed=rss2` or `&paged=2` to plain URLs. Month and day filters require the preceding components. Invalid dates, mixed aliases, partial times and unrelated object selectors return 404 rather than opening an unfiltered homepage.
- Weekly URLs use `?m=2025&w=1` or `?year=2025&w=1`. The script-free [Archives block](BLOCK-EDITOR.md#archives) also accepts a compact form value, `?wpr_week=202501`. Weekly keys follow [_wp_mysql_week](https://developer.wordpress.org/reference/functions/_wp_mysql_week/) and the **calendar** year, not ISO week-years. Monday uses the week containing January 4 as week 1. Sunday uses the first Sunday and other settings shift the date before Sunday numbering. A week straddling New Year is split by calendar year; `w=0` explicitly filters the first partial week instead of being treated as an absent filter. Switching the site's first weekday can change these links and their results.
- Supported [WordPress-style formatting](https://developer.wordpress.org/reference/functions/wp_date/) includes `Y y o m n M F d j D l N w W H G h g i s a A O P U z e T Z S c r L t` and backslash escaping. English and Japanese names are supported for date labels. This does not translate the whole dashboard or implement every PHP formatting token, calendar style or localization filter.

The tests in `tests/timezone.rs` exercise Tokyo midnight, a fractional offset, DST folds and gaps, a skipped civil day, dynamic blocks, WXR round trips, SQL settings and cron. No live site data is involved.

## Setup and login language

- On the first-install screen, choose English or 日本語 **before** entering the setup key. Switching language is a separate GET form; it never resubmits the credential fields. `/wp-admin/install.php?language=ja` selects Japanese. A successful install stores `WPLANG` from the submitted `language` field. The CLI equivalent is `WP_LANGUAGE=ja` during `install`; supported values are `en_US` (default) and `ja`. An unsupported value does not initialize a database. Existing sites continue to use Settings.
- The [login language selector](https://developer.wordpress.org/reference/hooks/login_display_language_dropdown/) is separate from site and profile settings. As in [determine_locale](https://developer.wordpress.org/reference/functions/determine_locale/), the login screen checks a supported `?wp_lang=ja` or `?wp_lang=en_US`, then a supported `wp_lang` cookie, then the site. A successful GET with a supported selection sets a session-only HttpOnly cookie. Here its path is limited to the specific site's login endpoint, not every page. Cookies are Secure for HTTPS origins. No third-party resources or language pack downloads are needed.
- Registration, logout confirmation, local recovery instructions, new-password screens and success notices use the same language. The language form keeps an eligible public return ID, never a raw destination, password, nonce or reset key. There is no selector on secret-bearing screens. Account responses use `Referrer-Policy: no-referrer`.
- Browser requests accepting HTML get a localized error page with the original HTTP status for common input and sign-in failures. Existing JSON clients keep their JSON errors. The native registration controls, operator-issued reset, role rules and session revocation still apply; no email is sent. `cargo test --test access_locale` covers real forms, CLI setup, isolated subsites and these boundaries.

## Admin language

Set **Settings → Site language** to English (`en_US`) or 日本語 (`ja`). This remains the default for public pages and dates. In **My profile → Language**, choose the site default or override the language of your own admin shell, dashboard, users, profile, general settings, [native editor controls](BLOCK-EDITOR.md#editor-language), tools, themes, comments, widgets and plugin management. The same session uses the new selection after reloading. Other users, public pages, stored content and extension labels are unchanged. Untranslated panels, Gutenberg and REST errors remain English. Login has its own language choice.

**Profile data.** The display name (`name`), website and biography are public; first name, last name, nickname, locale, email and roles are shown only in a permitted `context=edit` response. A missing nickname initially uses the username and does not change the byline. Supply nonempty plain text for an explicit nickname and up to 250 UTF-8 bytes per name. Save a locale with `POST /wp-json/wp/v2/users/me` and `{"locale":"ja"}`, or `{"locale":""}` to follow the site. The [core locale](https://developer.wordpress.org/reference/functions/get_user_locale/) is resolved on read. The extra edit-only `wpr_locale_preference` field preserves that empty/inherited distinction. Unsupported values are rejected atomically. A saved profile belongs to its site; local backups include it and account deletion removes it. WXR exports do not transfer these private preferences. [Core REST user fields](https://developer.wordpress.org/rest-api/reference/users/) · [Profile documentation](https://wordpress.org/documentation/article/users-your-profile-screen/).

This uses a local catalog keyed by purpose and source string, with English fallback. It does not install WordPress language packs or implement PHP locale filters.

## Permalinks

Choose the permalink format in **Settings** (the REST field is `permalink_structure`). These formats correspond to [WordPress 7.2's standard permalink settings](https://github.com/WordPress/WordPress/blob/7.2/wp-admin/options-permalink.php):

| Value | Example |
|---|---|
| Empty | `/?p=12` |
| `/%postname%/` | `/field-notes/` |
| `/%year%/%monthnum%/%day%/%postname%/` | `/2026/08/02/field-notes/` |
| `/%year%/%monthnum%/%postname%/` | `/2026/08/field-notes/` |
| `/archives/%post_id%` | `/archives/12` |

Additional whole-segment tags: `%author%`, `%category%`, `%hour%`, `%minute%`, `%second%`. The final segment must be the post name or ID; the configured trailing slash is retained. Generated links are shared across JSON responses, HTML, feeds and sitemap. Nested pages, numeric date archives, author, tag, category, search and basic query-string forms are supported. When a published slug changes, the historical path redirects to a new local URL while the item stays public. Global setting changes do not generate a redirect catalogue. URLs inside imported HTML and arbitrary plugin data are not rewritten wholesale. This is not an unrestricted WordPress rewrite engine.

### Search and archive aliases

In addition to `/?s=blue+city` the public router recognizes `/search/blue+city/`, `/search/blue+city/page/2/`, `/author/admin/page/2/`, `/2025/01/page/2/` and `/book/page/2/` (when `book` is registered). Paged archive aliases work with a trailing `/feed/` too. Search links generated inside the result use the query form and keep the selected public type and supported sort options. In path searches `+` represents a space and interior slashes are text, following [the pinned search link builder](../wp-includes/link-template.php). Use the query form for ambiguous reserved suffixes such as `/feed/` and `/page/2/`.

The additional aliases resolve after exact content, existing pagination inside an article and historical links; a published post using `/search/%postname%/` keeps its address. Unknown authors, malformed dates and unavailable pages give 404. No general rewrite-rule interpreter is implied. See `tests/archive_aliases.rs`.

A page path is resolved one public parent at a time. `/map/north/` and `/atlas/north/` can coexist with `/north/`. A second sibling receives a suffix such as `north-2`. `/?pagename=atlas/north` uses the full path; a bare ambiguous child name never picks a random record. Root pages and posts still share the native unprefixed namespace. Moving or renaming a published parent records redirects for its published descendants. Permanently deleting a parent moves children up and resolves sibling collisions. When an ancestor is not public, a still-published child's canonical URL uses its numeric ID instead of exposing the ancestor or shadowing a root URL.

## Hierarchical archive links

A nested category such as **Weather → Winter → Snow** publishes its [term link](https://developer.wordpress.org/reference/functions/get_term_link/) as `/category/weather/winter/snow/`. The REST term representation, post terms, category blocks, navigation items pointing to a term, feeds and XML sitemap use the same hierarchy. Registered hierarchical taxonomies use their own archive prefix. Paths are UTF-8 percent encoded and scoped to the current site.

- `/category/weather/` includes published items under Winter and Snow. `/?cat=ID`, `/?category_name=weather/winter` and a scoped `/feed/` use the same descendant filter. REST `?categories=ID` still selects direct assignments; use [structured filters](REST.md) for descendants.
- Human-readable `/page/2/` and `?paged=2` work within the archive. A real nested term with the exact slugs `page/2` takes precedence. Generated page links use the unambiguous query form.
- Older flat links such as `/category/snow/` remain usable because this importer requires unique slugs within each taxonomy. Explicit paths require the full, current lineage. Reparenting does not retain stale ancestor paths. Tags stay flat.
- Ancestor work is bounded to 64 parents and descendant filters to 1,000 terms. Corrupt chains fall back to leaf links instead of inferring another parent. These rules are not a general WordPress rewrite engine or support for identically named child slugs in one taxonomy.

See [WordPress category path lookup](https://developer.wordpress.org/reference/functions/get_category_by_path/) and the pinned [taxonomy query source](../wp-includes/class-wp-tax-query.php). Run `cargo test --test term_archives --test term_collections`.

### Custom category and tag bases

In **Settings** set **Category base** to `library/topics` and **Tag base** to `library/labels`, then save. The corresponding administrator-only REST `settings` keys are `category_base` and `tag_base`. Clear a field to restore the default. As in the [WordPress permalink screen](https://wordpress.org/documentation/article/settings-permalinks-screen/), these are local path prefixes, not complete URLs.

- Use one to four normalized slug segments, up to 240 UTF-8 bytes total. Outer slashes are optional. Japanese slugs and their UTF-8 percent-encoded equivalents are accepted.
- The final pair is checked together. Shared leading segments are allowed, but one base cannot equal or enclose the other. Reserved system prefixes, occupied root posts/pages and registered extension routes are rejected. An invalid update rolls back the whole settings request.
- The default `/category/` and `/tag/` aliases continue to work, but retired custom prefixes are not saved as redirects. If changing a live migration, review external links first. Wildcards, plugin rewrite rules and ambiguity with arbitrary dynamic permalink structures are not resolved.

## Feeds and sitemap discovery

The [WordPress feed formats](https://developer.wordpress.org/advanced-administration/wordpress/feeds/) are served as XML by Rust. Site, archive and comment examples:

```text
/feed/                         RSS 2.0
/feed/atom/                    Atom
/feed/rss/                     RSS 0.92
/feed/rdf/                     RDF / RSS 1.0
/feed/?paged=2                 next page
/category/travel/feed/         category
/tag/lakes/feed/atom/          tag
/author/admin/feed/            author
/2026/01/feed/                 local month
/?s=Tokyo&feed=atom            search
/book/feed/                    example registered post type
/comments/feed/                all public approved comments
/river/feed/atom/              comments on a published post with this permalink
/?p=1&feed=rss2                per-post comments using a plain URL
```

Subsites use the same paths below `/sites/SLUG`. RSS 2.0 and Atom support comment feeds. Public HTML links to both site feeds and, when applicable, a published article's comment feed. In **Settings**, choose **Items per feed** (1–100) and **Feed content** (full articles or excerpts). These map to `posts_per_rss` and `rss_use_excerpt`, including opt-in SQL settings import. Feeds are limited to 16 MiB per response. An anonymous rendering context is used even for administrators. Password-protected articles and unpublished or unapproved records are excluded. Feed readers should support XML namespaces and treat rendered content as HTML. There is no PHP feed action/filter system, provider-specific extensions, WebSub delivery or universal enclosure support.

**Sitemap change for early Rust clients:** `/wp-sitemap.xml` now serves the [core-style sitemap index](https://make.wordpress.org/core/2020/07/22/new-xml-sitemaps-functionality-in-wordpress-5-5/), not a flat URL set. Follow the returned locations, such as `/wp-sitemap-posts-post-1.xml`, `/wp-sitemap-posts-page-1.xml`, `/wp-sitemap-taxonomies-category-1.xml` and `/wp-sitemap-users-1.xml`. The query variants `/?sitemap=index` and `/?sitemap=posts&sitemap-subtype=post&paged=1` also work. Indexing is per site. Providers are paginated at 2,000 URLs, including the home URL on the first pages map when the homepage shows posts. Only published, non-password-protected posts/pages and enabled public types are considered. Terms and authors must have eligible content. No attachment, draft or empty taxonomy maps are advertised. The legacy `/sitemap.xml` still lists public article, page and home URLs directly (switches to the index above 50,000 entries). Disabling **Search engines** omits the robots sitemap hint and makes sitemap requests return 404. This does not restrict access to a public site or its feeds.

Save the `ETag` returned with successful feed and sitemap responses. Revalidate with `If-None-Match`; an unchanged document returns 304 without a body. These validators do not imply that every upstream date, sorting rule, route alias, XSL stylesheet, or crawler integration is implemented.

## Independent sites

The default site uses `WP_DATA_DIR/main.sqlite`. Set `WP_SITE=journal` while running the installation or another CLI command to target `site-journal.sqlite`. One native server serves subsite pages at `/sites/journal/`, including their own login, dashboard, REST paths and themes. The data and cookies are separate, but sites on a shared origin are **not a security boundary for browser code**. Use a different browser origin for untrusted tenants. For opt-in operator grants, site creation, reversible archives, CLI and verified site-set snapshots see [Network administration](NETWORK.md). No implicit cross-site login is available.

## Site logo and icon

1. Upload a public image under **Media** and note its numeric ID. Use a square image of at least 512 × 512 for a site icon. The logo may be rectangular.
2. In **Settings**, use the recent-image suggestions (up to 100) or type the ID. Zero removes that selection without deleting its image. Only administrators can update these settings. Logo and icon are separate, site-wide selections that survive theme changes.
3. Check the public site, the REST index and `/favicon.ico`. A custom package can place `{{siteLogo}}` (linked) or `{{siteLogoImage}}` (unlinked) independently of `{{siteLink}}`. The default header displays the logo beside the title. The content block `<!-- wp:site-logo {"width":96,"isLink":false} /-->` preserves image proportions; empty alt text falls back to the site name. Dynamic content links always stay in the same tab.

The authenticated [settings route](https://developer.wordpress.org/rest-api/reference/settings/) reads/writes integers `site_logo` and `site_icon`. Both must reference a local, non-protected public image. A failed update rolls back the entire request, including generated image files. Public `/wp-json/` supplies both IDs, `site_icon_url` and selected `wp:featuredmedia` links. Missing, private or pending images are not advertised. Removing the media itself resets its settings and removes its derivatives.

The icon generates 32/180/192/270-pixel renditions on selection, not on each page view. Their URLs appear in the [corresponding head elements](https://developer.wordpress.org/reference/functions/wp_site_icon/) on public and admin pages. `/favicon.ico` redirects to the 32-pixel image or to the bundled WordPress fallback. Selecting a different icon does not remove earlier public library items. No remote image fetch, automatic cropping, PHP theme-mod synchronization or implicit icon changes from a logo block. See `cargo test --test site_identity`.

## Media library

The editor can [search the public image library](BLOCK-EDITOR.md#search-and-insert-existing-library-images) across pages, insert an image or ordered gallery and select a featured image without leaving the post. A title-only edit preserves an existing featured ID even when absent from the first hundred results.

Use **Media → Upload** as an author or higher. Files are **public**, even when attached to a draft or private post. Do not use this for confidential material. The administration form uses multipart; REST clients can also send a raw body with its MIME type and a `Content-Disposition: attachment; filename="example.png"` header. The file limit is 10 MiB. See the [WordPress media reference](https://developer.wordpress.org/rest-api/reference/media/).

| Files | Handling |
|---|---|
| JPEG, PNG, WebP, GIF | Decode, validate dimensions and re-encode one frame. Normalize JPEG orientation, then [generate downsized variants](#image-size-settings). The post editor lists recent images. |
| MP3, PCM-style WAV, Ogg Vorbis/Opus, MP4, WebM | Accept recognized containers and MIME types. Serve with byte ranges. No transcoding or playback guarantee. |
| PDF | Attachment download, not an inline viewer. |

### Image size settings

Administrators can change **Settings → Image sizes**. The native REST settings endpoint exposes the WordPress option names as additional fields, not a claim that the stock core REST schema includes them. Each axis accepts an integer from 0–2048 px. A zero on one axis keeps proportions, two zeroes disable the named size. The source is never enlarged. Defaults follow the pinned [WordPress resize rules](https://developer.wordpress.org/reference/functions/image_resize_dimensions/):

| Label | Width × height | Options |
|---|---|---|
| thumbnail | 150 × 150, center crop | `thumbnail_size_w`, `thumbnail_size_h`, `thumbnail_crop` |
| medium | 300 × 300, fit | `medium_size_w`, `medium_size_h` |
| medium_large | 768 × unconstrained, fit | `medium_large_size_w`, `medium_large_size_h` |
| large | 1024 × 1024, fit | `large_size_w`, `large_size_h` |
| 1536x1536, 2048x2048 | fixed bounds, fit | Not configurable |

- JPEG uploads, offline recovery and local imports apply the [EXIF orientation](https://developer.wordpress.org/reference/classes/wp_image_editor/maybe_exif_rotate/) before storing the normalized full image and renditions. Original metadata is not copied. The Rust decoder follows the [image crate's orientation contract](https://docs.rs/image/0.25.10/image/enum.DynamicImage.html#method.apply_orientation). A native edit acts on the normalized pixels. No second rotation is needed.
- Changing the settings leaves existing files and URLs alone. Site Health, `missing_image_sizes` and `POST /wp-json/wp/v2/media/ID/post-process` use the same rules for **absent labels**, not automatic regeneration of every existing size. New uploads and newly edited attachments use the updated policy. Files with the same output dimensions but different labels get distinct URLs.
- The full image remains subject to the native input and pixel limits; there is no stored unmodified camera file, animated frame pipeline, general filter system or 2560 px “big image” replacement. Keep your own originals offline. See `cargo test --locked --test image_policy`.

File signatures and MIME checks are not malware scanning. Accept content from trusted authors only. There is no PHP, HTML, SVG, shell or build-hook upload mode. The media endpoint applies `nosniff` and a separate restrictive CSP. Browser codec support varies. Filtering uses `media?media_type=image` (or `audio`, `video` and `application`); the output field distinguishes `image` from `file`.

Search the media library by title, caption, description or stored filename while keeping the selected media family. **Rebuild missing sizes** appears only for a complete, editable public image missing a standard derivative. It fills the listed sizes from the stored original without replacing existing files. A stale edit requires reloading. See [attachment recovery](REST.md#attachments-and-missing-sizes).

**Rotate copy** creates a second attachment without modifying the first. `POST /wp-json/wp/v2/media/{id}/edit` accepts the source attachment's exact full `src` URL and up to ten ordered modifiers. This is a subset of [the 7.2 media controller](https://github.com/WordPress/WordPress/blob/7.2/wp-includes/rest-api/endpoints/class-wp-rest-attachments-controller.php). Rotation is in clockwise quarter turns; crop geometry is a percentage of the current image at that step.

```json
{
  "src": "http://127.0.0.1:8787/wp-content/uploads/example.png",
  "modifiers": [
    {"type":"rotate","args":{"angle":90}},
    {"type":"crop","args":{"left":25,"top":0,"width":50,"height":75}},
    {"type":"flip","args":{"flip":{"horizontal":true}}}
  ]
}
```

The Rust renderer understands a small fixed set of classic [gallery](https://developer.wordpress.org/reference/functions/gallery_shortcode/), playlist, caption, audio and video shortcodes. Gallery and playlist accept up to 64 IDs each. Audio and video resolve only to local imported attachments. No external embedding, arbitrary PHP callback or plugin shortcode execution. Unknown tags remain text. The source is retained for subsequent edits.
