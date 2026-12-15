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
- `resolved_template_parts` / `unresolved_template_parts`: 参照元 → 本文を確認した PHP 部品と、採用できなかった部品・理由
- `recovered_style_rules`: 元 CSS を直接使用できない場合に抽出した、色・書体などの静的セレクター数。ゼロの場合は元 CSS や生成したテーマトークンの扱いも確認してください。
- `converted_assets`: バンドルした画像・フォントの元ファイルと生成後の名前
- `limitations` / `fatal`: 近似・省略箇所、および変換を完了できない理由

## 2. 新規ディレクトリへ出力

レポートの差分を確認したうえで、許容できる場合だけ `--allow-partial` を付けてください。入力元の内部、既存の出力先、リンク・再解析ポイントは使えません。出力先の親ディレクトリをあらかじめ用意します。テーマ更新ごとに新しい出力先を使ってください。

```text
wordpress-rust theme convert wp-content/themes/ipsum converted-ipsum --allow-partial
wordpress-rust theme convert ./classic-theme converted-classic --slug my-classic --js --allow-partial
```

出力は編集可能な TypeScript（`--js` なら JavaScript）、インストール可能な `SLUG.wpr.json`、`conversion-report.json`、`NOTICE.txt`。テーマ名・作者・ライセンス表示と提供された権利表記を保持します。配布前にすべての画像・フォントの権利、ライセンス同梱条件、出力 CSS・JS の動作を確認してください。出力されたコードは [SDK](THEMES.md) で再ビルドできます。

## 3. 検証サイトだけで確認

`theme check` はサイト DB の初期化前にも実行できます。インストールと有効化は、バックアップした検証サイトに対して個別に行ってください。

```text
wordpress-rust theme check converted-ipsum/wp-ipsum.wpr.json
wordpress-rust theme install converted-ipsum/wp-ipsum.wpr.json
wordpress-rust theme activate wp-ipsum
wordpress-rust serve
```

公開ページ、記事、検索、一覧、コメント、画像、モバイル表示の差分を確認し、戻すときは `wordpress-rust theme activate paper` を実行します。変換時はパッケージの自動導入や有効化を行いません。

## 4. 本家同梱テーマでの検証

[WordPress 7.2 の配布物](https://github.com/WordPress/WordPress/tree/7.2/wp-content/themes) にある **16 テーマすべて**（ブロック 5、クラシック 11）を対象に、計 **81 ビュー**の構造を移行しました。全件 `partial: true` です。これは **Native Theme API v1 のパッケージとして読める**ことと、サンプル投稿を表示できることの確認です。元のデザイン・インタラクションと一致することの証明ではありません。

| テーマのフォルダー | 採用ビュー数 | 本文を確認したクラシック部品参照 |
| --- | ---: | ---: |
| ipsum | 5 | — |
| twentyten | 6 | 6 |
| twentyeleven | 5 | 5 |
| twentytwelve | 5 | 5 |
| twentythirteen | 5 | 4 |
| twentyfourteen | 5 | 5 |
| twentyfifteen | 5 | 5 |
| twentysixteen | 4 | 4 |
| twentyseventeen | 6 | 6 |
| twentynineteen | 5 | 5 |
| twentytwenty | 1 | 2 |
| twentytwentyone | 5 | 6 |
| twentytwentytwo | 6 | — |
| twentytwentythree | 6 | — |
| twentytwentyfour | 6 | — |
| twentytwentyfive | 6 | — |

[既定テーマ Ipsum](https://github.com/WordPress/WordPress/tree/7.2/wp-content/themes/ipsum) は index・archive・page・search・single を取り込み、配色・幅とローカルの Inter フォントを確認しています。Twenty Twenty は index のみを採用し、別の画面はネイティブのフォールバックで動作させています。追加サイドバー、PHP フック、独自のクエリ条件まで移植したものではありません。

```text
cargo test --locked --test theme_conversion -- --nocapture
cargo build --locked
cd themes
npm ci --ignore-scripts --no-audit --no-fund
npm run test:conversion
```

Rust のテストでは全件を一時 DB にインストール・有効化してからルーターを作り直し、ホーム、記事、固定ページ、検索、カテゴリーページと CSS・JS の HTTP 応答を確認します。SDK の統合テスト（Node 26 で検証）では TypeScript / JavaScript の両方を出力し、32 組を再ビルドして宣言部分を照合、さらに Rust の `theme check` で再検査します。入力元の PHP や元のテーマの JS は実行しません。CSS や画像のピクセル差分は検査対象外です。

## 対応範囲と制約

- ブロックテーマ: `templates/index.html`、ローカルのパターン参照、構造ブロック、記事・一覧・ナビゲーション、限定的な `theme.json` の配色・幅・タイポグラフィをマッピング。ヘッダー、フッター、複雑なクエリ内のレイアウトは Rust 側の表現に置換します。
- クラシックテーマ: `index.php` と補助ビューを読み、`get_header` / `get_footer` を Rust 標準部品に、`the_content` / `the_excerpt` をネイティブ本文に変換します。コメントや文字列を呼び出しと混同しないように切り分けた後、[get_template_part](https://developer.wordpress.org/reference/functions/get_template_part/) の静的な部品参照を解決します。固定の名前なら `slug-name.php` を先に、次に `slug.php` を検索します。一部の動的バリエーション名では、汎用部品だけを確認し、近似である旨を記録します。変換可能な本文がない場合は `--allow-partial` でも作成できません。
- 分割テンプレートや条件分岐のある画面では、本文の構造クラスを残し、空状態の代替表示や別ループは統合または省略します。PHP 処理系ではないため、関数呼び出し・分岐の実際の結果は保証しません。参照の循環や深すぎる入れ子、動的なファイル名、複雑なリテラルは手動確認が必要です。
- CSS をそのまま保持できない場合は、色・書体・文字サイズなどを限定的に抽出し、変換レイアウト内のセレクターに限定して再生成します。上記 11 件のクラシックテーマ中 9 件でこの代替処理により規則を復元しました。省略したメディアクエリ、外部参照・動的 CSS などは必要に応じて書き直してください。
- 参照可能なファイルは入力ディレクトリの通常ファイルのみ。UTF-8、4,096 項目、12 階層、テキスト 512 KiB/ファイル、画像・フォント 480 KiB/個・合計 560 KiB まで。対応は PNG/JPEG/WebP/WOFF2。元テーマの PHP・JS・ビルドスクリプトを評価したり、外部 URL の資材を取得したりしません。
- シンボリックリンク、再解析ポイント、子テーマの継承、複雑なパターン再帰は対象外。変換中に入力や出力先を他の処理で差し替えないでください。変換はサンドボックスや第三者製テーマの安全性監査ではありません。信頼できるローカル資材を対象にしてください。
