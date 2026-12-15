use super::{Ctx, Http, Locale, Result, Role, esc};
use crate::health::{self, Status, Test};
type Label = (&'static str, &'static str);
fn copy(test: Test) -> (Label, Label) {
    use Test::*;
    match test {
        SiteUrl => (
            ("Site URL", "サイト URL"),
            (
                "Check WP_ORIGIN against this site's saved home and site URL before switching traffic.",
                "公開前に WP_ORIGIN と保存済みのホーム URL・サイト URL を照合してください。",
            ),
        ),
        FrontPages => (
            ("Home and posts pages", "ホームページと投稿ページ"),
            (
                "Select published, distinct pages for the home and posts views, or use the latest posts.",
                "ホームと投稿一覧には別の公開済みページを指定するか、最新の投稿を使用してください。",
            ),
        ),
        ScheduledEvents => (
            ("Scheduled publication", "予約投稿"),
            (
                "Publication is more than five minutes late. Check the server or run the cron command after reviewing the queue.",
                "公開予定を5分以上過ぎています。サーバーの動作を確認し、予約内容を確認してから必要に応じて cron コマンドを実行してください。",
            ),
        ),
        ThemeFallback => (
            ("Selected theme", "選択中のテーマ"),
            (
                "The built-in fallback is serving this site. Check the theme package or select a working theme in Appearance.",
                "組み込みの代替テーマで表示中です。テーマのパッケージを確認するか、動作するテーマに切り替えてください。",
            ),
        ),
        PublicOriginals => (
            ("Public media originals", "公開メディアの元ファイル"),
            (
                "Some public attachments have no stored original. Verify the export and restore missing files from your own backup.",
                "一部の公開メディアに元ファイルがありません。エクスポート内容を照合し、バックアップから復元してください。",
            ),
        ),
        PendingImports => (
            (
                "Private media awaiting import",
                "取り込み待ちの非公開メディア",
            ),
            (
                "Review the upload bundle and use reconcile-attachments for missing imports. Recovery does not make files public.",
                "アップロード一式を確認し、不足したファイルは reconcile-attachments で取り込めます。復旧しても公開されません。",
            ),
        ),
        ImageSizes => (
            ("Missing image sizes", "不足している画像サイズ"),
            (
                "Open Media and choose Rebuild missing sizes on each affected image. The original remains unchanged.",
                "メディアで該当する画像の「Rebuild missing sizes」を選択してください。元画像は変更されません。",
            ),
        ),
        FeaturedImages => (
            ("Featured images", "アイキャッチ画像"),
            (
                "Review published items that refer to unavailable featured images. Select a public image or clear the reference.",
                "利用できないアイキャッチ画像を参照する公開済みの投稿を確認し、公開画像に差し替えるか指定を解除してください。",
            ),
        ),
    }
}

pub(super) fn panel(c: &Ctx, r: &Http, locale: Locale) -> Result<String> {
    c.require(Role::Administrator)?;
    let info = r.q.only("tab", &["status", "debug"], "status")? == "debug";
    let report = health::inspect(c.db, &c.base)?;
    let t = |pair: Label| {
        if locale == Locale::Japanese {
            pair.1
        } else {
            pair.0
        }
    };
    let title = t(("Site Health", "サイトヘルス"));
    let lang = locale.html_lang();
    let mut html = format!(
        r#"<section id="panel" lang="{lang}" aria-labelledby="health-heading"><h1 id="health-heading">{title}</h1><nav class="actions" aria-label="{title}">"#
    );
    for (selected, query, label) in [
        (!info, "", ("Status", "ステータス")),
        (info, "?tab=debug", ("Info", "情報")),
    ] {
        let active = if selected {
            r#" aria-current="page""#
        } else {
            ""
        };
        html.push_str(&format!(
            r#"<a href="{}/wp-admin/site-health.php{query}"{active}>{}</a>"#,
            c.prefix,
            t(label)
        ));
    }
    html.push_str("</nav>");
    if info {
        let i = &report.info;
        let caption = t(("About this installation", "このサイトの構成"));
        html.push_str(&format!(
            r#"<div class="table-scroll"><table><caption>{caption}</caption><tbody>"#
        ));
        for (label, value) in [
            (
                ("Rust package version", "Rust パッケージのバージョン"),
                i.version.to_owned(),
            ),
            (
                ("Native schema", "データベースのスキーマバージョン"),
                i.schema.to_string(),
            ),
            (
                ("Upload limit (bytes)", "アップロード上限（バイト）"),
                i.upload_bytes.to_string(),
            ),
            (("Published posts", "公開済みの投稿"), i.posts.to_string()),
            (
                ("Published pages", "公開済みの固定ページ"),
                i.pages.to_string(),
            ),
            (("Attachments", "添付ファイル"), i.attachments.to_string()),
            (("User accounts", "ユーザーアカウント"), i.users.to_string()),
            (
                ("Active plugins", "有効なプラグイン"),
                i.active_plugins.to_string(),
            ),
            (
                ("Installed plugins", "インストール済みプラグイン"),
                i.installed_plugins.to_string(),
            ),
        ] {
            html.push_str(&format!(
                r#"<tr><th scope="row">{}</th><td>{}</td></tr>"#,
                t(label),
                esc(&value)
            ));
        }
        html.push_str("</tbody></table></div>");
    } else {
        let note = t((
            "These checks read this site's local records only. They do not test external services or make repairs.",
            "このサイトの保存済みデータのみを確認します。外部接続テストや自動修復は行いません。",
        ));
        let groups = [
            (Status::Critical, ("Critical issues", "重大な問題")),
            (
                Status::Recommended,
                ("Recommended improvements", "おすすめの改善"),
            ),
            (Status::Good, ("Passed checks", "問題のなかった項目")),
        ];
        let count = |level| {
            report
                .tests
                .iter()
                .filter(|item| item.status == level)
                .count()
        };
        html.push_str(&format!(r#"<p>{note}</p><div class="stats">"#));
        for (level, label) in groups {
            html.push_str(&format!(
                "<article><strong>{}</strong><span>{}</span></article>",
                count(level),
                t(label)
            ));
        }
        html.push_str("</div>");
        let affected = t(("Affected", "対象件数"));
        for (level, label) in groups {
            if count(level) == 0 {
                continue;
            }
            let heading = t(label);
            if level == Status::Good {
                html.push_str(&format!(
                    r#"<details class="card"><summary>{heading}</summary><ul>"#
                ));
            } else {
                html.push_str(&format!(r#"<section class="card"><h2>{heading}</h2>"#));
            }
            for item in report.tests.iter().filter(|item| item.status == level) {
                let (name, advice) = copy(item.test);
                if level == Status::Good {
                    html.push_str(&format!("<li>{}</li>", esc(t(name))));
                } else {
                    html.push_str(&format!(r#"<article><h3>{} <span class="pill">{affected}: {}</span></h3><p>{}</p></article>"#,esc(t(name)),item.affected,esc(t(advice))));
                }
            }
            html.push_str(if level == Status::Good {
                "</ul></details>"
            } else {
                "</section>"
            });
        }
    }
    html.push_str("</section>");
    Ok(html)
}
