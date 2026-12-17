# 実装と検証の状況

[English](implementation-status.md) · [仕様一覧とビルド](implementation-readiness-ja-jp.md) · [デスクトップの確認項目](desktop-acceptance-inventory-ja-jp.md)

TabTty は未リリース。次の表はリポジトリの実装範囲を示す。テストの存在と実行結果を区別し、合格した範囲は対象ビルド、負荷、実行環境ごとに判断する。

## 実装の所在

| 領域 | 実装 | 検証 |
| --- | --- | --- |
| 接続と入出力 | [Rust](../../src/TabTty.Terminal/src) が SSH、SFTP、Telnet、シリアルのプロトコルとセッションの処理順を管理する。[C# アダプター](../../src/TabTty.Core)がアプリとの橋渡し、ホスト側の入出力、承認を担当する。 | [セッションの検証](rust-session-validation.md) |
| 端末 | Rust が画面、履歴、47 種類の文字コード、VT 操作、入力モード、履歴参照、リフローを管理する。[.NET アダプター](../../src/TabTty.Core/NativeTerminalCore.cs)には対応するネイティブ DLL が必須。WPF は行を再利用し、条件を満たす ASCII 文字列をまとめて描画する。 | [端末仕様](native-terminal-core-ja-jp.md)と[描画の測定結果](wpf-rendering-validation.md) |
| 記録 | Rust が Raw の受信バイト列、Text の受信列と制御表記、Terminal の表示結果を生成する。C# が記録パートを準備し、形式ごとのファイルに書き込む。 | [処理の流れ](../drafts/recording-implementation-handoff-ja-jp.md)と[出力・ファイル・期限の検証](../drafts/recording-implementation-verification.md) |
| Windows アプリ | [TabTty.App](../../src/TabTty.App) がプロファイル、設定、保管庫の編集、タブグループ、分割、同報入力、SSH ファイル転送、クリップボード、言語とテーマの選択を提供する。 | [プロファイルの信頼](profile-trust-validation.md)、[保存処理](file-operations-ja-jp.md)、[デスクトップ検証](desktop-acceptance-inventory-ja-jp.md) |
| AI 連携 | [MCP ブリッジ](../../src/TabTty.McpBridge)は明示的に共有したセッションにローカルで接続する。同意と操作権はアプリが管理する。 | [AI 連携の検証](ai-collaboration-validation-ja-jp.md) |
| マクロ | 単独実行、接続後の実行、定数、信頼確認、[VS Code 支援](../../vscode/tabtty-macro)を含む。 | [マクロの検証](../drafts/macro-validation.md)と[補完の応答時間](../drafts/macro-completion-latency.md) |

## 検証記録

[パッケージ検証](wpf-rendering-validation.md#package-verification)に、対象ソース、ハッシュ、環境、コマンドがある。短時間の検証には描画、記録、セッションの順序、再接続、SFTP、シリアルの模擬入出力が含まれる。別の 4 構成の描画比較では **21/24 件** と **24/24 件** が合格した。混合入力で観測できなかった 3 件の原因は未特定。配布構成は両方の試行で全件合格した。

[正式なパッケージ測定](wpf-rendering-validation.md#formal-acceptance)の対象はバックグラウンド受信 1〜6 セッションと、SSH 20 セッションで各 1,800 秒の 2 負荷。ローカル応答の p95 は均等負荷で 68.69 ms、1 セッション集中で 18.34 ms。どちらも Raw 全 20 ファイルが一致した。短時間の確認や他のリリース条件とは別に扱う。

## リリース条件

展開したアプリで手動接続とマクロの単独実行、定数、承認、接続後の起動、停止を確認する。

パッケージの検証記録で未完了なのはクリーンな Windows での起動（[#39](https://github.com/TabTty/TabTty/issues/39)）、実機のシリアル通信、SSH・Telnet・COM の同時動作（[#45](https://github.com/TabTty/TabTty/issues/45)）。対話操作、アクセシビリティ、保存先障害、SSH・保管庫・ネイティブの秘密情報処理の独立レビューも配布候補ごとに確認する。[リリース条件](resources-and-validation-ja-jp.md)を参照。
