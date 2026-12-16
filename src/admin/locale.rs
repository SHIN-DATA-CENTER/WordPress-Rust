//! Fixed, reviewed admin UI strings. No browser locale negotiation, external
//! language packs, PHP loading or automatic translation of site content.

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Locale {
    English,
    Japanese,
}

impl Locale {
    pub(super) fn from_site(value: &str) -> Self {
        match value {
            "ja" => Self::Japanese,
            _ => Self::English,
        }
    }

    pub(super) fn html_lang(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Japanese => "ja",
        }
    }

    pub(super) fn text(self, context: &str, message: &'static str) -> &'static str {
        self.messages(context)
            .find(|(source, _)| *source == message)
            .map_or(message, |(_, translation)| translation)
    }

    pub(super) fn messages(
        self,
        context: &str,
    ) -> impl Iterator<Item = (&'static str, &'static str)> + use<'_> {
        JAPANESE
            .iter()
            .filter_map(move |(group, source, translation)| {
                (self == Self::Japanese && *group == context).then_some((*source, *translation))
            })
    }
}

// Context is independent of the visible English wording. For example, the
// Settings navigation destination and the Administration landmark must not
// be confused with a page title or status notification.
const JAPANESE: &[(&str, &str, &str)] = &[
    ("themes", "Appearance", "外観"),
    ("themes", "Visit site ↗", "サイトを表示 ↗"),
    ("themes", "Active", "有効"),
    ("themes", "Activate", "有効化"),
    ("themes", "Review versions", "バージョンを確認"),
    ("themes", "Package history", "パッケージ履歴"),
    ("themes", "Package SHA-256", "パッケージの SHA-256"),
    (
        "themes",
        "Browser JS · SHA-256",
        "ブラウザー用 JS の SHA-256",
    ),
    ("themes", "CSS · SHA-256", "CSS の SHA-256"),
    (
        "themes",
        "Templates / parts / assets",
        "テンプレート / パーツ / 素材",
    ),
    (
        "themes",
        "Patterns / placeholder links",
        "パターン / 仮のリンク",
    ),
    (
        "themes",
        "Theme changed. Reload and review again.",
        "テーマが変更されました。再読み込みして改めて確認してください。",
    ),
    ("themes", "Installed", "インストール済み"),
    ("themes", "Previous build", "前のバージョン"),
    (
        "themes",
        "Restoring updates the live site immediately.",
        "復元すると公開サイトにすぐ反映されます。",
    ),
    (
        "themes",
        "Restoring will not activate this theme.",
        "復元してもこのテーマは有効になりません。",
    ),
    ("themes", "Restore previous build", "前のバージョンに戻す"),
    (
        "themes",
        "The saved copy could not be verified.",
        "保存したバージョンを検証できませんでした。",
    ),
    (
        "themes",
        "No earlier build available.",
        "以前のバージョンはありません。",
    ),
    (
        "themes",
        "Restore this build on the live site now?",
        "今すぐこのバージョンに戻し、公開サイトに反映しますか？",
    ),
    (
        "themes",
        "Restore the inactive theme without activating it?",
        "このテーマを無効のまま、前のバージョンに戻しますか？",
    ),
    (
        "themes",
        "Previous build restored.",
        "前のバージョンに戻しました。",
    ),
    ("themes", "Appearance updated.", "外観を更新しました。"),
    (
        "themes",
        "Change saved. Reload to see the latest version.",
        "保存しました。再読み込みして最新の状態を確認してください。",
    ),
    (
        "themes",
        "Could not verify the operation. Reload and check the installed build.",
        "結果を確認できませんでした。再読み込みしてバージョンをご確認ください。",
    ),
    ("access", "Set up your site", "サイトのセットアップ"),
    ("access", "Setup key", "セットアップキー"),
    ("access", "Site title", "サイトのタイトル"),
    ("access", "Administrator", "管理者ユーザー名"),
    ("access", "Email", "メールアドレス"),
    ("access", "Password", "パスワード"),
    ("access", "Create site", "サイトを作成"),
    ("access", "Language", "言語"),
    ("access", "Change", "変更"),
    ("access", "Log in", "ログイン"),
    ("access", "Welcome back", "おかえりなさい"),
    (
        "access",
        "Username or email",
        "ユーザー名またはメールアドレス",
    ),
    ("access", "Remember me", "ログイン状態を保存する"),
    (
        "access",
        "Lost your password?",
        "パスワードをお忘れですか？",
    ),
    ("access", "Create account", "アカウントを作成"),
    ("access", "Back to", "サイトに戻る："),
    ("access", "Return to log in", "ログイン画面に戻る"),
    ("access", "Log out", "ログアウト"),
    ("access", "Confirm log out", "ログアウトする"),
    ("access", "Reset your password", "パスワードの再設定"),
    ("access", "Request password reset", "再設定をリクエスト"),
    (
        "access",
        "Only your site operator can retrieve the private draft. No email is sent.",
        "再設定用の下書きはサイト管理者だけが確認できます。メールは送信されません。",
    ),
    (
        "access",
        "If eligible, a local reset draft may be available to your site operator. No email is sent.",
        "対象の場合はサイト管理者が再設定用の下書きを確認できます。メールは送信されません。",
    ),
    (
        "access",
        "Ask your site operator for a private, single-use reset link. This development site does not send email.",
        "サイト管理者に使い切りの再設定リンクを依頼してください。この開発サイトからメールは送信されません。",
    ),
    ("access", "Choose a new password", "新しいパスワードを設定"),
    ("access", "New password", "新しいパスワード"),
    ("access", "Repeat password", "パスワードの確認"),
    ("access", "Set password", "パスワードを設定"),
    ("access", "Username", "ユーザー名"),
    ("access", "Create an account", "アカウントを作成"),
    (
        "access",
        "Use at least 12 characters.",
        "12文字以上で入力してください。",
    ),
    (
        "access",
        "Password updated. Log in with your new password.",
        "パスワードを変更しました。新しいパスワードでログインしてください。",
    ),
    (
        "access",
        "Account created. You can now log in.",
        "アカウントを作成しました。ログインできます。",
    ),
    (
        "access",
        "Please try again later.",
        "時間をおいて再度お試しください。",
    ),
    (
        "access",
        "Unable to log in. Check your username or email and password.",
        "ログインできません。ユーザー名またはメールアドレスとパスワードを確認してください。",
    ),
    (
        "access",
        "Request unsuccessful",
        "操作を完了できませんでした",
    ),
    (
        "access",
        "This reset link is invalid or expired. Ask your site operator for a new link.",
        "再設定リンクが無効か、有効期限が切れています。管理者に新しいリンクを依頼してください。",
    ),
    (
        "access",
        "The passwords must match and be at least 12 characters long.",
        "12文字以上の同じパスワードを2回入力してください。",
    ),
    (
        "access",
        "Unable to create this account. Check the available registration options and your entries.",
        "アカウントを作成できません。登録の可否と入力内容を確認してください。",
    ),
    (
        "access",
        "This action is not available.",
        "この操作は利用できません。",
    ),
    (
        "access",
        "Review the setup key, site language, administrator name, address and password.",
        "セットアップキー、言語、管理者名、メールアドレス、パスワードを確認してください。",
    ),
    ("dashboard", "Overview", "ダッシュボード"),
    ("dashboard", "Published posts", "公開済みの投稿"),
    ("dashboard", "Pages", "固定ページ"),
    ("dashboard", "Comments", "コメント"),
    ("dashboard", "+ New post", "＋ 新規投稿"),
    ("dashboard", "Recently published", "最近公開した投稿"),
    ("dashboard", "Title", "タイトル"),
    ("dashboard", "Published", "公開日時"),
    ("dashboard", "(no title)", "（タイトルなし）"),
    ("dashboard", "View ↗", "表示 ↗"),
    ("dashboard", "No items found.", "該当する項目はありません。"),
    ("profile", "Sessions", "ログイン中のセッション"),
    (
        "profile",
        "Log out everywhere else",
        "他のすべての端末からログアウト",
    ),
    (
        "profile",
        "Keep this browser signed in. Application passwords are unaffected.",
        "このブラウザーではログインしたままになります。アプリケーションパスワードには影響しません。",
    ),
    (
        "profile",
        "Log out all your other browsers on this site?",
        "このサイトの他のブラウザーからすべてログアウトしますか？",
    ),
    (
        "profile",
        "You are now logged out everywhere else.",
        "他のブラウザーからすべてログアウトしました。",
    ),
    (
        "profile",
        "Could not end sessions. Reload this page and try again.",
        "セッションを終了できませんでした。ページを再読み込みしてからやり直してください。",
    ),
    ("users", "Log out user", "ユーザーをログアウト"),
    (
        "users",
        "End all browser sessions on this site for %s? Application passwords are unaffected.",
        "このサイトで「%s」のすべてのブラウザーセッションを終了しますか？ アプリケーションパスワードには影響しません。",
    ),
    (
        "users",
        "This user’s browser sessions have ended.",
        "このユーザーのブラウザーセッションを終了しました。",
    ),
    (
        "users",
        "Could not end sessions. Reload this page and try again.",
        "セッションを終了できませんでした。ページを再読み込みしてからやり直してください。",
    ),
    ("profile", "My profile", "プロフィール"),
    ("profile", "Display name", "公開する表示名"),
    ("profile", "First name", "名"),
    ("profile", "Last name", "姓"),
    ("profile", "Nickname", "ニックネーム"),
    ("profile", "Language", "管理画面の言語"),
    ("profile", "Site default", "サイトのデフォルト"),
    ("profile", "Email", "メールアドレス"),
    ("profile", "Website", "サイトURL"),
    ("profile", "Biography", "プロフィール情報"),
    (
        "profile",
        "Current password (required for email or password changes)",
        "現在のパスワード（メールアドレスまたはパスワードを変更する場合は必須）",
    ),
    (
        "profile",
        "New password (optional)",
        "新しいパスワード（変更する場合のみ）",
    ),
    ("profile", "Save changes", "変更を保存"),
    ("profile", "Profile saved.", "プロフィールを保存しました。"),
    (
        "profile",
        "Application passwords",
        "アプリケーションパスワード",
    ),
    (
        "profile",
        "Each password grants your current REST permissions. Use a different password per client.",
        "各パスワードは現在のアカウントと同じ REST API 権限を持ちます。クライアントごとに別のパスワードを使ってください。",
    ),
    ("profile", "Application name", "アプリケーション名"),
    ("profile", "Generate", "生成"),
    ("profile", "Name", "名前"),
    ("profile", "Created", "作成日時"),
    ("profile", "Last used (UTC)", "最終使用日時 (UTC)"),
    ("profile", "Never", "未使用"),
    ("profile", "Rename", "名前を変更"),
    (
        "profile",
        "Application name updated.",
        "アプリケーション名を変更しました。",
    ),
    (
        "profile",
        "Application password revoked.",
        "アプリケーションパスワードを失効させました。",
    ),
    (
        "profile",
        "Revoke all application passwords",
        "アプリケーションパスワードをすべて失効",
    ),
    (
        "profile",
        "Revoke all application passwords for this account? All connected REST clients will lose access.",
        "このアカウントのアプリケーションパスワードをすべて失効させますか？ 接続中の REST クライアントからアクセスできなくなります。",
    ),
    (
        "profile",
        "All application passwords revoked.",
        "すべてのアプリケーションパスワードを失効させました。",
    ),
    ("profile", "Revoke", "失効"),
    (
        "profile",
        "Copy this password now. It is displayed only once.",
        "パスワードをコピーしてください。表示されるのはこの一度だけです。",
    ),
    (
        "profile",
        "New application password",
        "新しいアプリケーションパスワード",
    ),
    (
        "profile",
        "Revoke this application password?",
        "このアプリケーションパスワードを失効させますか？",
    ),
    ("profile", "No items found.", "該当する項目はありません。"),
    ("users", "Users", "ユーザー"),
    ("users", "Name", "名前"),
    ("users", "Email", "メールアドレス"),
    ("users", "Role", "権限グループ"),
    ("users", "Change role", "権限の変更"),
    (
        "users",
        "Name, username, slug or ID",
        "名前、ユーザー名、スラッグ、ID",
    ),
    ("users", "All roles", "すべての権限グループ"),
    ("users", "Filter", "絞り込む"),
    ("users", "Reset filters", "絞り込みを解除"),
    ("users", "Registered", "登録日"),
    ("users", "Sort by", "並べ替え"),
    ("users", "Order", "順序"),
    ("users", "Ascending", "昇順"),
    ("users", "Descending", "降順"),
    ("users", "Actions", "操作"),
    (
        "users",
        "Imported byline only",
        "移行元の執筆者（署名のみ）",
    ),
    ("users", "Network operator", "ネットワーク運用者"),
    ("users", "My profile", "プロフィール"),
    ("users", "New role for", "新しい権限グループ:"),
    (
        "users",
        "Choose a different role.",
        "変更後の権限グループを選択してください。",
    ),
    (
        "users",
        "Revoke sessions, reset links and application passwords?",
        "セッション、再設定リンク、アプリケーションパスワードを失効させますか？",
    ),
    ("users", "Role changed.", "権限グループを変更しました。"),
    ("users", "Add user", "ユーザーを追加"),
    ("users", "Username", "ユーザー名"),
    ("users", "Password", "パスワード"),
    ("users", "Account created.", "アカウントを作成しました。"),
    ("users", "subscriber", "購読者"),
    ("users", "contributor", "寄稿者"),
    ("users", "author", "投稿者"),
    ("users", "editor", "編集者"),
    ("users", "administrator", "管理者"),
    ("users", "No items found.", "該当する項目はありません。"),
    ("nav", "Overview", "ダッシュボード"),
    ("nav", "Posts", "投稿"),
    ("nav", "Pages", "固定ページ"),
    ("nav", "Patterns", "パターン"),
    ("nav", "Navigation", "ナビゲーション"),
    ("nav", "Media", "メディア"),
    ("nav", "Categories", "カテゴリー"),
    ("nav", "Tags", "タグ"),
    ("nav", "Comments", "コメント"),
    ("comments", "All", "すべて"),
    ("comments", "Pending", "承認待ち"),
    ("comments", "Approved", "承認済み"),
    ("comments", "Spam", "スパム"),
    ("comments", "Trash", "ゴミ箱"),
    ("comments", "Approve", "承認"),
    ("comments", "Hold", "承認待ちに戻す"),
    ("comments", "Mark as spam", "スパムにする"),
    ("comments", "Move to Trash", "ゴミ箱へ移動"),
    ("comments", "All types", "すべての種類"),
    ("comments", "Comment", "コメント"),
    ("comments", "Pingback", "ピンバック"),
    ("comments", "Trackback", "トラックバック"),
    ("comments", "Quick Edit", "クイック編集"),
    ("comments", "Reply", "返信"),
    ("comments", "Post", "投稿"),
    ("comments", "In reply to", "返信先"),
    ("comments", "Comments", "コメント"),
    ("comments", "Status", "ステータス"),
    ("comments", "Type", "種類"),
    ("comments", "Search", "検索"),
    ("comments", "Filter", "絞り込む"),
    ("comments", "Clear filters", "絞り込みを解除"),
    ("comments", "Select page", "このページをすべて選択"),
    ("comments", "Bulk actions", "一括操作"),
    ("comments", "Choose an action", "操作を選択"),
    ("comments", "Apply", "適用"),
    ("comments", "Select", "選択"),
    ("comments", "Author", "投稿者"),
    ("comments", "Moderation", "操作"),
    ("comments", "Changes saved.", "変更を保存しました。"),
    (
        "comments",
        "Saved. Reload to see the updated list.",
        "保存しました。一覧を再読み込みしてください。",
    ),
    (
        "comments",
        "Discard unsaved comment text?",
        "保存していないコメントを破棄しますか？",
    ),
    (
        "comments",
        "Select comments and an action.",
        "対象のコメントと操作を選んでください。",
    ),
    (
        "comments",
        "Apply to the selected comments?",
        "選択したコメントに適用しますか？",
    ),
    ("comments", "Publish reply", "返信を公開"),
    ("comments", "Save changes", "変更を保存"),
    ("comments", "Cancel", "キャンセル"),
    (
        "comments",
        "Enter a comment.",
        "コメントを入力してください。",
    ),
    (
        "comments",
        "No items found.",
        "該当するコメントはありません。",
    ),
    ("comments", "← Previous", "← 前へ"),
    ("comments", "Next →", "次へ →"),
    ("nav", "Appearance", "外観"),
    ("nav", "Widgets", "ウィジェット"),
    (
        "widgets",
        "The list changed. Reload before editing.",
        "一覧が更新されました。再読み込みしてから編集してください。",
    ),
    ("widgets", "Sidebar", "サイドバー"),
    ("widgets", "Inactive widgets", "使用停止中のウィジェット"),
    ("widgets", "Edit", "編集"),
    ("widgets", "Move up", "上へ"),
    ("widgets", "Move down", "下へ"),
    ("widgets", "Deactivate", "使用停止"),
    ("widgets", "Delete permanently", "完全に削除"),
    ("widgets", "No widgets.", "ウィジェットはありません。"),
    ("widgets", "Widgets", "ウィジェット"),
    ("widgets", "View site", "サイトを表示"),
    (
        "widgets",
        "Active widgets follow the optional pattern in layouts that include {{sidebar}}. Inactive widgets stay private.",
        "有効なウィジェットは {{sidebar}} を含むレイアウトで、選択したパターンの後に表示されます。使用停止中のものは非公開です。",
    ),
    ("widgets", "Destination", "配置先"),
    ("widgets", "Block source", "ブロックのソース"),
    (
        "widgets",
        "Up to 32 KiB per widget. The two lists share a 24-widget and 64 KiB limit.",
        "1件32 KiBまで。両方の一覧を合わせて24件、合計64 KiBが上限です。",
    ),
    ("widgets", "Save widget", "ウィジェットを保存"),
    ("widgets", "New widget", "新しいウィジェット"),
    (
        "widgets",
        "Discard your unsaved widget changes?",
        "未保存の変更を破棄しますか？",
    ),
    ("widgets", "Widgets saved.", "ウィジェットを保存しました。"),
    (
        "widgets",
        "Saved, but refresh failed. Reload the page.",
        "保存しましたが、表示の更新に失敗しました。再読み込みしてください。",
    ),
    (
        "widgets",
        "Enter block source.",
        "ブロックのソースを入力してください。",
    ),
    (
        "widgets",
        "Change the public sidebar now?",
        "公開中のサイドバーを今すぐ変更しますか？",
    ),
    (
        "widgets",
        "Save your edits or open a new widget first.",
        "編集内容を保存するか、新しいウィジェットを開いてください。",
    ),
    (
        "widgets",
        "Move this widget to the inactive list?",
        "このウィジェットを使用停止中の一覧に移しますか？",
    ),
    (
        "widgets",
        "Permanently delete this inactive widget?",
        "使用停止中のこのウィジェットを完全に削除しますか？",
    ),
    ("site_editor", "Transfer design", "デザインの移行"),
    (
        "site_editor",
        "Back to site editor",
        "サイトエディターに戻る",
    ),
    (
        "site_editor",
        "Only published overrides move. Check the file for private text or links. Install the same trusted theme build separately.",
        "公開中のカスタマイズだけを移行します。ファイル内の非公開情報やリンクを確認し、信頼できる同一版のテーマを別途インストールしてください。",
    ),
    (
        "site_editor",
        "Download live overrides",
        "公開中のカスタマイズをダウンロード",
    ),
    (
        "site_editor",
        "Choose a design file (JSON, up to 3 MiB)",
        "デザインファイルを選択（JSON、最大 3 MiB）",
    ),
    (
        "site_editor",
        "Review before publishing. Entries not in the file and private copies stay untouched.",
        "公開前に変更内容を確認してください。ファイルに含まれない項目と非公開の作業コピーは変更しません。",
    ),
    ("site_editor", "Review changes", "変更を確認"),
    (
        "site_editor",
        "Publish reviewed changes",
        "確認済みの変更を公開",
    ),
    (
        "site_editor",
        "No published overrides to export.",
        "公開中のカスタマイズはありません。",
    ),
    ("site_editor", "Current source", "現在のソース"),
    ("site_editor", "Incoming source", "移行元のソース"),
    ("site_editor", "Validated output", "検証結果"),
    ("site_editor", "Changes to review:", "確認が必要な変更："),
    ("site_editor", "Already up to date.", "変更はありません。"),
    (
        "site_editor",
        "Publish all reviewed changes now?",
        "確認した変更をすべて公開しますか？",
    ),
    (
        "site_editor",
        "Design published. Review the public site.",
        "デザインを公開しました。サイトで表示を確認してください。",
    ),
    ("site_editor", "add", "追加"),
    ("site_editor", "replace", "置換"),
    ("site_editor", "keep", "変更なし"),
    ("nav", "Site editor", "サイトエディター"),
    ("nav", "Plugins", "プラグイン"),
    ("nav", "Users", "ユーザー"),
    ("nav", "Tools", "ツール"),
    ("nav", "Site Health", "サイトヘルス"),
    ("tools", "Tools", "ツール"),
    ("tools", "Import", "インポート"),
    ("tools", "Export", "エクスポート"),
    (
        "tools",
        "Import WordPress content",
        "WordPress のコンテンツをインポート",
    ),
    (
        "tools",
        "Export WordPress content",
        "WordPress のコンテンツをエクスポート",
    ),
    (
        "tools",
        "Choose a trusted UTF-8 WXR file (up to 1 MiB). Preview rolls back all changes.",
        "信頼できる UTF-8 の WXR ファイル（1 MiB 以下）を選んでください。プレビューでは変更を保存しません。",
    ),
    (
        "tools",
        "Back up this site first. Media files are not downloaded. Use the offline importer for larger files or local uploads.",
        "事前にサイトをバックアップしてください。メディアはダウンロードしません。大きなファイルや手元のメディアにはオフライン移行ツールを使ってください。",
    ),
    (
        "tools",
        "This WXR file includes private content, comments and metadata. Store it privately. It is not a full backup and excludes media files.",
        "WXR には非公開のコンテンツ、コメント、メタデータが含まれます。厳重に保管してください。メディアのファイルは含まれず、完全なバックアップにはなりません。",
    ),
    (
        "tools",
        "WordPress export (.xml)",
        "WordPress のエクスポートファイル (.xml)",
    ),
    ("tools", "Preview import", "インポートをプレビュー"),
    ("tools", "Review import", "内容を確認"),
    ("tools", "New records", "新規レコード"),
    ("tools", "Published status", "公開ステータス"),
    ("tools", "Scheduled status", "予約ステータス"),
    ("tools", "Previously imported", "インポート済み"),
    ("tools", "Disabled authors", "無効な投稿者アカウント"),
    ("tools", "Comments", "コメント"),
    ("tools", "New terms", "新規ターム"),
    ("tools", "Missing media", "ファイル未登録のメディア"),
    (
        "tools",
        "Protected items made private",
        "非公開に変更したパスワード保護項目",
    ),
    (
        "tools",
        "Unsupported types made private",
        "非公開に変更した未対応タイプ",
    ),
    ("tools", "Slug changes", "スラッグの変更"),
    ("tools", "Missing parents", "親が不明の項目"),
    (
        "tools",
        "Check the results and approve within ten minutes. A different file needs a new preview.",
        "内容を確認し、10 分以内に承認してください。ファイルを変更した場合は再度プレビューしてください。",
    ),
    (
        "tools",
        "I have reviewed the preview. Published content may go live immediately, and scheduled items may publish later.",
        "プレビューを確認しました。公開済みの内容はすぐに公開され、予約済みの項目も後から公開される場合があります。",
    ),
    (
        "tools",
        "I understand this download contains private information.",
        "ダウンロードに非公開の情報が含まれることを確認しました。",
    ),
    ("tools", "Current password", "現在のパスワード"),
    ("tools", "Apply import", "インポートを実行"),
    ("tools", "Download WXR", "WXR をダウンロード"),
    ("tools", "Download started.", "ダウンロードを開始しました。"),
    ("tools", "Import complete.", "インポートが完了しました。"),
    (
        "tools",
        "Preview ready. No records were saved.",
        "プレビューが完了しました。レコードは保存していません。",
    ),
    (
        "tools",
        "Check the file, sign-in and password, then try again.",
        "ファイル、ログイン状態、パスワードを確認してから再試行してください。",
    ),
    (
        "tools",
        "This preview is no longer current. Preview again.",
        "このプレビューは有効期限切れか、状況が変わりました。再度プレビューしてください。",
    ),
    (
        "tools",
        "Select a UTF-8 WXR file of at most 1 MiB.",
        "1 MiB 以下の UTF-8 WXR ファイルを選択してください。",
    ),
    (
        "tools",
        "Review the confirmation and enter your current password.",
        "確認欄にチェックし、現在のパスワードを入力してください。",
    ),
    (
        "tools",
        "Connection interrupted. Check the site before retrying.",
        "通信が中断しました。再試行の前にサイトの状態を確認してください。",
    ),
    ("nav", "Settings", "設定"),
    ("nav", "Network sites", "ネットワーク内のサイト"),
    ("nav", "My profile", "プロフィール"),
    ("shell", "Administration", "管理画面"),
    ("landmark", "Administration", "管理メニュー"),
    ("shell", "Skip to content", "コンテンツへスキップ"),
    ("shell", "Log out", "ログアウト"),
    ("shell", "View site", "サイトを表示"),
    ("shell", "Loading…", "読み込み中…"),
    (
        "shell",
        "JavaScript is required for the editor. The REST API is also available.",
        "エディターの使用には JavaScript が必要です。REST API も利用できます。",
    ),
    ("settings", "Settings", "一般設定"),
    ("settings", "Site title", "サイトのタイトル"),
    ("settings", "Tagline", "キャッチフレーズ"),
    ("settings", "Site logo ID", "サイトロゴの ID"),
    ("settings", "Site icon ID", "サイトアイコンの ID"),
    ("settings", "No image", "画像なし"),
    ("settings", "Media library", "メディアライブラリ"),
    (
        "settings",
        "Choose from recent public images or enter a media ID. Icons must be square and at least 512 × 512 pixels. Use 0 to remove.",
        "最近の公開画像から選ぶかメディア ID を入力してください。アイコンは 512 × 512 ピクセル以上の正方形です。0 で解除できます。",
    ),
    ("settings", "Administration email", "管理者メールアドレス"),
    ("settings", "Site timezone", "サイトのタイムゾーン"),
    (
        "settings",
        "Use UTC, an IANA city such as Asia/Tokyo, or a fixed offset such as +05:45. Existing scheduled instants stay fixed.",
        "UTC、Asia/Tokyo などの IANA タイムゾーン、または +05:45 のような固定オフセットを指定してください。予約済みの公開時刻は変わりません。",
    ),
    ("settings", "Default post format", "既定の投稿フォーマット"),
    ("settings", "Emoticons", "顔文字"),
    ("settings", "Image sizes", "画像サイズ"),
    ("settings", "Thumbnail", "サムネイル"),
    ("settings", "Medium", "中サイズ"),
    ("settings", "Medium large", "中大サイズ"),
    ("settings", "Large", "大サイズ"),
    ("settings", "Width", "幅"),
    ("settings", "Height", "高さ"),
    ("settings", "Thumbnail crop", "サムネイルの切り抜き"),
    ("settings", "Center crop", "中央で切り抜く"),
    ("settings", "Fit inside", "縦横比を維持する"),
    (
        "settings",
        "Pixels, 0–2048. A single zero keeps proportions. Two zeroes disable a size. Changes do not replace existing files.",
        "単位はピクセル（0～2048）。片方だけ 0 にすると縦横比を維持し、両方 0 でそのサイズを無効にします。既存ファイルは置き換えません。",
    ),
    ("settings", "Convert on display", "表示時に絵文字に変換"),
    ("settings", "Leave as text", "テキストのまま表示"),
    ("settings", "Standard", "標準"),
    ("settings", "Aside", "アサイド"),
    ("settings", "Gallery", "ギャラリー"),
    ("settings", "Link", "リンク"),
    ("settings", "Image", "画像"),
    ("settings", "Quote", "引用"),
    ("settings", "Status", "ステータス"),
    ("settings", "Video", "動画"),
    ("settings", "Audio", "音声"),
    ("settings", "Chat", "チャット"),
    ("settings", "Date format", "日付形式"),
    ("settings", "Time format", "時刻形式"),
    ("settings", "Site language", "サイトの言語"),
    ("settings", "Week starts on", "週の開始曜日"),
    ("settings", "Sunday", "日曜日"),
    ("settings", "Monday", "月曜日"),
    ("settings", "Tuesday", "火曜日"),
    ("settings", "Wednesday", "水曜日"),
    ("settings", "Thursday", "木曜日"),
    ("settings", "Friday", "金曜日"),
    ("settings", "Saturday", "土曜日"),
    (
        "settings",
        "Permalink format (blank for plain links)",
        "パーマリンク形式（基本形式の場合は空欄）",
    ),
    ("settings", "Category base", "カテゴリーベース"),
    ("settings", "Tag base", "タグベース"),
    (
        "settings",
        "Use local paths like library/topics. Blank restores the default.",
        "library/topics のようなサイト内パスを指定します。空欄で既定値に戻ります。",
    ),
    ("settings", "Posts per page", "1ページに表示する投稿数"),
    ("settings", "Items per feed", "フィードに表示する投稿数"),
    ("settings", "Feed content", "フィードの表示内容"),
    ("settings", "Full articles", "全文"),
    ("settings", "Excerpts only", "抜粋のみ"),
    ("settings", "Header menu", "ヘッダーメニュー"),
    ("settings", "Sidebar pattern ID", "サイドバーのパターン ID"),
    ("settings", "No sidebar pattern", "パターンなし"),
    (
        "settings",
        "Use 0 to disable the pattern only. Active widgets are separate. Only layouts with {{sidebar}} show them.",
        "0 でパターンのみ無効になります。有効なウィジェットは別管理です。いずれも {{sidebar}} を含むレイアウトにのみ表示します。",
    ),
    ("settings", "Automatic page list", "自動の固定ページ一覧"),
    ("settings", "Homepage", "ホームページ"),
    ("settings", "Latest posts", "最新の投稿"),
    ("settings", "A static page", "固定ページ"),
    (
        "settings",
        "Homepage ID (0 = none)",
        "ホームページの固定ページ ID（未指定は 0）",
    ),
    (
        "settings",
        "Posts page ID (0 = none)",
        "投稿ページの固定ページ ID（未指定は 0）",
    ),
    (
        "settings",
        "Privacy policy page ID (0 = none)",
        "プライバシーポリシーの固定ページ ID（未指定は 0）",
    ),
    ("settings", "Comments on new posts", "新規投稿へのコメント"),
    ("settings", "Who may comment", "コメントできるユーザー"),
    ("settings", "Visitors and members", "訪問者と登録ユーザー"),
    (
        "settings",
        "Logged-in users only",
        "ログイン済みのユーザーのみ",
    ),
    (
        "settings",
        "Comments on older posts",
        "過去の投稿へのコメント",
    ),
    ("settings", "No age limit", "期限なし"),
    ("settings", "Close automatically", "自動で締め切る"),
    (
        "settings",
        "Days after publication (0 disables the cutoff)",
        "公開からの日数（0 で期限なし）",
    ),
    ("settings", "Open", "受け付ける"),
    ("settings", "Closed", "受け付けない"),
    ("settings", "Threaded comments", "コメントの階層表示"),
    ("settings", "Enable replies", "返信を有効にする"),
    ("settings", "Flat list", "階層なし"),
    ("settings", "Maximum levels", "最大階層数"),
    ("settings", "Comment pages", "コメントのページ分割"),
    ("settings", "Custom page size", "表示件数を指定"),
    ("settings", "Up to 100 per page", "1ページあたり最大100件"),
    ("settings", "Count per comment page", "コメント数の単位"),
    ("settings", "Top-level threads", "親コメントごと"),
    ("settings", "Individual comments", "コメントごと"),
    ("settings", "Show by default", "初期表示ページ"),
    ("settings", "Oldest page", "最初のページ"),
    ("settings", "Newest page", "最後のページ"),
    ("settings", "Top-level order", "親コメントの順序"),
    ("settings", "Oldest first", "古い順"),
    ("settings", "Newest first", "新しい順"),
    ("settings", "Comments per page", "1ページあたりのコメント数"),
    ("settings", "Comment moderation", "コメントの承認"),
    ("settings", "Require approval", "承認を必須にする"),
    ("settings", "Publish immediately", "すぐに公開する"),
    ("settings", "Subscriber registration", "購読者の登録"),
    ("settings", "Registration closed", "登録を許可しない"),
    (
        "settings",
        "Open (no email verification)",
        "登録を許可する（メール確認なし）",
    ),
    ("settings", "Search engines", "検索エンジン"),
    ("settings", "Allow indexing", "インデックスを許可する"),
    (
        "settings",
        "Discourage indexing",
        "インデックスを控えるよう求める",
    ),
    ("settings", "Save changes", "変更を保存"),
    ("settings", "Settings saved.", "設定を保存しました。"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn only_pinned_site_locale_is_selected() {
        assert_eq!(Locale::from_site("ja").html_lang(), "ja");
        for value in ["en_US", "", "ja-JP", "JA", "fr_FR", "<bad>"] {
            assert_eq!(Locale::from_site(value).html_lang(), "en");
            assert_eq!(Locale::from_site(value).messages("settings").count(), 0);
        }
    }

    #[test]
    fn contextual_lookup_falls_back_to_source_text() {
        let ja = Locale::from_site("ja");
        assert_eq!(ja.text("nav", "Settings"), "設定");
        assert_eq!(ja.text("settings", "Settings"), "一般設定");
        assert_eq!(ja.text("shell", "Administration"), "管理画面");
        assert_eq!(ja.text("landmark", "Administration"), "管理メニュー");
        assert_eq!(ja.text("shell", "Settings"), "Settings");
        assert_eq!(ja.text("settings", "Untranslated"), "Untranslated");
        assert_eq!(Locale::English.text("nav", "Posts"), "Posts");
    }

    #[test]
    fn no_duplicate_or_blank_catalog_entries() {
        let mut seen = BTreeSet::new();
        for &(context, source, translation) in JAPANESE {
            assert!(seen.insert((context, source)));
            assert!(!context.is_empty() && !source.is_empty() && !translation.is_empty());
        }
    }
}
