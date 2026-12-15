# Network operations for the Rust server

The native service keeps each site's content, accounts, media and configuration in its own SQLite file. This implements a subset of the [WordPress Network Admin](https://developer.wordpress.org/advanced-administration/multisite/administration/) workflow. It is **not** the PHP database layout, shared-user model, domain mapping, a drop-in WP-CLI, or a multi-tenant security boundary. Sites share one origin: only load trusted browser code and trusted theme packages across the entire network. Use separate origins and separate data directories for mutually untrusted sites.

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

Only verify your own trusted backups. A checksum is not a signature, and backups are not encrypted. The files contain credentials, grants and private content. Protect the entire directory and confirm its provenance separately. Inspect in isolation: verify first, then copy just the verified database files to another empty private data directory, never over existing databases or stale WAL files. Use the same server build and origin, check network access, sessions, site statuses and pending posts before enabling normal traffic. Revoke restored credentials as appropriate. A failed backup leaves its directory intact for review; select a new directory for retries.

Run `cargo test --test network` for end-to-end CLI, real SQLite and in-process HTTP tests.
