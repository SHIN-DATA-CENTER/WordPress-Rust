# Network operations for the Rust server

The native service keeps each site's content, accounts, media and configuration in its own SQLite file. This implements a subset of the [WordPress Network Admin](https://developer.wordpress.org/advanced-administration/multisite/administration/) workflow. It is **not** the PHP database layout, shared-user model, domain mapping, a drop-in WP-CLI, or a multi-tenant security boundary. Sites share one origin: only load trusted browser code and trusted theme packages across the entire network. Use separate origins and separate data directories for mutually untrusted sites.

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

## Provision and archive

To [create a site](https://developer.wordpress.org/cli/commands/site/create/), choose **Create a site** and supply a lowercase slug (letters, digits and interior hyphens; 48 bytes maximum), title, separate administrator login, email and a new unique password. Use a different password from the network login. Confirm with your current primary-site password. The site starts without sample posts at `/sites/{slug}/`; sign in at its own `/wp-login.php`. No email or invitation is sent. Existing paths are never reused. The local alternative is to run the normal `install` command with `WP_SITE` set to the new slug and site-specific installation settings; clear those values afterwards.

```text
wordpress-rust network archive journal
wordpress-rust network unarchive journal
```

[Archive](https://developer.wordpress.org/cli/commands/site/archive/) is reversible. It retains content and settings but returns HTTP 410 for subsite content, login, media, dashboard and API requests. The shared server's static assets are not site data. Transactions already in flight may finish. Scheduled publication pauses. The primary site cannot be archived. Both state changes expire interactive sessions, post grants and reset links. Application passwords remain stored; revoke them separately if needed. Unarchiving resumes scheduled publication, **including overdue posts on the next cron run**. Local file and CLI access remain available.

The native REST extension under `/wp-json/wp/v2/network/sites` requires a primary operator's interactive session and REST nonce. GET the collection (optional `search`, `archived`, `page`, `per_page`) or a subsite by slug. POST to the collection with `slug`, `title`, `user`, `email`, `password`, `current_password`, and `empty: true` for an empty blog. POST to `/network/sites/{slug}` with `archived`, the last observed `version` and `current_password`. A stale update returns HTTP 409. Use HTTPS outside local loopback. Never put passwords in URLs or logs.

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
* Application takes each copy through the same [standalone integrity and access checks](OPERATIONS.md#single-site-restore-drill). Only the new files lose interactive sessions, application credentials, post grants, reset markers and network operator grants. Accounts and password hashes, media, theme data and archived-site flags remain private and intact. A primary-site administrator **does not automatically regain network access**. Retain the original backup and recorded hashes.
* The completed data directory is **`/private/rehearsal/data`**, not the container itself. It is published by one local directory rename after all sites have been scrubbed, checked, and compared with the source manifest again. A failed operation may leave sensitive pending copies; never serve or retry inside that container. Isolate partial output and use another name. This does not turn the original per-site backup into a distributed point-in-time snapshot.
* Only after success, with `WP_DATA_DIR` selecting that **new data directory**, run `network check` and `network list`. Check each active site, archived responses, scheduled posts and user access. Grant network privileges separately on the restored primary only when authorized. New messaging credentials, DNS or traffic cutover are not part of recovery.

Run `cargo test --test network` for end-to-end CLI, real SQLite and in-process HTTP tests.
