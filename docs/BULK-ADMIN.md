# Bulk changes to posts and pages

Open **Posts** or **Pages**, use the status and search filters, and tick individual rows or **Select visible**. The selection covers at most the current 20 results, not every matching page. The mixed state and live counter show how many rows are selected. **Clear selection** returns focus to the master checkbox. Changing the filter or page starts a new selection.

1. Choose a **Bulk action** and click **Apply**. Check the action and selected count in the confirmation dialog. Cancelling sends no requests.
2. The panel disables its form controls during the run. Keep the page open. Each item commits independently and in sequence; this is not an all-or-nothing transaction. Closing the page can leave a partially completed batch.
3. Read the summary and any row messages. Rows that already match a status are skipped. Successful rows are unchecked and removed from the current view if they no longer match the filter. Use **Refresh the filtered list** to refill a shortened page. Failed rows remain selected; focus moves to the first one. Conflicts keep the version you originally reviewed. Reload and inspect the current item before retrying them, or after an uncertain response.

## Permissions and effects

- Contributors can change their own drafts and pending posts, including moving them to Trash. Authors can also publish their own posts and set them private. Editors and administrators can manage other authors' posts and pages. The server checks permissions and the session nonce on every write.
- Use **Move to trash**, then filter by **Trash** to **Restore as draft**. Restoration never automatically republishes an item. When restoring a page hierarchy, select the parent too or restore it first. Selected parents are processed before their children. Permanent deletion is not a bulk action.
- Status changes apply to the **saved** record. The editor's working copy remains separate; recover or discard it in the editor. A bulk request never submits title, body, excerpt, password, date or `autosave_id`. Normal server publication rules still apply, including future-dated items that remain scheduled. Set specific local dates in the editor.
- The [7.2 post list](../wp-admin/includes/class-wp-posts-list-table.php) and [bulk handler](../wp-admin/edit.php) are behavioral references only. No PHP is executed. There is no bulk author/taxonomy editing, plugin-defined action, automatic merge, permanent deletion or cross-page selection here. Custom types, patterns and menus retain their existing single-item controls.

## REST contract and checks

The list requests `context=edit` and the item `version`. Status changes and restores use `POST /wp-json/wp/v2/{posts|pages}/{id}` with `{"status":"draft","version":7}` (or another allowed status). Trash uses `DELETE /wp-json/wp/v2/{posts|pages}/{id}?version=7` without `force`. This optional query parameter is a native extension listed in item OPTIONS; omitting it preserves older clients' behavior. It is checked after permissions and inside the database write transaction. A mismatch returns `409 rest_conflict` without applying that mutation.

```text
node --test tests/admin-bulk.test.mjs tests/admin-shortcuts.test.mjs tests/admin-locale.test.mjs
cargo test --locked --test bulk_admin
```

The Node tests exercise the shipped JavaScript with a simulated DOM and REST responses. The Rust tests exercise the real router and temporary SQLite state. For a manual browser check use a disposable site, tab through selection and clear, cancel a batch, then edit a selected post in a second tab before applying. Verify a conflict on that row, the other changes, and recovery of an existing working copy after restoring a draft.
