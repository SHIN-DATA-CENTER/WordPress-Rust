# Network operations for the Rust server

The native service keeps each site's content, accounts, media and configuration in its own SQLite file. This implements a subset of the [WordPress Network Admin](https://developer.wordpress.org/advanced-administration/multisite/admin/) workflow. It is **not** the PHP database layout, a single shared users table, domain mapping, a drop-in WP-CLI, or a multi-tenant security boundary. Sites share one origin: only load trusted browser code and trusted theme packages across the entire network. Use separate origins and separate data directories for mutually untrusted sites.

A standard WordPress network blog can be [imported separately](MYSQL-IMPORT.md#select-one-public-multisite-blog) with referenced bylines only. It does not link network identities or give them sign-in rights.

## Operator access

Install the primary site first. Keep the data directory private and local; never expose it as a document root. Run network commands without setting `WP_SITE`. No account initially has network access, including the first administrator.

```text
wordpress-rust network list
wordpress-rust network grant admin
wordpress-rust network operators
wordpress-rust network revoke admin
```

`grant` and `revoke` are **local CLI only**. They address an existing primary-site account by username. Only an administrator can receive a grant. They invalidate that account's interactive sessions and reset links. After a grant, sign back in at the primary site and choose **Network sites** (`/wp-admin/network/sites.php`). Revoke only when ready to turn off the privilege. No REST application password can access the network console. Other administrators cannot edit or delete an operator account. A password reset, role change or local `user revoke` clears the network grant as well as the normal revocations. Grant access again explicitly if appropriate.

Unlike a [WordPress super admin](https://developer.wordpress.org/cli/commands/super-admin/), a network operator gets no implicit sign-in to other sites and cannot read or edit their posts through these endpoints. The directory exposes site titles, URLs, active theme, archive state, and summary counts. The console supports search, pagination, state filtering, creating independent sites, archiving and unarchiving. It cannot delete sites, move data, change existing site administrators or grant itself additional privileges.

## Shared sign-in by explicit membership

These commands are different from `network grant`. They correspond to a subset of [adding](https://developer.wordpress.org/reference/functions/add_user_to_blog/), [listing](https://developer.wordpress.org/reference/functions/get_blogs_of_user/) and [removing](https://developer.wordpress.org/reference/functions/remove_user_from_blog/) a primary user's membership of a site, not to network administration.

With `WP_SITE` **unset**, review the primary login and the exact target slug. Run locally as the trusted data-directory operator:

```text
wordpress-rust network member list journal
wordpress-rust network member grant journal mei author
wordpress-rust network member list journal
```

Sign in on the primary site as `mei`. Open **My Sites** (**参加サイト**, `/wp-admin/my-sites.php`), check the site name, path and role, finish any unsaved work there and select **Open dashboard**. This replaces the current browser's sign-in for that subsite. It neither signs you in to other sites nor gives you network privileges. Only explicit, active links on non-archived sites appear. The primary session and a separate path-specific child cookie are both required. A no-script form submits the primary session nonce and site slug, never credentials in a URL. REST requests still need the child's own nonce.

- Allowed roles: `subscriber`, `contributor`, `author`, `editor`. No administrator, network operator, invitation, sign-up or implicit membership. An already signed-in primary user can use an approved grant. A valid application password is not a browser session.
- Only a local, password-backed primary account is eligible. The command copies its initial login, slug and display name into a new site-local byline with a random, non-deliverable email alias. Profiles then evolve independently. The primary mailbox and credential hashes are not copied. Login, slug or email matches never attach an existing local account. Imported authors cannot sign in. A reused username does not prove identity.
- A random primary identity marker connects to a different derived identifier per site. These are not credentials. Because sites use independent files, the primary marker can survive a failed child write; **only a matching, active child record grants access**. The local list reports the child record, not proof that the primary account or a live session still exists. Revoke orphan records explicitly. Backups and CLI listings are private.
- The child keeps at most 16 linked sessions for one member. Each expires with the primary session or after 24 hours, whichever comes first. Signing out on the primary site invalidates dependent access on the next request; signing out on the child ends only that child session. This is a same-origin network, not an isolation guarantee against untrusted scripts. An in-flight operation can finish.
- Linked bylines cannot receive a local password, reset link or application key. Use the primary profile to manage credentials. A primary password reset ends active access; after signing in again, approved memberships still apply. To remove a grant use the command below, not `user revoke`.

```text
wordpress-rust network member grant journal mei contributor
wordpress-rust network member revoke journal mei
```

Changing roles ends existing sessions on that site. Reapplying the same active role is a no-op. Revoking keeps authored content and the site's local ID as a disabled byline, including when the site is archived. It never deletes content or silently reassigns it. To approve the same account again, use `grant` and return to **My Sites**. A restored backup requires new approval, not just a fresh sign-in.

For a synthetic rehearsal run `cargo test --locked --test network_members` and `node --test tests/admin-sessions.test.mjs`. These check CLI and HTTP behavior and a simulated dashboard, not real accounts or browser compatibility.

## Provision and archive

To [create a site](https://developer.wordpress.org/cli/commands/site/create/), choose **Create a site** and supply a lowercase slug (letters, digits and interior hyphens; 48 bytes maximum), title, separate administrator login, email and a new unique password. Use a different password from the network login. Confirm with your current primary-site password. The site starts without sample posts at `/sites/{slug}/`; sign in at its own `/wp-login.php`. No email or invitation is sent. Existing paths are never reused. The local alternative is to run the normal `install` command with `WP_SITE` set to the new slug and site-specific installation settings; clear those values afterwards.

```text
wordpress-rust network archive journal
wordpress-rust network unarchive journal
```

[Archive](https://developer.wordpress.org/cli/commands/site/archive/) is reversible. It retains content and settings but returns HTTP 410 for subsite content, login, media, dashboard and API requests. The shared server's static assets are not site data. Transactions already in flight may finish. Scheduled publication pauses. The primary site cannot be archived. Both state changes expire interactive sessions, post grants and reset links. Application passwords remain stored; revoke them separately if needed. Unarchiving resumes scheduled publication, **including overdue posts on the next cron run**. Local file and CLI access remain available.

The native REST extension under `/wp-json/wp/v2/network/sites` requires a primary operator's interactive session and REST nonce. GET the collection (optional `search`, `archived`, `page`, `per_page`) or a subsite by slug. POST to the collection with `slug`, `title`, `user`, `email`, `password`, `current_password`, and `empty: true` for an empty blog. POST to `/network/sites/{slug}` with `archived`, the last observed `version` and `current_password`. A stale update returns HTTP 409. Use HTTPS outside local loopback. Never put passwords in URLs or logs.

## Reviewed native plugins

Use `network plugin` to coordinate an existing [local native declaration](EXTENSIONS.md)
across a bounded, trusted site set. This is a batch of **site-local changes**,
not a global network flag. Nothing is installed or fetched by these commands.
Future sites do not inherit the setting. An archived site keeps its own state;
review it separately when it reopens. A local administrator can still change
the plugin on their own site.

1. Stop writers, take a verified network backup, set the matching `WP_ORIGIN`
   and data directory, and unset `WP_SITE`. The operator is an already granted
   primary-site administrator's numeric ID. An OS user with file access is
   trusted; the ID and plan digest do not authenticate that user.
2. Install the exact reviewed manifest separately on every unarchived site,
   including the primary. Inspect each site's `plugin list`, content and
   public-field declarations. Activation can make previously stored public
   posts, routes, metadata and shortcode output visible. Deactivation can
   hide routes still in use. The plan compares definitions and activation
   state, **not the contents of posts or metadata**.
3. Preview the operation. Only after reviewing all affected sites, explicitly
   accept the visibility change and apply its digest. Example for an operator
   with ID 1 and a pre-installed example plugin:

```text
wordpress-rust network plugin activate library --operator 1 --dry-run
wordpress-rust network plugin activate library --operator 1 --apply PLAN_SHA256 --accept-visibility-change
```

Repeat with `deactivate` and a **fresh** digest to switch it off. Omission of
the final flags is a preview only. A maximum of 32 site files, including
archived sites, is supported. Missing or different declarations (including
same-version changes) block approval. The report lists pre-change state in
site order. `planned` counts would-change matches; only `applied` reports
completed changes. The primary site has an empty slug.

The apply pass locks the databases in site order, checks the primary operator,
site set, archive versions, origins and registry digests, validates the
proposed declarations and stages writes before committing. Failures before
commit roll back the batch. Separate SQLite WAL databases **cannot** commit
as a single distributed transaction. After a crash or failure during commit,
inspect every site and regenerate the preview; a retry with a new digest skips
already-matching sites. Keep provisioning, restoration and other file changes
stopped throughout. This command does not run PHP or arbitrary JS.

`cargo test --test network network_plugins` covers operator revocation, stale
plans, same-version drift, rollback before commit and REST visibility.

## Scheduled jobs

The server checks [scheduled publication](../wp-includes/post.php) and local
expiration every 30 seconds. A private operating-system operator can inspect
the same queue or run it without starting a listener. Use the matching
`WP_ORIGIN` and data directory; unset `WP_SITE`. The network CLI requires
a primary site. These are native maintenance jobs, not arbitrary PHP hooks.

```text
wordpress-rust network cron --dry-run
wordpress-rust network cron --run
```

* With no flag the command only counts due posts and expired sessions,
  protected-post grants and sign-in limits. Counts use the clock when each
  site is visited; this is not a lock or a replayable preview.
  `--run` **publishes due posts** and removes expired records, reporting
  actual changes. It does not edit drafts or publish future-dated posts early.
* Each site has its own transaction and UTC cutoff. Concurrent workers
  serialize on that database. Archived sites are skipped. Each site must
  match its configured `home` and `siteurl`; wrong origins, access failures
  or failed transactions produce `unavailable`. No failed site releases a
  partial set of changes. Other sites can commit; the command exits nonzero
  after printing the per-site report if a site failed.
* Recheck the affected site and retry. Already completed work is not
  repeated; new jobs may have become due. This is **not** one transaction
  across the network. Single-site `cron` continues to target only the
  selected database.

`cargo test --test network network_jobs` runs two independent CLI workers
against a synthetic network, skips an archived site, simulates an interrupted
publication and a mismatched origin, then checks success after correction.

## Verify a private snapshot

```text
wordpress-rust network check
wordpress-rust network backup NEW_DIRECTORY
wordpress-rust network verify NEW_DIRECTORY
```

The new directory must not exist. Backups are SQLite online snapshots of all discovered sites, including archived ones. The manifest is written last; incomplete directories are not valid backups. The command checks each copy and verifies the exact file set, sizes, SHA-256 checksums and database consistency. Changes to the discovered site list during the operation abort finalization. **Each file represents a separate point in time**. Stop writers first if a coordinated cut is essential.

Only verify your own closed, trusted backups. A checksum is not a signature. The files are not encrypted and contain credentials, grants and private content. Protect the entire directory and confirm its provenance separately. A failed backup leaves its directory intact for review; use a new directory for retries.

## Restore an isolated network

Use the matching Rust executable, set `WP_ORIGIN` to the original scheme/host/port, and leave `WP_SITE` unset. No command below contacts the origin, starts a server or edits an existing deployment. Choose a **new** container under a private local parent outside the source, any served tree and any live data directory. Avoid network shares, mapped drives, symlinks and shared/untrusted writable paths. On Windows provision a private parent ACL first.

```text
wordpress-rust network verify /private/network-backup
wordpress-rust network restore /private/network-backup /private/rehearsal --dry-run
wordpress-rust network restore /private/network-backup /private/rehearsal --apply PLAN_SHA256
```

* The default is a **read-only plan**. It identifies the exact manifest hash, site count, archive count, checked content counts and credentials to expire by site, using manifest order (primary first). It reads only a verified, complete current-schema snapshot with an active primary site and matching `home` and `siteurl` for every path. There is no domain migration or partial recovery. The plan digest binds the resolved source and target, manifest, site state and configured origin. Changed input or an existing destination is refused.
* Application takes each copy through the same [standalone integrity and access checks](OPERATIONS.md#single-site-restore-drill). Only the new files lose interactive sessions, application credentials, post grants, reset markers, network operator grants and active memberships. Linked bylines revert to disabled subscriber records, retaining their identity link for explicit reapproval. Ordinary accounts and password hashes, media, theme data and archived-site flags remain private and intact. A primary-site administrator **does not automatically regain network access**. Retain the original backup and recorded hashes.
* The completed data directory is **`/private/rehearsal/data`**, not the container itself. It is published by one local directory rename after all sites have been scrubbed, checked, and compared with the source manifest again. A failed operation may leave sensitive pending copies; never serve or retry inside that container. Isolate partial output and use another name. This does not turn the original per-site backup into a distributed point-in-time snapshot.
* Only after success, with `WP_DATA_DIR` selecting that **new data directory**, run `network check` and `network list`. Check each active site, archived responses, scheduled posts and user access. Grant network privileges separately on the restored primary only when authorized. New messaging credentials, DNS or traffic cutover are not part of recovery.

Run `cargo test --test network` for end-to-end CLI, real SQLite and in-process HTTP tests.
