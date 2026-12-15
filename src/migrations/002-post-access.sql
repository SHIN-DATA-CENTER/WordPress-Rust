-- Applied in one transaction on a fresh site or an explicit version 1 upgrade.
CREATE TABLE post_passwords (
    post_id INTEGER PRIMARY KEY REFERENCES wp_posts(ID) ON DELETE CASCADE,
    password_hash TEXT NOT NULL,
    failed_attempts INTEGER NOT NULL DEFAULT 0,
    blocked_until INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE post_grants (
    token_hash TEXT PRIMARY KEY,
    post_id INTEGER NOT NULL REFERENCES post_passwords(post_id) ON DELETE CASCADE,
    expires INTEGER NOT NULL
);
CREATE INDEX post_grants_lookup ON post_grants(post_id,expires);
CREATE INDEX post_grants_expiry ON post_grants(expires);
PRAGMA user_version=2;
