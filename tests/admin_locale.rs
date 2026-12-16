mod common;

use common::Site;
use serde_json::json;

#[tokio::test]
async fn saved_site_language_localizes_only_supported_admin_content() {
    let site = Site::new(true);
    let admin = site.admin().await;
    let settings = "/wp-admin/options-general.php";
    let browse = |path| site.request(&admin, "GET", path, &[("accept-language", "ja")], vec![]);
    let initial = browse(settings).await.expect(200).text();
    assert!(initial.contains(r#"<html lang="en">"#));
    assert!(initial.contains(">Settings</a>"));
    assert!(!initial.contains("data-settings-catalog="));
    let editor = "/wp-admin/post-new.php";
    let en = browse(editor).await.expect(200).text();
    assert!(!en.contains("data-editor-catalog="));

    site.api(&admin, "POST", "settings", json!({"language":"ja"}))
        .await
        .expect(200);
    let translated = browse(settings).await.expect(200).text();
    for text in [
        r#"<html lang="ja">"#,
        r#"aria-label="管理メニュー""#,
        r#">設定</a>"#,
        r#"id="panel" lang="ja""#,
        "&quot;Settings&quot;:&quot;一般設定&quot;",
        "カテゴリーベース",
        "タグベース",
        "Testing &amp; Notes",
    ] {
        assert!(translated.contains(text), "missing {text}");
    }
    let plugins = browse("/wp-admin/plugins.php").await.expect(200).text();
    assert!(plugins.contains(r#"id="panel" lang="ja""#));
    assert!(plugins.contains("data-plugins-catalog="));
    assert!(plugins.contains("ネイティブプラグイン"));
    assert!(plugins.contains("編集時のみ"));
    let posts = browse("/wp-admin/edit.php").await.expect(200).text();
    assert!(posts.contains(">投稿</a>"));
    assert!(posts.contains(r#"id="panel" lang="en""#));
    assert!(!posts.contains("data-settings-catalog="));
    assert!(!posts.contains("data-editor-catalog="));
    let edit = browse(editor).await.expect(200).text();
    assert!(edit.contains(r#"id="panel" lang="ja""#));
    assert!(edit.contains("data-editor-catalog="));
    for msg in [
        "&quot;Browse blocks&quot;:&quot;ブロック一覧&quot;",
        "投稿を編集",
        "アイキャッチ画像に設定",
        "アイコンを選ぶ",
        "未対応のブロックです。",
        "要確認のブロックは {n} 件です。",
        "読み上げ用のラベル（装飾用なら空欄）",
        "メニューソース",
        "直前の編集を取り消しました",
        "脚注を作成するには HTTPS",
        "作業コピーを保存",
        "編集中のテキスト",
        "非公開にされた画像",
        "再読み込みの前にローカルコピー",
    ] {
        assert!(edit.contains(msg), "missing {msg}");
    }
    assert!(!edit.contains("data-settings-catalog="));
    site.api(&admin, "POST", "users/me", json!({"locale":"en_US"}))
        .await
        .expect(200);
    assert_eq!(browse(editor).await.expect(200).text(), en);
    site.api(&admin, "POST", "users/me", json!({"locale":""}))
        .await
        .expect(200);
    assert_eq!(browse(editor).await.expect(200).text(), edit);

    site.api(&admin, "POST", "settings", json!({"language":"ja-JP"}))
        .await
        .expect(400);
    assert!(
        browse(settings)
            .await
            .expect(200)
            .text()
            .contains(r#"<html lang="ja">"#)
    );
    site.api(&admin, "POST", "settings", json!({"language":"en_US"}))
        .await
        .expect(200);
    assert_eq!(browse(settings).await.expect(200).text(), initial);
    assert_eq!(browse(editor).await.expect(200).text(), en);
}
