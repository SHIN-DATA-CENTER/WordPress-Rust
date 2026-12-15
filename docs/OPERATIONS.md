# Native site operations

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

The default site uses `WP_DATA_DIR/main.sqlite`. Set `WP_SITE=journal` while running the installation or another CLI command to target `site-journal.sqlite`. One native server serves subsite pages at `/sites/journal/`, including their own login, dashboard, REST paths and themes. The data and cookies are separate, but sites on a shared origin are **not a security boundary for browser code**. Use a different browser origin for untrusted tenants. This is not WordPress Network Admin or shared-account multisite.
