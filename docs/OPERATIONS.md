# Native site operations

## Native DB upgrades

New installs start on schema 2. A v1 database from an earlier **Rust** build is not silently modified by HTTP, check or import. Stop **all** writers and the server before upgrading. Run `wordpress-rust upgrade-db /private/path/before-v2.sqlite` with the correct `WP_DATA_DIR` and `WP_SITE` for each existing site, using a separate new filename for each. This is **not** for a MySQL dump or a PHP WordPress database. The command creates and checks a private SQLite snapshot before applying the migration in a transaction; existing destinations and unknown versions are refused. Run `wordpress-rust check` and inspect a local preview before resuming writes. For rollback, keep the upgraded DB and its sidecars intact, restore a copy of the verified snapshot into a fresh private data directory and run the matching old binary. Keep backups protected like credentials.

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

Public subscriber registration is disabled by default. When enabled in Settings, only subscriber accounts may self-register. No email ownership check is available, so use this in disposable testing only. WXR author placeholders are intentionally uncredentialed. A display name or a migrated email is not proof of account ownership.

## HTTP and REST

- Submit `log` and `pwd` to `/wp-login.php`. The browser uses an opaque HttpOnly cookie. Authenticated REST requests additionally need `X-WP-Nonce`; the admin client gets its nonce from the authenticated shell. REST reads with only the cookie are deliberately treated as anonymous.
- To connect a trusted REST client, generate an application password in **My profile**. Use HTTP Basic over HTTPS; the application password is shown once and cannot mint additional application passwords. Revoke it from the same screen. Never use the interactive account password in a client script.
- The server intentionally listens only on a loopback address. Set the exact public origin when testing behind a separately provisioned encrypted reverse proxy. Do not serve the checkout via PHP or as a static folder. This is a development build, not a hardened production deployment.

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

## Independent sites

The default site uses `WP_DATA_DIR/main.sqlite`. Set `WP_SITE=journal` while running the installation or another CLI command to target `site-journal.sqlite`. One native server serves subsite pages at `/sites/journal/`, including their own login, dashboard, REST paths and themes. The data and cookies are separate, but sites on a shared origin are **not a security boundary for browser code**. Use a different browser origin for untrusted tenants. For opt-in operator grants, site creation, reversible archives, CLI and verified site-set snapshots see [Network administration](NETWORK.md). No implicit cross-site login is available.

## Media library

Use **Media → Upload** as an author or higher. Files are **public**, even when attached to a draft or private post. Do not use this for confidential material. The administration form uses multipart; REST clients can also send a raw body with its MIME type and a `Content-Disposition: attachment; filename="example.png"` header. The file limit is 10 MiB. See the [WordPress media reference](https://developer.wordpress.org/rest-api/reference/media/).

| Files | Handling |
|---|---|
| JPEG, PNG, WebP, GIF | Decode, validate dimensions and re-encode one frame. Generate downsized variants. The post editor lists recent images. |
| MP3, PCM-style WAV, Ogg Vorbis/Opus, MP4, WebM | Accept recognized containers and MIME types. Serve with byte ranges. No transcoding or playback guarantee. |
| PDF | Attachment download, not an inline viewer. |

File signatures and MIME checks are not malware scanning. Accept content from trusted authors only. There is no PHP, HTML, SVG, shell or build-hook upload mode. The media endpoint applies `nosniff` and a separate restrictive CSP. Browser codec support varies. Filtering uses `media?media_type=image` (or `audio`, `video` and `application`); the output field distinguishes `image` from `file`.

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
