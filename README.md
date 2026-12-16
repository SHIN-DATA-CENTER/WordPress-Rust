# WordPress-Rust

**WordPress 7.2 の PHP サーバー処理を Rust で再実装する独立した開発ブランチです。** 公式プロジェクトでも、完全互換版でもありません。実データ・本番環境への導入前に [対応表](docs/COMPATIBILITY.md) を確認してください。

- [main](https://github.com/SHIN-DATA-CENTER/WordPress-Rust/tree/main) は公式配布版の変更なしのコピーです。原本の Git ツリーは `ff2ff148b22ff7b3e3d28541e3f8a466d958a3fc`。
- [WordPress/WordPress 7.2](https://github.com/WordPress/WordPress/commit/911ec97ba04253128a0d7c90a0dad65341a33ca4) を基準とし、著作権表示と [GPL ライセンス](license.txt) を保持しています。
- `port/wordpress-rust` は原本を比較用に残し、`src/`、`assets/`、`tests/` に Rust 実装とブラウザ用資材を追加します。Rust バイナリは PHP・Apache・Node.js を実行せず、作業ツリーも配信しません。**このリポジトリ全体を PHP 対応の Web ルートに配置しないでください。**

## PHP を含まない検証用パッケージ

`cargo build --release --locked` の実行後、同じバイナリで `package-runtime 新規フォルダ` → `verify-runtime 同じフォルダ`。公式比較用 PHP 原本・サイトデータ・秘密情報は対象外。Rust サーバー、組み込みエディタ、TS/JS 製のテーマ例、ライセンス等を別フォルダで動かせます。[作成・照合・起動](docs/RUNTIME.md)を参照してください。公開リリースではありません。

## ローカル起動

以前の Rust 版（DB スキーマ v1 / v2 / v3）を使っていた場合は、書き込みとサーバーを停止し、各サイトで [バックアップ付き更新](docs/OPERATIONS.md) を実施してください。新規環境では不要です。

Rust stable、C コンパイラ、リンカが必要です（SQLite はビルドに同梱）。以下は PowerShell 7 の例です。新規検証用ディレクトリを使い、管理者パスワードや実サイトの秘密情報は Git に入れないでください。

```powershell
git clone --branch port/wordpress-rust https://github.com/SHIN-DATA-CENTER/WordPress-Rust.git
cd WordPress-Rust
cargo build --locked
$env:WP_TITLE = 'My journal'
$env:WP_ADMIN_USER = 'editor'
$env:WP_ADMIN_EMAIL = 'editor@example.test'
$env:WP_ADMIN_PASSWORD = Read-Host -MaskInput 'New password (12+ characters)'
try { cargo run --locked -- install } finally { Remove-Item Env:WP_ADMIN_PASSWORD }
cargo run --locked -- serve
```

- 公開画面: <http://127.0.0.1:8787/>
- 管理画面: <http://127.0.0.1:8787/wp-admin/>
- REST: <http://127.0.0.1:8787/wp-json/wp/v2/posts>
- インストール時の表示言語は `WP_LANGUAGE=ja`（日本語）、未指定なら `en_US`（英語）。初回セットアップ画面ではキーの入力前に言語を選びます。ログイン画面の言語はサイト・個人設定とは別に変更できます。[対応範囲](docs/OPERATIONS.md#setup-and-login-language)。
- 停止: Ctrl+C。既存 DB は再初期化せず `serve` で再利用します。初回サンプルが不要ならインストール時のみ `WP_EMPTY=1` を指定してください。

CLI の代わりに初回セットアップ画面を使う場合は、空の作業ディレクトリで 32 バイト以上のランダムな `WP_SETUP_KEY` を環境変数に設定して起動し、`/wp-admin/install.php` で入力します。設定後はプロセスを止め、キーを環境から外して再起動します。通常は CLI を推奨します。

| 環境変数 | 既定値 | 用途 |
|---|---|---|
| WP_DATA_DIR | `var` | DB・画像の保存先。公開ディレクトリ外の自分専用フォルダを指定 |
| WP_LISTEN | `127.0.0.1:8787` | ループバック限定の待受アドレス |
| WP_ORIGIN | 待受アドレスの HTTP URL | リンク・同一オリジン判定。外部ホストは HTTPS 必須 |
| WP_SITE | 未指定 | CLI で対象にする独立サイトの英小文字スラッグ。例: `journal` → `/sites/journal/` |

```text
wordpress-rust site-list          独立サイト一覧
wordpress-rust check              SQLite 整合性と外部キーの検査
wordpress-rust cron               期限到来分の予約公開・セッション整理
wordpress-rust backup PATH        新規ファイルに DB をバックアップし再検査
wordpress-rust verify-backup PATH [--expect SHA256]
wordpress-rust restore-backup PATH NEW_DATA_DIR [--dry-run | --apply PLAN_SHA256]
```

バックアップには認証情報・セッション・非公開記事・画像も含まれます。Git や公開サーバーへ置かず、厳格にアクセスを制限してください。

[REST クライアント向けの例](docs/REST.md) には投稿・固定ページ・分類の検索、階層フィルター、関連データの取得、ページ移動、[一括書き込み](docs/REST.md#batch-writes)、レスポンスの受け取り方をまとめています。

アカウント管理、15分のワンタイム再設定リンク、REST 認証、パーマリンク設定、サブサイトは [運用ガイド](docs/OPERATIONS.md) を参照してください。

複数サイトを一括で管理する場合は [Network sites](docs/NETWORK.md) を参照。管理者であっても `network grant LOGIN` による明示的な許可と再ログインが必要です。サイト作成、アーカイブ・再開、全サイトのバックアップと整合性確認に対応します。ユーザーとログイン状態はサイトごとに独立しています。

日時を日本時間で扱う場合は **Settings → Site timezone** を `Asia/Tokyo` に設定します。予約投稿、日付別 URL、カレンダー、移行データの [時刻変換](docs/OPERATIONS.md#timezones-and-publication-dates) に対応。DB、予約実行、REST の `date_gmt` は UTC のままです。

## ブロック編集

管理画面の投稿・固定ページで **Visual editor** を選ぶと、WordPress 7.2 同梱の Gutenberg を読み込みます。段落・見出しなどの編集、標準ブロック記法との切り替え、Rust 側の一部動的ブロック描画に対応しています。既存の HTML や未対応ブロックはソースモードのまま扱います。[範囲と制約](docs/BLOCK-EDITOR.md)

保存できないときは、編集中のタブを閉じる前に[暗号化した控え](docs/BLOCK-EDITOR.md#encrypted-local-copy)をダウンロードできます。別のパスフレーズが必要で、再発行はできません。対象はタイトル・本文・対応する脚注・抜粋です。再読込後に同じ画面で変更点を比べ、必要な項目だけを反映します。反映後は明示的に保存するまで自動保存されません。

**Patterns** では、同期パターン・一部上書き・挿入時に独立するコピーを選べます。[WordPress 標準のパターン JSON](docs/BLOCK-EDITOR.md#exchange-standalone-pattern-json) は管理画面・CLI のどちらからも受け渡せます。インポートは内容を確認してから下書きを作成し、他サイトの ID を含むパターンはそのまま取り込みません。

投稿編集の[カテゴリー・タグ・登録済み分類](docs/REST-TERMS.md#editing-assignments)は、検索や100件単位のページ移動をしても選択が残ります。「選択中」で見直してから記事を保存してください。

[カテゴリ・分類アーカイブ](docs/OPERATIONS.md#hierarchical-archive-links) では親子の階層を URL に反映し、親の一覧やフィードにも子の投稿が出ます。旧形式の単一スラッグ URL も利用できます。

[クエリーループ](docs/BLOCK-EDITOR.md#paginated-query-loops) は記事本文や同期パターンに配置できます。複数のループごとにページ番号を保持し、件数・範囲・前後リンクを Rust で描画します。アーカイブ全体の継承や JavaScript による部分更新は未対応です。

[一般設定](docs/OPERATIONS.md#site-logo-and-icon) から、メディアの画像をロゴとサイトアイコンに指定できます。独自テーマでは `{{siteLogo}}` または `{{siteLogoImage}}` を配置してください。

[著者と前後記事](docs/AUTHOR-BLOCKS.md)、[階層コメント](docs/COMMENT-THREADS.md)、[投稿・固定ページの一括操作](docs/BULK-ADMIN.md)、[分類 REST](docs/REST-TERMS.md) に対応。従来の WordPress メニューは [非公開の確認用データ](docs/CLASSIC-MENUS.md) として取り込みます。公開前にリンク先を点検してください。

## TypeScript / JavaScript テーマ

[テーマの作り方・導入・切り戻し](docs/THEMES.md) を参照。`themes/dist/` にビルド済みの TypeScript 版 Fieldnotes と JavaScript 版 After Hours があります。HTML は Rust が生成し、JS はブラウザでのみ動作します。テーマのインストールは信頼済みファイルをローカル CLI で行い、管理画面の Appearance または CLI で切り替えます。

既存テーマの画像を含む挿入パターンは [ローカル画像の確認と取り込み](docs/THEMES.md#reviewed-starter-images) が必要です。変換やインストールだけでは画像を公開しません。

既存テーマは [オフライン変換ツール](docs/THEME-CONVERSION.md) の `theme convert SOURCE --dry-run` で互換性を確認できます。`--parent` で親テーマを指定した子テーマの移行、`--variation` で対応する配色・書体の選択もできます。ブロックテーマの共通ヘッダー・フッターは [テーマ部品](docs/THEMES.md#shared-parts) に変換し、検索フォームは現在のサイトを対象にします。本家 7.2 同梱の 16 テーマで TS / JS 出力・再ビルドと導入・表示を確認済みですが、すべて部分変換です。PHP の任意ロジックは実行せず、未対応部分をレポートします。

[一覧ページの件数とページ送り](docs/THEMES.md#listing-totals-and-page-links)もテンプレートで指定できます。同じテーマ構成の別サイトへは、[編集中の下書きを除くテンプレートとスタイルの移行](docs/SITE-EDITOR.md#transfer-design)を利用できます。

[サイトエディター](docs/SITE-EDITOR.md) ではサイト・テーマ単位でテンプレート、ヘッダー、フッター、配色、文字と幅を編集・復元できます。WXR / SQL から取り込んだ保存済みデザインは自動で公開されません。管理者が内容を確認し、対応するものだけを個別に適用します。完全なビジュアル編集や任意の PHP には非対応です。

## カスタム投稿・タクソノミー・フィールド

[ネイティブ拡張 v1](docs/EXTENSIONS.md) のローカル JSON を登録して利用できます。例の `docs/examples/library.json` は書籍・ジャンル・ISBN・刊行年などの項目を登録します。管理画面、公開ページ、REST、フィード、WXR に対応します。既存の PHP プラグインをそのまま実行する機能ではありません。

## WordPress からのコンテンツ移行

分割された WXR は [join-wxr](docs/MIGRATION.md#split-wxr-exports) で照合・統合してから取り込みます。2～32ファイル、展開後合計64 MiBまで。`--apply` なしではプレビューのみです。[ネットワークの公開ブログを1件選ぶ SQL 移行](docs/MYSQL-IMPORT.md#select-one-public-multisite-blog)とは別の機能です。

旧ウィジェットは通常の SQL 移行とは別に、[import-widgets](docs/WIDGETS.md) で変換候補と非対応数を確認できます。承認した内容だけをエリア別の同期パターン下書きとして保存し、自動公開やテーマ変更はしません。

移行前の[プラグイン由来データの棚卸し](docs/PLUGIN-INVENTORY.md)は `plugin-inventory wxr FILE` または `plugin-inventory mysql FILE [--prefix wp_]`。DB を開かず、項目名・値を表示せず、ACF の参照候補や WooCommerce 系の対象外テーブルなどを件数で確認できます。プラグインを実行・変換する機能ではありません。

MySQL / MariaDB の既存 SQL ダンプは [オフライン移行ガイド](docs/MYSQL-IMPORT.md) の `import-mysql` を利用できます。DB サーバーに直接接続せず、ローカルファイルから読み取り、Rust 版の SQLite に取り込みます。実行前に `--dry-run` で件数・未対応項目を確認してください。

移行元の URL を引き継ぐには、SQL 取込時の [本文内リンク変換](docs/MYSQL-IMPORT.md#optional-source-permalinks) と、WXR / SQL 取込後の [旧パスからの 301 転送](docs/MIGRATION.md#reviewed-inbound-redirects) を別々に確認してください。後者は `import-redirects` の計画を確認し、対象 URL と SHA-256 が一致した場合だけ追加・解除します。

著者の対応付けは [user imported-authors / reassign-import](docs/MIGRATION.md#reassign-reviewed-bylines) で、検証済みローカルアカウントに移管する記事を確認し、承認した範囲のみ反映できます。公開済みのものが既定で、非公開分は別途確認します。パスワード・権限・次回の取り込み先は変更しません。

後から入手した添付ファイルは [reconcile-attachments](docs/MIGRATION.md#recover-missing-originals) で照合・ドライラン後に復旧できます。復旧時に自動公開はしません。

Rust 版同士では [WXR と添付ファイルをまとめた移行](docs/MIGRATION.md#portable-media-bundles) ができます。`export-bundle NEW_DIR` → `verify-bundle DIR` → 移行先で `import-bundle DIR --dry-run`。件数と未解決リンクを確認し、問題なければ `--dry-run` を外します。非公開本文や個人情報を含み、暗号化されません。DB の完全な複製には `backup` を使ってください。

WordPress のエクスポート形式 WXR 1.2 を対象とした [ドライラン・移行・再出力手順](docs/MIGRATION.md) を用意しています。既存ユーザーの認証は引き継がず、外部画像は取りに行きません。添付ファイルはローカルコピーを明示してください。画像・一部音声動画・PDF の取り扱いは [メディア運用ガイド](docs/OPERATIONS.md#media-library) を参照。アップロードしたファイル自体は公開されるので、非公開情報は入れないでください。

階層ページは、たとえば `/map/north/` と `/atlas/north/` のように親が異なる同名ページを維持します。親 ID の変更や子が先に現れる XML にも対応し、同じ親で重複した場合のみ該当名に連番を付けます。既存の Rust 版で既に変更された名前は、意図した変更か区別できないため DB 更新時に自動改名しません。

## 検証

```text
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
node --check assets/admin.js
node --check assets/private-drafts.js
node --check assets/editor.js
node --check assets/block-focus.js
node --check assets/theme-runtime.js
node --test tests/private-drafts.test.mjs tests/admin-shortcuts.test.mjs tests/admin-taxonomy.test.mjs tests/admin-locale.test.mjs tests/admin-bulk.test.mjs tests/admin-menus.test.mjs tests/admin-tools.test.mjs tests/admin-media.test.mjs tests/admin-comments.test.mjs tests/admin-sessions.test.mjs tests/admin-themes.test.mjs tests/admin-image-picker.test.mjs tests/admin-patterns.test.mjs tests/admin-design.test.mjs tests/admin-widgets.test.mjs tests/admin-plugins.test.mjs tests/admin-retirement.test.mjs tests/public-tabs.test.mjs tests/public-playlist.test.mjs tests/block-focus.test.mjs
node --test tests/migration-acceptance.mjs tests/outline-acceptance.mjs tests/draft-recovery-acceptance.mjs
npm --prefix themes test
npm --prefix themes run test:conversion
```

[単一サイトの復元](docs/OPERATIONS.md#single-site-restore-drill) は停止中の信頼済みバックアップから未使用のディレクトリにだけ行います。ハッシュ・表定義・整合性と復元計画を確認し、復元側のセッション、アプリパスワード、一時許可などを無効化します。認証情報を含むため、保管先は非公開にしてください。

[実 CLI による移行受入試験](docs/MIGRATION-ACCEPTANCE.md) と [保存形式別の 115 下書き検証](docs/BLOCK-EDITOR.md#edit-one-part-of-a-mixed-document) は Node 24.4 以上とデバッグビルドを使用します。

`tests/live.rs` は本物の実行ファイルを一時ディレクトリと OS が選んだループバックポートで起動し、初期化・ログイン・公開・再起動・バックアップを検証します。WordPress 本家とのデータ互換性や、サーバー公開の安全性を証明するものではありません。
