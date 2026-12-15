-- A NULL snapshot predates support or could not be interpreted safely.
-- Restoring an old revision must not silently clear current footnotes.
ALTER TABLE revisions ADD COLUMN footnotes TEXT CHECK(footnotes IS NULL OR length(CAST(footnotes AS BLOB)) <= 65536);
PRAGMA user_version=4;
