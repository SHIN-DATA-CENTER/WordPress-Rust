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

```text
wordpress-rust theme check converted-ipsum/wp-ipsum.wpr.json
wordpress-rust theme install converted-ipsum/wp-ipsum.wpr.json
wordpress-rust theme activate wp-ipsum
wordpress-rust serve
```

公開ページ、記事、検索、一覧、コメント、画像、モバイル表示の差分を確認し、戻すときは `wordpress-rust theme activate paper` を実行します。変換時はパッケージの自動導入や有効化を行いません。

## 対応範囲と制約

[WordPress 7.2](https://github.com/WordPress/WordPress/blob/7.2/wp-includes/default-constants.php) の既定ブロックテーマ [Ipsum](https://github.com/WordPress/WordPress/tree/7.2/wp-content/themes/ipsum) と、テスト用に作ったクラシックテーマを使用しています。Ipsum では index・archive・page・search・single の 5 ビューを変換し、テーマの色・幅指定・ローカルの Inter 標準フォントを反映します。追加のサイドバー、PHP フック、すべてのフォントや独自クエリまでは再現しません。変換結果は近似版です。

- ブロックテーマ: `templates/index.html`、ローカルのパターン参照、構造ブロック、記事・一覧・ナビゲーション、限定的な `theme.json` の配色・幅・タイポグラフィをマッピング。ヘッダー、フッター、複雑なクエリ内のレイアウトは Rust 側の表現に置換します。
- クラシックテーマ: `index.php` 内の限定されたテンプレートタグと静的 HTML・CSS を解析します。`get_header` / `get_footer` は Rust 標準部品に、`the_content` / `the_excerpt` はネイティブ本文に変換します。条件分岐や関数の実行結果は推測しません。変換できる本文を認識できない場合は `--allow-partial` でもパッケージを作成しません。
- 参照可能なファイルは入力ディレクトリの通常ファイルのみ。UTF-8、4,096 項目、12 階層、テキスト 512 KiB/ファイル、画像・フォント 480 KiB/個・合計 560 KiB まで。対応は PNG/JPEG/WebP/WOFF2。元テーマの PHP・JS・ビルドスクリプトを評価したり、外部 URL の資材を取得したりしません。
- シンボリックリンク、再解析ポイント、子テーマの継承、複雑なパターン再帰は対象外。変換中に入力や出力先を他の処理で差し替えないでください。変換はサンドボックスや第三者製テーマの安全性監査ではありません。信頼できるローカル資材を対象にしてください。
