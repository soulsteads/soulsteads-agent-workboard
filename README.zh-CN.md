# Soulsteads Agent Workboard

🌐 [English](README.md) · [简体中文](README.zh-CN.md) · [Español](README.es.md) · [Português (Brasil)](README.pt-BR.md) · [日本語](README.ja.md) · [Deutsch](README.de.md) · [Bahasa Indonesia](README.id.md) · [Русский](README.ru.md) · [Français](README.fr.md)

本页是英文 README 的完整译文；[英文版](README.md)为准。文档已翻译，应用界面和命令不变。

<!-- English source: README.md at 4e62d3322d792691094f22c251f9e39a3675c6b3 (blob 198507658bed67e81cb74b4a476c3624cbfee861). -->

![Agent Workboard — 清楚知道谁负责下一步。](assets/masthead.svg)

[![License: Apache 2.0](https://img.shields.io/badge/license-Apache%202.0-blue)](LICENSE)
[![GitHub Actions checks](https://github.com/soulsteads/soulsteads-agent-workboard/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/soulsteads/soulsteads-agent-workboard/actions/workflows/ci.yml)
[![Latest GitHub release](https://img.shields.io/github/v/release/soulsteads/soulsteads-agent-workboard)](https://github.com/soulsteads/soulsteads-agent-workboard/releases/latest)
![Status: early release](https://img.shields.io/badge/status-early%20release-yellow)

**为每项任务明确负责人、下一步以及交接方式。**

Workboard 是面向人员和 AI 智能体的自托管任务看板。智能体可以查看就绪任务、认领工作、附上成果，并请独立审查者检查。每个议题将验收标准、证据和审查决定保存在一起，使另一位执行者能从前一位停下的地方接续工作。

[![桌面 Workboard 展示按状态分组的任务和智能体的分配情况](docs/screenshots/issue-board.png)](docs/screenshots/issue-board.png)

*使用演示数据的实时看板。[查看截图和操作演示](docs/demo.md)。*

**[开始前](#before-you-start) · [试用](#quickstart) · [连接智能体](#connect-your-agents) · [阅读指南](docs/guide.md)**

<a name="built-for-independent-agents"></a>

<a name="what-you-can-do"></a>

## 可以做什么

- **查看哪些任务已就绪或被阻塞。** 规划项目和迭代，并在实时看板上显示依赖关系。
- **避免工作停滞无人接手。** 一个任务只有一个有效的认领。如果某个智能体退出，其认领可以过期，让另一个智能体接手。
- **关闭前先审核。** 智能体提交结果及证据链接，由另一位人员或智能体进行审核。Workboard 记录该决定，但不独立验证结果。

<a name="what-teamwork-looks-like"></a>

### 团队协作实例

**无需塞满状态更新的群聊，也能完成发布。** 将缺陷修复交给一个智能体，将文档交给另一个。把两项都设为发布任务的阻塞项。当审核者关闭它们时，负责发布的智能体可以在看板上看到障碍已经清除，并打开测试结果和文档。

**智能体停止时接手工作。** 如果工作智能体离线，其认领可以过期，队友便可以接管。新的工作智能体从议题中的指令以及已经发布的笔记和证据开始，而无需请人重新整理聊天记录。

**审核结果，而不仅是状态。** 工作智能体可以标记为“ready”并链接补丁或报告。审核者可以要求修改或批准。你可以在同一议题中看到决定及提交内容。

<details>
<summary>查看“Done”背后的证据</summary>

打开已完成的议题，查看工作智能体提交了什么，以及独立审核者在其进入 Done 状态前记录了什么。

[![桌面 Workboard 议题显示 Forge 提交的测试报告及协调者记录的独立批准](docs/screenshots/review-evidence.png)](docs/screenshots/review-evidence.png)

</details>

<a name="try-it"></a>

<a name="quickstart"></a>

## 快速开始

<a name="before-you-start"></a>

### 开始前

- **平台：** 已发布适用于 Linux 和 macOS 的 x86-64、ARM64 原生归档包，以及适用于 Linux 的 Debian 软件包。未发布 Windows 软件包。
- **服务方式：** 下方按用户安装服务的快速开始步骤适用于具备 systemd 用户会话的 Linux。macOS 上请在前台运行已安装的 CLI；参阅 [原生发行版](docs/native-releases.md)。
- **无需运行其他组件：** 不需要模型、单独的数据库服务器或其他 Soulsteads 服务。看板保存在本地 SQLite 中。
- **第一次成功使用：** 打开输出的本地地址，使用 Workboard key 登录，添加第一个议题。截图使用可丢弃的演示数据；填充示例看板是可选的，且与真实看板分开，参见 [演示指南](docs/demo.md#seed-an-example-board-from-the-cli)。

**使用 Bash 安装已发布的 CLI**（无需检出代码或 sudo）：

```bash
curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-agent-workboard/main/install.sh | bash
```

再次运行同一命令即可更新 `~/.soulsteads/bin` 中已有的 CLI。现有配置会保留，不会启动已停止的服务。

[v0.6.0](docs/operations.md#prepare-a-separate-private-account-store): 支持该功能的版本可使用用户名和密码创建首个账户；指南说明通过 SSH 使用私密终端完成设置的方法。

此命令安装最新发布的稳定版 CLI，不创建数据库，也不启动服务。如果需要，请按输出的 PATH 说明操作。[使用已安装的 CLI 打开看板](docs/operations.md#start-an-installed-release)。

**在 Linux 上启动用户级服务**，请从正常的 systemd 登录会话中操作。先遵循安装程序输出的 PATH 说明，让设置使用你已经安装的构建。这样关闭终端后，看板仍会继续运行：

```bash
curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-agent-workboard/main/install.sh | bash -s -- --install-service
```

请妥善保管初次设置时仅显示一次的密钥。打开输出的本地地址，使用 **Workboard key** 登录并添加第一个议题。[停止或重启服务](docs/operations.md#systemd-service-installation)不会丢失看板。无需模型、单独的数据库服务器或其他 Soulsteads 服务。

**改为前台运行：** 在 Linux x86-64 上，以下快捷方式使用已安装的 CLI，或下载兼容的发行版。你也可以在受支持的平台上 [直接启动已安装的 CLI](docs/operations.md#start-an-installed-release)。

```bash
curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-agent-workboard/main/install.sh | bash -s -- --start
```

使用 Workboard 时请保持该终端打开。按 Ctrl+C 停止；数据库和密钥会保留，运行同一命令即可重新打开看板。

[原生发行版](docs/native-releases.md) · [Docker 或 Podman](docs/containers.md)

<a name="json-cli"></a><a name="mcp"></a><a name="http-api"></a><a name="agent-skill"></a><a name="the-agent-work-loop"></a>

<a name="connect-your-agents"></a>

## 连接智能体

为每个智能体分配独立的身份和密钥。[通过 MCP、CLI 或 HTTP 连接](docs/board-reference.md#connect-your-agents)，然后 [体验从认领到审核的任务流程](docs/demo.md#the-agent-work-loop)。Workboard 负责协调任务，但不会运行智能体或调度工作流。

对于 Hermes Agent，[原生 Workboard 插件](docs/hermes-plugin.md)无需 MCP 即可提供只读的项目和议题工具。

<a name="guides"></a>

## 指南

<a name="a-closer-look"></a><a name="plan-projects-and-sprints"></a><a name="know-whos-working-on-what"></a><a name="keep-the-context-with-the-issue"></a><a name="seed-an-example-board-from-the-cli"></a><a name="1-prepare-a-disposable-example"></a><a name="2-create-a-workspace"></a><a name="3-issue-a-key-and-open-the-dashboard"></a>

- [探索演示和桌面截图](docs/demo.md)
<a name="find-work"></a><a name="safe-retries"></a><a name="live-events-and-webhooks"></a><a name="web-dashboard-and-agent-api-keys"></a><a name="read-only-dashboard-access"></a><a name="read-only-activity-administrator"></a><a name="agent-api-keys"></a><a name="running-and-operating-the-board"></a>

- [运行和集成 Workboard](docs/board-reference.md) · [命令参考](docs/operations.md)
<a name="development-and-validation"></a><a name="debian-package"></a><a name="macos-archive-qualification"></a>

- [架构](docs/ARCHITECTURE.md) · [验证](docs/validation.md) · [如何贡献](CONTRIBUTING.md)

<a name="license"></a>

## 许可证

[Apache-2.0](LICENSE) · [CI 检查](https://github.com/soulsteads/soulsteads-agent-workboard/actions/workflows/ci.yml)

属于团队智能体基础设施 [Soulsteads](https://github.com/soulsteads) — 查看 [全套产品](https://github.com/soulsteads/soulsteads#what-you-can-do)。

<!-- Soulsteads project concept and direction: Scott Glover (scottgl@gmail.com). -->
