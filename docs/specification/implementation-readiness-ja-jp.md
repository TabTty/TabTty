# 仕様一覧とビルド

[English](implementation-readiness.md) · [用語集](../../GLOSSARY.md) · [設計判断](../README.md) · [実装と検証の状況](implementation-status-ja-jp.md)

## アプリの構成

Windows 11 x64 向けの WPF アプリを自己完結型 ZIP で配布する。端末タブごとに保存した接続プロファイルを使用する。SSH、Telnet、シリアルのセッションは Rust ライブラリで処理し、暗号処理は OpenSSL が担当する。[ADR 0001](../adr/0001-own-ssh-client-with-openssl.md) と [ADR 0007](../adr/0007-complete-terminal-processing-in-rust.md) に依存範囲を定める。

単独実行のマクロファイル、共有定数、プロファイルごとの接続後マクロについては、[言語リファレンス](../drafts/macro-language-ja-jp.md)、[実行仕様](../drafts/macro-specification.md)、[セッションとの連携](../drafts/future-macro-design.md)を参照。

## 仕様

| 領域 | 仕様書 |
| --- | --- |
| プロファイル、保存・復旧、起動、ウィンドウ | [プロファイル、設定、パス、ウィンドウの所有権](persistence-and-windows-ja-jp.md) · [接続プロファイルの登録と信頼](profile-trust-ja-jp.md) · [設定のメンテナンスと ZIP バックアップ](settings-maintenance-ja-jp.md) · [ファイル操作モジュールの設計](file-operations-ja-jp.md) |
| タブの終了、分割と同報入力 | [タブとウィンドウの閉鎖設計](tab-and-window-closure-ja-jp.md) · [同時送信と分割ビュー](broadcast-and-split-views-ja-jp.md) · [同時送信操作モジュールの設計](broadcast-input-operations-ja-jp.md) |
| セッション順序、端末、文字コード | [セッション、入力、記録の契約](session-and-recording-ja-jp.md) · [Rust 端末コア](native-terminal-core-ja-jp.md) · [端末操作とエンコーディング](terminal-and-encodings-ja-jp.md) |
| Text の変換と Terminal の書き出し | [Text受信ログの形式](text-log-format-ja-jp.md) · [Terminal 表示結果ログ](terminal-log-format-ja-jp.md) |
| 接続プロトコル、SFTP と資格情報 | [トランスポートと認証の契約](transports-and-authentication-ja-jp.md) · [SFTP ファイル転送の契約](file-transfer-ja-jp.md) · [認証情報 vault バージョン 1 の契約](vault-format-ja-jp.md) |
| AI のアクセスと観測 | [AI コラボレーションの端末とアプリケーションの契約](ai-collaboration-ja-jp.md) · [AI コラボレーションのトランスポートとローカル連携先の結び付け](ai-collaboration-transport-ja-jp.md) · [保持履歴の観測モジュール設計](ai-history-observation-ja-jp.md) · [AI コラボレーションの検証計画](ai-collaboration-validation-ja-jp.md) |
| 通知、リソースとテスト方針 | [ユーザー通知ポリシー](notification-policy-ja-jp.md) · [リソースの計上、受け入れ、配布条件](resources-and-validation-ja-jp.md) · [TabTty の TDD の境界](tdd-seams-ja-jp.md) |

## Windows でのビルド

PowerShell 7.4 以降、WPF を含む .NET 10 SDK、デスクトップ CRT のヘッダーとライブラリを含む Visual Studio x64 C++ ツール、Windows SDK、Windows 用 Perl、Rust の MSVC ツールチェーンを用意する。MSBuild から `pwsh.exe` を実行できるように `PATH` を設定する。クリーンな作業ツリーのルートから、各手順の成功を確認して次に進む。

```powershell
./eng/Prepare-Native.ps1
pwsh.exe -NoProfile -ExecutionPolicy Bypass -File ./eng/Build-TerminalCore.ps1 -Configuration Release
if ($LASTEXITCODE) { throw 'Rust bundle verification failed' }
dotnet build TabTty.slnx -c Release
if ($LASTEXITCODE) { throw 'Release build failed' }
```

Windows ZIP は `./eng/Publish.ps1`、VSIX は `./eng/Publish-MacroExtension.ps1` で生成する。どちらも既定の出力先は `artifacts/` で、Rust のビルド記録を埋め込み・外部の両方で照合する。[拡張機能のビルド](macro-editor.md#building-the-extension)を参照。

短時間の確認は[セッション検証](rust-session-validation.md)と[デスクトップの確認項目](desktop-acceptance-inventory-ja-jp.md)を参照する。配布物の作成、Node を使用する対向環境、ハッシュ検証、負荷試験のコマンドは[測定の再現手順](wpf-rendering-validation.md#reproduction)にある。各 30 分の正式な負荷試験はレビュー担当者が実施する。実際の配布物ごとに[リリース条件](resources-and-validation-ja-jp.md)を確認する。
