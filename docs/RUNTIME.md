# WordPress-Rust · private runtime

Independent development build. The Rust server reimplements a **subset** of WordPress 7.2; it is not a drop-in replacement. Do not publish this folder, use a production database or point PHP/Apache at the source checkout.

## Build once, run without the checkout

From a trusted, reviewed source checkout, run `cargo build --release --locked`. Use the resulting `target/release/wordpress-rust` (add `.exe` on Windows) for both commands below. A debug build is useful for tests; the report identifies builds with debug assertions.

```text
wordpress-rust version
wordpress-rust package-runtime NEW_PRIVATE_DIRECTORY
wordpress-rust verify-runtime NEW_PRIVATE_DIRECTORY
```

Choose a new directory inside an existing private location with no symlinks or junctions. Packaging copies the current executable **only**, plus this guide, the upstream GPL notice (`license.txt`), Rust dependency versions (`Cargo.lock`), and two reviewed example themes (`fieldnotes.wpr.json` from TypeScript, `afterhours.wpr.json` from JavaScript). Built-in layouts, browser admin, WordPress editor assets and SQLite are part of the executable. No PHP files, checkout, site data, configuration, credentials or Node dependencies are copied. There are seven files including `manifest.json`. Directory creation never replaces existing output. If interrupted, discard that partial folder after inspection and choose another new name.

Record the reported SHA-256 of `manifest.json` separately. Run `verify-runtime` from **your original trusted build**, not an unverified binary inside a received directory. It compares every name, size and SHA-256, including the manifest and binary, to the same compiled build; it never runs the candidate. A different binary, even one built from similar sources, is rejected. These hashes detect changes; they are not publisher signatures. Keep the package on a trusted filesystem that cannot be modified concurrently. Use the matching target OS, architecture and system runtime libraries. This is not a universal or cross-compiled binary.

## Local trial / ローカル検証

On Windows, start PowerShell 7 in a new private working directory **outside** the package. In this example `runtime` is its packaged subdirectory, and `site-data` is separate writable storage. Do not reuse passwords. For a second launch keep the same `WP_DATA_DIR` and skip installation.

```powershell
$bin = (Resolve-Path .\runtime\wordpress-rust.exe).Path
$env:WP_DATA_DIR = Join-Path $PWD 'site-data'
$env:WP_LISTEN = '127.0.0.1:8787'
$env:WP_ORIGIN = 'http://127.0.0.1:8787'
$env:WP_EMPTY = '1'
$env:WP_TITLE = 'Preview'
$env:WP_ADMIN_USER = 'writer'
$env:WP_ADMIN_EMAIL = 'writer@example.test'
$env:WP_ADMIN_PASSWORD = Read-Host -MaskInput 'New password (12+ characters)'
try { & $bin install; if ($LASTEXITCODE) { throw 'Install failed' } } finally { Remove-Item Env:WP_ADMIN_PASSWORD }
& $bin check
& $bin serve
```

Open <http://127.0.0.1:8787/wp-admin/> and sign in. The `/wp-login.php` compatibility URL is served by Rust, not a PHP file. Stop with Ctrl+C. To try a prebuilt theme, run `& $bin theme install .\runtime\fieldnotes.wpr.json` followed by `& $bin theme activate fieldnotes` and `& $bin serve`. Switch back with `& $bin theme activate paper`. Treat themes as trusted browser code. Never run scripts from an untrusted theme. Keep site data and backups out of both the package and any public web root.

Linux example: use an absolute, trusted path to the executable, a private directory outside it for `WP_DATA_DIR`, the same environment keys as above, and a restricted umask. Retain executable permissions when transferring. Unix shells must export variables to child processes. No PHP, Node or separate database server is required at runtime.

## Source and notices

- WordPress 7.2 browser assets: © the contributors, [upstream reference](https://github.com/WordPress/WordPress/tree/911ec97ba04253128a0d7c90a0dad65341a33ca4). See `license.txt` and the notices in the bundled browser code, including its third-party dependencies. Native project: GPL-2.0-or-later.
- This is an internal testing bundle, **not** a source distribution or automatic license audit. Retain the matching complete source checkout, its notices, `build.rs`, the locked Rust dependencies and the theme SDK with each build. Review dependencies, notices, source availability and platform requirements before any redistribution.
- See `docs/COMPATIBILITY.md`, `docs/OPERATIONS.md`, `docs/NETWORK.md` and `docs/MIGRATION.md` in that checkout for known gaps, backup/restore and offline migration procedures. Do not give this experimental build live WordPress credentials.
