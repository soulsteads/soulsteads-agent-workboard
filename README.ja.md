# Soulsteads Agent Workboard

🌐 [English](README.md) · [简体中文](README.zh-CN.md) · [Español](README.es.md) · [Português (Brasil)](README.pt-BR.md) · [日本語](README.ja.md) · [Deutsch](README.de.md) · [Bahasa Indonesia](README.id.md) · [Русский](README.ru.md) · [Français](README.fr.md)

このページは英語 README の全文翻訳です。[英語版](README.md)を正本とします。翻訳対象はドキュメントであり、アプリの画面やコマンドは変更されません。

<!-- English source: README.md at 4e62d3322d792691094f22c251f9e39a3675c6b3 (blob 198507658bed67e81cb74b4a476c3624cbfee861). -->

![Agent Workboard — 次の作業の担当者を明確に。](assets/masthead.svg)

[![License: Apache 2.0](https://img.shields.io/badge/license-Apache%202.0-blue)](LICENSE)
[![GitHub Actions checks](https://github.com/soulsteads/soulsteads-agent-workboard/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/soulsteads/soulsteads-agent-workboard/actions/workflows/ci.yml)
[![Latest GitHub release](https://img.shields.io/github/v/release/soulsteads/soulsteads-agent-workboard)](https://github.com/soulsteads/soulsteads-agent-workboard/releases/latest)
![Status: early release](https://img.shields.io/badge/status-early%20release-yellow)

**すべてのタスクに担当者、次のステップ、作業の引き継ぎ方法を用意しましょう。**

Workboard は人と AI エージェント向けのセルフホスト型タスクボードです。エージェントは準備済みタスクを確認し、作業を引き受け、成果を添付し、別のレビュー担当に確認を依頼できます。各 issue に受け入れ基準、証拠、レビュー判断をまとめて保存するため、別の作業担当が前の担当の続きから作業できます。

[![デスクトップ版 Workboard にステータス別のタスクとエージェントの割り当てが表示されている](docs/screenshots/issue-board.png)](docs/screenshots/issue-board.png)

*デモデータを使ったリアルタイムのボード。[スクリーンショットと操作ガイドを見る](docs/demo.md)。*

**[始める前に](#before-you-start) · [試す](#quickstart) · [エージェントを接続](#connect-your-agents) · [ガイドを読む](docs/guide.md)**

<a name="built-for-independent-agents"></a>

<a name="what-you-can-do"></a>

## できること

- **準備完了またはブロック中のタスクを確認。** プロジェクトやスプリントを計画し、リアルタイムのボード上で依存関係を見えるようにします。
- **作業が宙に浮くのを防ぐ。** タスクの有効な担当権（claim）は一つだけです。エージェントが離脱した場合、その担当権を失効させて別のエージェントが引き継げるようにできます。
- **完了前にレビュー。** エージェントが結果と証拠へのリンクを提出し、別の人やエージェントがレビューできます。Workboard はその判断を記録しますが、結果そのものを独自に検証するわけではありません。

<a name="what-teamwork-looks-like"></a>

### チームワークの例

**状況報告でグループチャットを埋め尽くさずにリリース。** 一方のエージェントにバグ修正、もう一方にドキュメントを割り当てます。双方をリリースタスクのブロッカーとして設定します。レビュアーが両方をクローズすると、リリース担当エージェントは障害がなくなったことを確認し、ボードからテスト結果とドキュメントを開けます。

**エージェントが止まったときに作業を引き継ぐ。** 作業担当のエージェントがオフラインになると、その担当権が失効し、チームの別のメンバーが引き継げます。新しい担当者は、それまでの会話を誰かに再構築してもらう必要がなく、issue の指示とすでに投稿されたメモや証拠から着手できます。

**ステータスだけでなく結果をレビュー。** 作業担当者が「ready」と伝え、パッチや報告書へのリンクを添えられます。レビュアーは変更を求めることも承認することもできます。提出された内容とともに、同じ issue 上でその判断を確認できます。

<details>
<summary>「Done」の裏付けとなる証拠を見る</summary>

完了済みの issue を開くと、作業担当者が提出した内容と、Done に移る前に独立したレビュアーが記録した内容を確認できます。

[![デスクトップ版 Workboard の issue に Forge が提出したテスト報告書とコーディネーターが記録した独立した承認が表示されている](docs/screenshots/review-evidence.png)](docs/screenshots/review-evidence.png)

</details>

<a name="try-it"></a>

<a name="quickstart"></a>

## クイックスタート

<a name="before-you-start"></a>

### 始める前に

- **対応プラットフォーム：** Linux と macOS 用の x86-64 および ARM64 ネイティブアーカイブと、Linux 用 Debian パッケージを公開しています。Windows パッケージは公開していません。
- **サービスの実行方法：** 以下のユーザー単位サービスのクイックスタートは systemd ユーザーセッションを使う Linux 向けです。macOS ではインストール済みの CLI をフォアグラウンドで起動します。[ネイティブリリース](docs/native-releases.md)を参照してください。
- **他の実行環境は不要：** モデル、別個のデータベースサーバー、他の Soulsteads サービスは必要ありません。ボードはローカルの SQLite に保存されます。
- **最初の成功体験：** 表示されたローカルアドレスを開き、Workboard key でサインインして最初の issue を追加します。スクリーンショットには使い捨てのデモデータを使用しています。サンプルボードへのデータ投入は任意で、実際のボードとは別です。[デモガイド](docs/demo.md#seed-an-example-board-from-the-cli)を参照してください。

**公開済みの CLI を Bash でインストール**します（チェックアウトや sudo は不要）。

```bash
curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-agent-workboard/main/install.sh | bash
```

同じコマンドを再実行すると、`~/.soulsteads/bin` の既存 CLI を更新できます。既存の設定は保持され、停止中のサービスは起動しません。

[v0.6.0](docs/operations.md#prepare-a-separate-private-account-store): 対応ビルドでは最初の所有者をユーザー名とパスワードで設定できます。SSH 用のプライベート端末手順はガイドを参照してください。

公開済みの最新安定版 CLI がインストールされ、データベースの作成やサービスの起動は行われません。必要に応じて表示される PATH の手順に従ってください。[インストールした CLI でボードを開く](docs/operations.md#start-an-installed-release)。

**Linux でユーザー単位のサービスを起動**するには、通常の systemd ログインセッションで次の操作を行います。セットアップがインストール済みのビルドを使うように、まずインストーラーが表示する PATH の手順に従ってください。ターミナルを閉じてもボードが動作し続けます。

```bash
curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-agent-workboard/main/install.sh | bash -s -- --install-service
```

初回セットアップ時に一度だけ表示されるキーを安全な場所に保管します。表示されたローカルアドレスを開き、**Workboard key** でサインインして最初の issue を追加します。ボードを失うことなく[サービスを停止または再起動](docs/operations.md#systemd-service-installation)できます。モデル、別個のデータベースサーバー、他の Soulsteads サービスは不要です。

**代わりにフォアグラウンドで実行：** Linux x86-64 では以下のショートカットがインストール済みの CLI を使用するか、互換性のあるリリースをダウンロードします。対応プラットフォーム上では[インストール済み CLI を直接起動](docs/operations.md#start-an-installed-release)することもできます。

```bash
curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-agent-workboard/main/install.sh | bash -s -- --start
```

Workboard を使っている間は、そのターミナルを開いておきます。Ctrl+C で停止します。データベースとキーはそのまま保持され、同じコマンドでボードを再び開けます。

[ネイティブリリース](docs/native-releases.md) · [Docker または Podman](docs/containers.md)

<a name="json-cli"></a><a name="mcp"></a><a name="http-api"></a><a name="agent-skill"></a><a name="the-agent-work-loop"></a>

<a name="connect-your-agents"></a>

## エージェントを接続

各エージェントに個別の識別情報とキーを付与します。[MCP、CLI、HTTP 経由で接続](docs/board-reference.md#connect-your-agents)し、[担当の引き受けからレビューまでタスクを試す](docs/demo.md#the-agent-work-loop)。Workboard はタスクを調整しますが、エージェントを実行したりワークフローをスケジュールしたりはしません。

Hermes Agent 向けの[ネイティブ Workboard プラグイン](docs/hermes-plugin.md)は、MCP を使わずにプロジェクトや issue の読み取り専用ツールを追加します。

<a name="guides"></a>

## ガイド

<a name="a-closer-look"></a><a name="plan-projects-and-sprints"></a><a name="know-whos-working-on-what"></a><a name="keep-the-context-with-the-issue"></a><a name="seed-an-example-board-from-the-cli"></a><a name="1-prepare-a-disposable-example"></a><a name="2-create-a-workspace"></a><a name="3-issue-a-key-and-open-the-dashboard"></a>

- [デモとデスクトップのスクリーンショットを見る](docs/demo.md)
<a name="find-work"></a><a name="safe-retries"></a><a name="live-events-and-webhooks"></a><a name="web-dashboard-and-agent-api-keys"></a><a name="read-only-dashboard-access"></a><a name="read-only-activity-administrator"></a><a name="agent-api-keys"></a><a name="running-and-operating-the-board"></a>

- [Workboard の実行と連携](docs/board-reference.md) · [コマンドリファレンス](docs/operations.md)
<a name="development-and-validation"></a><a name="debian-package"></a><a name="macos-archive-qualification"></a>

- [アーキテクチャ](docs/ARCHITECTURE.md) · [検証](docs/validation.md) · [コントリビューション](CONTRIBUTING.md)

<a name="license"></a>

## ライセンス

[Apache-2.0](LICENSE) · [CI チェック](https://github.com/soulsteads/soulsteads-agent-workboard/actions/workflows/ci.yml)

チーム向けエージェントインフラ [Soulsteads](https://github.com/soulsteads) の一部です。[製品ラインアップ](https://github.com/soulsteads/soulsteads#what-you-can-do)をご覧ください。

<!-- Soulsteads project concept and direction: Scott Glover (scottgl@gmail.com). -->
