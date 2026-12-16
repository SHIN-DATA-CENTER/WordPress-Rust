# WordPress テーマのオフライン変換

`wordpress-rust theme convert` は既存テーマの**静的に読み取れる部分**を [Native Theme API v1](THEMES.md) に変換するローカル CLI です。PHP を実行せず、元のテーマも書き換えません。DB の初期化、Node、ネット接続は変換に不要です。PHP の任意の処理やプラグインの動的ブロックを自動移植する機能ではありません。

## 1. レポートだけ確認

```text
wordpress-rust theme convert wp-content/themes/ipsum --dry-run
```

`installable` はパッケージ形式として成立するか、`partial` は置換・未対応項目があるかです。両方が true の場合、インストールできても元テーマとの完全一致を意味しません。実ファイルを作成しないドライランでも、構文エラーや危険なパスがあると失敗します。

- `templates` / `excluded_templates`: 採用されたビューと未移植テンプレート
- `mapped_blocks` / `unsupported_blocks`: ネイティブ表示へ統合した機能と未対応ブロック。マッピングは属性・並び・クエリ条件を含む完全再現ではありません。
- `php_hooks` / `dynamic_php` / `excluded_scripts`: 手作業で再実装する必要のある連携、動的コード、元スクリプト。静的検出なので網羅性は保証されません。
- `resolved_template_parts` / `unresolved_template_parts`: 採用したクラシック部品の参照と、採用できなかったクラシック／ブロック部品。代替や理由は `limitations` に記録します。
- `block_template_parts`: 共通部品として移行したヘッダーとフッターの元ファイル。`inline_template_parts` は各画面に直接展開した名前付き部品、`legacy_array_patterns` は旧形式の配列から読み取れた静的パターンです。
- `recovered_style_rules`: 元 CSS を直接使用できない場合に抽出した、色・書体などの静的セレクター数。ゼロの場合は元 CSS や生成したテーマトークンの扱いも確認してください。
- `converted_assets`: バンドルした画像・フォントの元ファイルと生成後の名前
- `limitations` / `fatal`: 近似・省略箇所、および変換を完了できない理由

## 親テーマからの継承とスタイル選択

[WordPress の子テーマ](https://developer.wordpress.org/themes/advanced-topics/child-themes/)を移行するときは、子の `style.css` に書かれた `Template:` とディレクトリ名が完全一致する親を **明示的に** 指定します。親を自動探索したり、ダウンロードしたりはしません。子の `index.php` や `templates/index.html` がなくても、親にある対応するファイルを利用できます。

```text
wordpress-rust theme convert LOCAL_CHILD --parent wp-content/themes/ipsum --dry-run
wordpress-rust theme convert LOCAL_CHILD NEW_DIR --parent wp-content/themes/ipsum --variation colors/01-blue-hour --variation typography/archivo --slug shoreline-blue --allow-partial
```

1. `parent_theme` で対象を確認し、`inherited_templates`（親側で見つけた候補）と `child_overrides`（同名の子側候補）を確認します。**実際に変換できた画面**は `templates` で確認してください。親由来のフック・スクリプト・資材名には `parent:` が付きます。
2. テンプレート・部品は同名なら子を優先し、なければ親から補います。`functions.php` は親子ともに実行しません。フックに依存する読み込み順序や親テーマ固有の動作は手動の実装対象です。出力は親・子どちらの入力ツリーにも置けません。両方のライセンス情報とルートにある対応形式の権利表示を `NOTICE.txt` とパッケージに収録します。
3. スタイルは親の `style.css`、子の `style.css` の順です。CSS 内の画像は各スタイルシートのあるテーマで解決するので、同じ相対名の画像でも混同しません。指定した親の `../DIRECTORY/style.css` を指す単純な行頭 `@import` は重複を避けるため取り除き、`parent_style_imports` に件数を記録します。別の URL は開きません。
4. [スタイルバリエーション](https://developer.wordpress.org/themes/global-settings-and-styles/style-variations/)の候補は `available_variations` に表示されます。`styles/` 直下、`styles/colors/`、`styles/typography/` の対応ファイルから、拡張子なしで最大 4 件を指定できます。親の `theme.json` → 子の `theme.json` → 指定順のバリエーションとしてオブジェクトを重ね、リストは後のものに置き換えます。`selected_variations` と実際の CSS を確認してください。選択はパッケージごとに固定されます。親がない単一テーマでも利用可能です。`--slug` 省略時は選択の組み合わせごとに別の識別子を付けます。
5. サイト全体のプリセット、代表書体、幅、色などの対応項目のみです。ブロック個別のバリエーション、データベース上の個人設定、任意の動的 CSS や外部リソース、親の親の継承は対象外です。親子の PHP 処理は一切実行しないため、子テーマの出力は必ず部分変換扱いです。

## theme.json の色と文字の引き継ぎ

親・子・選択済みバリエーションを合成した後に、[WordPress のプリセットクラス](https://developer.wordpress.org/reference/classes/wp_theme_json/compute_preset_classes/)に対応する静的な CSS を生成します。公開側では移行したテーマの `body` の下だけに適用し、管理画面の CSS は変更しません。投稿本文が `has-large-font-size` や `has-accent-1-color` などのクラスを保持している場合、変換時に生成した宣言を利用できます。元のテンプレートや PHP のコードを実行する必要はありません。

- 色（文字・背景・枠線）、リニア／ラジアルグラデーション、文字サイズ、フォントファミリーのプリセットをクラス化します。間隔には CSS 変数を生成します。テーマ側で `defaultPalette` / `defaultGradients` / `defaultFontSizes` が明示的に無効化されていなければ、配布版 `wp-includes/theme.json` の該当する基本値を利用し、同一スラッグはテーマ側で上書きします。
- 本文、見出し、リンク、ボタン、キャプションの一部の色・書体・サイズ・行間を対象にします。`var:preset|font-size|large` と `var(--wp--preset--font-size--large)` は、定義済みの同じ型のトークンだけを参照できます。Twenty Twenty-Five の Manrope など、明示的に参照するローカル WOFF2 は容量と出所を検査して同梱します。未使用のフォント、外部 URL、任意の CSS はこの設定から取り込みません。
- `preset_classes` に生成したクラス、`mapped_style_properties` に反映した設定へのパス、`unresolved_style_properties` に対象だが変換できなかったパス、`ignored_style_presets` に未対応・不正・上限超過のプリセット数を出します。対象は最大 112 種類、値は 320 バイトまで。すべてのテーマ設定、CSS の優先順位、可変フォントの全軸、画面サイズによる変化や元サイトの見た目の一致は保証しません。
- `cargo test --locked --test theme_presets -- --nocapture` で、同梱 5 ブロックテーマ、TS / JS 両モードの合成テーマ、上限と URL の除外を確認できます。クラス名、生成 CSS、フォント配信と実際の HTTP レスポンスを検証し、ブラウザーでの画素比較は行いません。

## テキストパターンの取り込み（任意）

```sh
wordpress-rust theme convert wp-content/themes/twentytwentyfive --dry-run --starter-patterns
wordpress-rust theme convert wp-content/themes/twentytwentyfive out/faq --starter-patterns --allow-partial
```

`--starter-patterns` は直下の `patterns/*.php` から、一般の挿入メニュー向けの見出し・段落・区切り・一部のFAQ・単独リンク・ボタンを抽出します。PHP は一切実行せず、一部の固定翻訳文字列を原文で読み取ります。グループやカラムは文書順に平坦化し、装飾・余白は引き継ぎません。これは部分変換です。挿入対象を限定したもの、非表示、動的な処理、外部リンク・未対応ブロックを含むものは登録されません。画像は既定で除外します。

- 単体テーマの場合は `--starter-patterns --starter-images` で、リンクなしの `core/image` ブロックを追加抽出できます。`get_parent_theme_file_uri( 'assets/images/…' )` または `get_template_directory_uri()` と固定ファイル名の組み合わせだけを静的に認識します。外部URL、カバー、リンク、キャプション、子テーマ合成には対応しません。トリミングや元のレイアウトは再現しません。
- 画像は `starter_images` にパスと SHA-256 を記録し、パッケージには埋め込みません。権利とファイルを確認後、インストール先で `theme images SLUG SOURCE --author ADMIN_ID --dry-run` を実行します。結果を承認して `--dry-run` を `--apply PLAN_SHA256` に置き換えると**公開**メディアが作成されます。未承認の画像を含むパターンは表示しません。[再実行・公開範囲の詳細](THEMES.md#reviewed-starter-images)。
- リンクは段落全体が単一リンクのものに限り、ボタンは元のラベルと同一サイトのパスまたはフラグメントのみを引き継ぎます。未設定のボタンやリンク先 `#` はそのまま残し、`starter_placeholders` に登録名別の件数を出します。公開前に正しい遷移先を設定してください。外部URLやリンクに文章が混ざった段落は対象外です。
- 翻訳関数の固定文字列に加え、固定文の強調タグと、単一の `%s` を別の固定文字列で補う限定形式を認識します。変数、コールバック、他の書式指定は実行も評価もしません。
- Ipsum の `text-faqs` のような、質問と1段落の回答からなるアコーディオンは、項目ごとに独立した「詳細」ブロックに変換し、初期の開閉状態を保持します。連動して1件だけ開く設定、複雑なパネル、独自トグルは変換対象外です。
- Ipsum の `cta-search`、Twenty Twenty-Five の `cta-heading-search` など、静的な検索パターンは画像の許可なしで変換できます。ラベル、入力例、送信ボタン、ランドマーク名はテキストとして保持します。送信先は表示中のサイト内に限定します。任意の検索条件、外部フォーム、子要素や未対応の属性を含むパターンは、意味を変えて公開せず除外理由を記録します。[`search` の定義](THEMES.md#local-starter-patterns)を参照。
- `starter_patterns` は元のスラッグと変換後の登録名の対応表、`excluded_starter_patterns` は除外ファイルと理由です。最大256件・合計2 MiB（1ファイル64 KiB以下）を対象に、[テーマ仕様](THEMES.md#local-starter-patterns)に収まる最大24件を登録します。指定なしなら登録しません。
- 変換後のテーマを有効化すると管理画面でコピー挿入できます。たとえば Twenty Twenty-Five の `twentytwentyfive/text-faqs` は通常 `wp-twentytwentyfive/text-faqs` になります。既存記事の参照名を自動で書き換えません。たとえば、元の `ipsum/text-faqs` を記事の編集なしで維持するには、同名の既存パッケージがないことを確認し、`theme convert wp-content/themes/ipsum --slug ipsum --starter-patterns --dry-run` を試します。`starter_patterns` の元名と変換名が一致した項目だけが、同じ指定で出力・導入して有効化したときに表示されます。コピーはテーマ変更後も残りますが、名前参照は対象テーマの有効時のみ表示されます。変換後の TS/JS の両方で確認してください。

## 2. 新規ディレクトリへ出力

レポートの差分を確認したうえで、許容できる場合だけ `--allow-partial` を付けてください。入力元の内部、既存の出力先、リンク・再解析ポイントは使えません。出力先の親ディレクトリをあらかじめ用意します。テーマ更新ごとに新しい出力先を使ってください。

```text
wordpress-rust theme convert wp-content/themes/ipsum converted-ipsum --allow-partial
wordpress-rust theme convert ./classic-theme converted-classic --slug my-classic --js --allow-partial
```

出力は編集可能な TypeScript（`--js` なら JavaScript）、インストール可能な `SLUG.wpr.json`、`conversion-report.json`、`NOTICE.txt`。テーマ名・作者・ライセンス表示と提供された権利表記を保持します。配布前にすべての画像・フォントの権利、ライセンス同梱条件、出力 CSS・JS の動作を確認してください。出力されたコードは [SDK](THEMES.md) で再ビルドできます。

## 3. 検証サイトだけで確認

`theme check` と `theme review FILE` はサイト DB の初期化前にも実行できます。後者の JSON ではテーマのテンプレート名、各スターターのマークアップ・未設定リンク件数、JS・CSS・画像などのダイジェストを確認できます。出力の `revision` を `theme install FILE --expect-revision SHA256` と `theme activate SLUG --expect-revision SHA256` の両方に指定すると、確認した正規化済みパッケージとは異なる版への切り替えを防げます。これは署名や安全性の保証ではありません。ブラウザーで実行するコードは別途確認してください。インストールと有効化は、バックアップした検証サイトに対して個別に行ってください。

```text
wordpress-rust theme check converted-ipsum/wp-ipsum.wpr.json
wordpress-rust theme install converted-ipsum/wp-ipsum.wpr.json
wordpress-rust theme activate wp-ipsum
wordpress-rust serve
```

公開ページ、記事、検索、一覧、コメント、画像、モバイル表示の差分を確認し、戻すときは `wordpress-rust theme activate paper` を実行します。変換時はパッケージの自動導入や有効化を行いません。

## 4. 本家同梱テーマでの検証

[WordPress 7.2 の配布物](https://github.com/WordPress/WordPress/tree/7.2/wp-content/themes) にある **16 テーマすべて**（ブロック 5、クラシック 11）を対象に、計 **113 ビュー**の構造を移行しました。全件 `partial: true` です。これは **Native Theme API v1 のパッケージとして読める**ことと、サンプル投稿を表示できることの確認です。元のデザイン・インタラクションと一致することの証明ではありません。

| テーマのフォルダー | 採用ビュー数 | 本文を確認したクラシック部品参照 |
| --- | ---: | ---: |
| ipsum | 6 | — |
| twentyten | 10 | 9 |
| twentyeleven | 9 | 8 |
| twentytwelve | 9 | 8 |
| twentythirteen | 9 | 7 |
| twentyfourteen | 9 | 8 |
| twentyfifteen | 6 | 5 |
| twentysixteen | 5 | 4 |
| twentyseventeen | 7 | 6 |
| twentynineteen | 6 | 5 |
| twentytwenty | 3 | 3 |
| twentytwentyone | 6 | 6 |
| twentytwentytwo | 7 | — |
| twentytwentythree | 7 | — |
| twentytwentyfour | 7 | — |
| twentytwentyfive | 7 | — |

[既定テーマ Ipsum](https://github.com/WordPress/WordPress/tree/7.2/wp-content/themes/ipsum) は index・archive・page・search・single・404 を取り込み、配色・幅とローカルの Inter フォントを確認しています。Twenty Twenty は index・singular・404 を採用します。追加サイドバー、PHP フック、独自のクエリ条件まで移植したものではありません。

```text
cargo test --locked --test theme_conversion -- --nocapture
cargo build --locked
cd themes
npm ci --ignore-scripts --no-audit --no-fund
npm run test:conversion
```

Rust のテストでは全件を一時 DB にインストール・有効化してからルーターを作り直し、ホーム、記事、固定ページ、検索、カテゴリー、投稿者、404 ページと CSS・JS の HTTP 応答を確認します。SDK の統合テスト（Node 26 で検証）では TypeScript / JavaScript の両方を出力し、32 組を再ビルドして宣言部分を照合、さらに Rust の `theme check` で再検査します。入力元の PHP や元のテーマの JS は実行しません。CSS や画像のピクセル差分は検査対象外です。

## アーカイブと検索の見出し

一覧のメインクエリ（`query.inherit: true`）の直下で、結果件数・表示範囲と、標準順序の前後リンク／ページ番号を[専用スロット](THEMES.md#listing-totals-and-page-links)へ変換します。Twenty Twenty-Two と Twenty Twenty-Three のページャー構成の差も保持します。カスタムラベル、独自の並び、バインド、入れ子クエリの再現は対象外です。別サイトのクエリ設定、件数、権限を取り込むのではなく、リクエスト先の公開一覧を使います。

単独の `core/query-title` は `archive` / `search` の区別、見出し階層、接頭辞・検索語の表示設定を[公開リクエスト専用のスロット](THEMES.md#archive-and-search-headings)に変換します。対象画面でのみ一覧の標準見出しを差し替えます。`core/term-description` はタームの説明をプレーンテキストとして表示します。日付様式、フィルター、スタイル、見出し以外の検索語の非表示は対象外。すでにインストール済みの変換テーマは自動更新しません。

## テンプレート階層

新規に変換したテーマは [WordPress 方式のテンプレート選択](THEMES.md#template-hierarchy)を使います。フロントページと投稿一覧（home）を区別し、category・tag・taxonomy・author・date の専用アーカイブと singular を変換します。サイトごとの編集は同じ種類のテーマファイルより優先します。URL ごとに別の PHP ファイルを読み込む機能ではありません。

本家の [テンプレートの優先順位](../wp-includes/template-loader.php) に合わせ、ブロックテーマの `templates/privacy-policy.html` とクラシックテーマの `privacy-policy.php` は `privacyPolicy` というビューに変換します。パスワード保護のない固定ページを設定で指定した場合に使用します。ページのスラッグだけでは適用されません。PHP は実行せず、通常の構造変換と同じ制約があります。

404 は、通常の本文の代わりに変換中に特定できた検索欄 1 件または大見出し 1 件の位置を基準にレイアウトの構造を残します。表示文言とホームへのリンクは Rust 側で言語に合わせて生成し、検索欄があれば同サイト内の検索を使います。元の説明文や PHP によるウィジェットなどは引き継ぎません。構造を特定できない場合は除外理由をレポートし、通常の 404 フォールバックを使います。Twenty Twenty-Two の旧形式パターンは、限定した静的な文言だけを読み取り、翻訳関数を実行しません。

## 個別テンプレートの変換

- `custom_templates` は投稿・固定ページで選択できる ID と変換元の対応、`excluded_custom_templates` は未対応の登録と理由です。通常のビュー件数とは別集計です。変換・有効化後は投稿／固定ページ編集画面の **Template** 欄で選べます。元テーマの PHP は実行しません。
- ブロックテーマの [`theme.json → customTemplates`](https://developer.wordpress.org/themes/global-settings-and-styles/custom-templates/) は `name`、`title`、`postTypes`（未指定は固定ページ）を読み取ります。子テーマ側に登録一覧があればその一覧を使い、なければ親テーマから継承します。表示用 HTML は子テーマ優先です。通常は `post-content` を主領域にします。下記の生成型レイアウトを除き、別種の主領域は推測で置き換えず除外します。`post-title` がない場合は見出しを視覚的に隠し、読み上げ用には残します。
- クラシックテーマでは [Template Name と Template Post Type](https://developer.wordpress.org/themes/template-files-section/page-template-files/) を静的に読み取ります。対象は直下と 1 階層下の登録ファイルです。ヘッダー検査は各先頭 8 KiB・80 行以内、合計読取上限 4 MiB。各方式とも最大 32 件です。元の `.php` 名は [`_wp_page_template`](https://developer.wordpress.org/reference/functions/get_page_template_slug/) と照合する文字列であり、PHP の実行やファイルの読み込み指定には使いません。
- 公式 16 テーマの個別テンプレート登録 24 件をすべて変換し、投稿種別との組み合わせ 28 通りで保存・公開表示を確認しました。これらの登録を選択できるという意味で、見た目やフックを含むテーマ全体の完全互換ではありません。
- うち 3 件は本文の代わりに [生成型のレイアウト](THEMES.md#post-and-page-template-choices) を表示します。選択しても保存済み本文は削除しません。Twenty Fourteen の投稿者一覧は、公開中のパスワードなしの投稿を持つ投稿権限ありのアカウントを最大 100 件表示します。アバターは外部取得せず、PHP フィルターも実行しません。
- Twenty Twenty-Three の `blog-alternative` は公開中のパスワードなしの最新投稿 3 件の日付・タイトルとリンクを使います。元の条件と構造が一致する 1〜20 件の単純な独立クエリのみが対象です。任意のフィルター、別の並び順や複合ループはこの形式には変換しません。`404` は固定ページに選択できるデザインです。実在する固定ページは HTTP 200、見つからない URL は従来どおり 404 を返します。
- `cargo test --locked --test custom_templates -- --nocapture` で専用の確認を行えます。新規テーマの [TypeScript / JavaScript 定義例](THEMES.md#post-and-page-template-choices) も参照してください。

## 対応範囲と制約

- ブロックテーマ: `templates/index.html`、ローカルのパターン参照、構造ブロック、記事・一覧・ナビゲーション、限定的な `theme.json` の配色・幅・タイポグラフィをマッピング。複雑なクエリ内のレイアウトは Rust 側の表現に置換します。
- [テンプレート部品](https://developer.wordpress.org/themes/templates/template-parts/): `parts/header.html` と `parts/footer.html` の構造・静的テキスト・対応するブロックを [v1 パッケージ](THEMES.md#shared-parts) の共通部品にします。サイトエディターで上書き・リセットできます。別名の部品は対応可能な場合だけ画面に直接展開します。再帰・空の結果・メイン本文を含む共通部品では標準部品に戻し、手動確認対象として記録します。
- [旧フォルダーの選択](https://developer.wordpress.org/reference/functions/get_block_theme_folders/): 親・子で個別に、`block-templates` か `block-template-parts` のどちらかがあれば両方とも旧名を採用。子側の同じスラッグを優先します。旧 `inc/patterns` は静的な文字列を持つ一部の配列形式のみ対象です。認識できた WordPress クレジットはリンクを付けず文言として残すため、ライセンスや表現を確認してください。
- `core/loginout` は現在のサイトのログイン画面／ログアウト確認画面へのリンクになります。記事へのパスワード欄の埋め込みや、変換した共通部品での戻り先指定は行いません。
- `core/search`（独自クエリなし）と引数なしの `get_search_form()` は現在のサイト内を検索する `{{searchForm}}` に変換します。任意の送信先やスクリプト、検索フォームの独自書式、固定表示は移行しません。
- `core/site-logo` と引数なしの `the_custom_logo()` は、変換したレイアウトで [サイトロゴ](OPERATIONS.md#site-logo-and-icon) のスロットになります。画像自体はメディアに登録し、一般設定で選択してください。テーマのサイズ指定や別タブ表示は完全には引き継ぎません。
- クラシックテーマ: `index.php` と補助ビューを読み、`get_header` / `get_footer` を Rust 標準部品に、`the_content` / `the_excerpt` をネイティブ本文に変換します。コメントや文字列を呼び出しと混同しないように切り分けた後、[get_template_part](https://developer.wordpress.org/reference/functions/get_template_part/) の静的な部品参照を解決します。固定の名前なら `slug-name.php` を先に、次に `slug.php` を検索します。一部の動的バリエーション名では、汎用部品だけを確認し、近似である旨を記録します。変換可能な本文がない場合は `--allow-partial` でも作成できません。
- 分割テンプレートや条件分岐のある画面では、本文の構造クラスを残し、空状態の代替表示や別ループは統合または省略します。PHP 処理系ではないため、関数呼び出し・分岐の実際の結果は保証しません。参照の循環や深すぎる入れ子、動的なファイル名、複雑なリテラルは手動確認が必要です。
- CSS をそのまま保持できない場合は、色・書体・文字サイズなどを限定的に抽出し、変換レイアウト内のセレクターに限定して再生成します。上記 11 件のクラシックテーマ中 9 件でこの代替処理により規則を復元しました。省略したメディアクエリ、外部参照・動的 CSS などは必要に応じて書き直してください。
- 参照可能なファイルは入力ディレクトリの通常ファイルのみ。UTF-8、4,096 項目、12 階層、テキスト 512 KiB/ファイル、画像・フォント 480 KiB/個・合計 560 KiB まで。対応は PNG/JPEG/WebP/WOFF2。元テーマの PHP・JS・ビルドスクリプトを評価したり、外部 URL の資材を取得したりしません。
- シンボリックリンク、再解析ポイント、多段継承、複雑なパターン再帰は対象外。変換中に入力や出力先を他の処理で差し替えないでください。変換はサンドボックスや第三者製テーマの安全性監査ではありません。信頼できるローカル資材を対象にしてください。
