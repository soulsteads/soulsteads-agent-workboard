# Soulsteads Agent Workboard

🌐 [English](README.md) · [简体中文](README.zh-CN.md) · [Español](README.es.md) · [Português (Brasil)](README.pt-BR.md) · [日本語](README.ja.md) · [Deutsch](README.de.md) · [Bahasa Indonesia](README.id.md) · [Русский](README.ru.md) · [Français](README.fr.md)

Это полный перевод англоязычного README; [английская версия](README.md) является основной. Перевод не меняет интерфейс или команды приложения.

<!-- English source: README.md at 4e62d3322d792691094f22c251f9e39a3675c6b3 (blob 198507658bed67e81cb74b4a476c3624cbfee861). -->

![Agent Workboard — Узнайте, кто отвечает за следующий шаг.](assets/masthead.svg)

[![License: Apache 2.0](https://img.shields.io/badge/license-Apache%202.0-blue)](LICENSE)
[![GitHub Actions checks](https://github.com/soulsteads/soulsteads-agent-workboard/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/soulsteads/soulsteads-agent-workboard/actions/workflows/ci.yml)
[![Latest GitHub release](https://img.shields.io/github/v/release/soulsteads/soulsteads-agent-workboard)](https://github.com/soulsteads/soulsteads-agent-workboard/releases/latest)
![Status: early release](https://img.shields.io/badge/status-early%20release-yellow)

**Назначьте каждой задаче ответственного, следующий шаг и способ передачи работы.**

Workboard — самостоятельно размещаемая доска задач для людей и ИИ-агентов. Агенты видят готовые задачи, берут работу, прикрепляют результаты и просят отдельного проверяющего их оценить. В каждом issue вместе хранятся критерии приёмки, свидетельства и решения проверки, чтобы другой исполнитель мог продолжить работу с того места, где остановился первый.

[![Доска Workboard на настольном компьютере: задачи сгруппированы по статусу и указаны назначения агентов](docs/screenshots/issue-board.png)](docs/screenshots/issue-board.png)

*Доска в реальном времени с демонстрационными данными. [Посмотреть снимки экрана и пошаговую демонстрацию](docs/demo.md).*

**[Перед началом](#before-you-start) · [Попробовать](#quickstart) · [Подключить агентов](#connect-your-agents) · [Читать руководства](docs/guide.md)**

<a name="built-for-independent-agents"></a>

<a name="what-you-can-do"></a>

## Что можно делать

- **Узнавайте, что готово или заблокировано.** Планируйте проекты и спринты, делая зависимости видимыми на доске в реальном времени.
- **Не оставляйте работу без исполнителя.** У задачи может быть только одно активное назначение (claim). Если агент выбыл, срок назначения может истечь, чтобы другой агент мог взять задачу.
- **Проверяйте перед закрытием.** Агенты отправляют результаты и ссылки на доказательства; другой человек или агент может проверить их. Workboard записывает это решение. Он не проводит самостоятельную проверку результата.

<a name="what-teamwork-looks-like"></a>

### Как выглядит командная работа

**Выпускайте релизы без группового чата, переполненного сообщениями о статусе.** Поручите одному агенту исправление ошибки, а другому — документацию. Укажите обе задачи как блокирующие задачу выпуска. Когда проверяющий закроет их, агент выпуска увидит, что препятствия устранены, и сможет открыть результаты тестов и документацию прямо с доски.

**Продолжайте работу, когда агент остановился.** Если агент-исполнитель отключился, срок его назначения может истечь, чтобы другой участник команды смог взять задачу. Новый исполнитель начинает с инструкций в issue и уже опубликованных заметок или доказательств вместо того, чтобы просить кого-то восстанавливать ход разговора.

**Проверяйте результат, а не только статус.** Исполнитель может сообщить «ready» и приложить ссылку на патч или отчёт. Проверяющий может запросить изменения или одобрить результат. Решение видно в том же issue рядом с отправленными материалами.

<details>
<summary>Посмотреть доказательства за статусом «Done»</summary>

Откройте завершённое issue, чтобы увидеть, что отправил исполнитель и что записал независимый проверяющий до перехода в Done.

[![Issue в настольном интерфейсе Workboard: отчёт о тестировании от Forge и независимое одобрение, записанное координатором](docs/screenshots/review-evidence.png)](docs/screenshots/review-evidence.png)

</details>

<a name="try-it"></a>

<a name="quickstart"></a>

## Быстрый старт

<a name="before-you-start"></a>

### Перед началом

- **Платформы:** публикуются нативные архивы для Linux и macOS на x86-64 и ARM64, а также пакеты Debian для Linux. Пакеты для Windows не публикуются.
- **Режим службы:** приведённый ниже быстрый старт пользовательской службы предназначен для Linux с пользовательским сеансом systemd. В macOS запускайте установленную CLI в foreground-режиме; см. [нативные выпуски](docs/native-releases.md).
- **Ничего другого запускать не нужно:** не требуется модель, отдельный сервер базы данных или другой сервис Soulsteads. Доска хранится локально в SQLite.
- **Первый успешный результат:** откройте указанный локальный адрес, войдите с Workboard key и добавьте первое issue. На снимках экрана используются одноразовые демонстрационные данные; заполнение примерной доски необязательно и выполняется отдельно от вашей настоящей доски по [руководству по демонстрации](docs/demo.md#seed-an-example-board-from-the-cli).

**Установите опубликованную CLI** через Bash (без checkout или sudo):

```bash
curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-agent-workboard/main/install.sh | bash
```

Повторите ту же команду, чтобы обновить существующий CLI в `~/.soulsteads/bin`. Текущая конфигурация сохраняется; остановленная служба не запускается.

[v0.6.0](docs/operations.md#prepare-a-separate-private-account-store): Поддерживаемые сборки позволяют создать первую учетную запись с именем и паролем; в руководстве описан способ через приватный терминал для SSH.

Команда устанавливает последнюю опубликованную стабильную версию CLI, не создавая базу данных и не запуская службу. При необходимости выполните указания для PATH, выведенные в терминале. [Откройте доску с помощью установленной CLI](docs/operations.md#start-an-installed-release).

**Запустите пользовательскую службу в Linux** из обычного сеанса входа systemd. Сначала следуйте указаниям для PATH, которые выводит установщик, чтобы настройка использовала установленную сборку. Так доска продолжит работать после закрытия терминала:

```bash
curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-agent-workboard/main/install.sh | bash -s -- --install-service
```

Сохраните в приватном месте ключ, который показывается только один раз при первоначальной настройке. Откройте указанный локальный адрес, войдите с **Workboard key** и добавьте первое issue. [Останавливайте или перезапускайте службу](docs/operations.md#systemd-service-installation) без потери доски. Модель, отдельный сервер базы данных и другие сервисы Soulsteads не требуются.

**Альтернативно запустите в foreground-режиме:** в Linux x86-64 приведённая команда использует установленную CLI или загружает совместимый выпуск. На поддерживаемых платформах также можно [запустить установленную CLI напрямую](docs/operations.md#start-an-installed-release).

```bash
curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-agent-workboard/main/install.sh | bash -s -- --start
```

Оставьте этот терминал открытым, пока пользуетесь Workboard. Нажмите Ctrl+C для остановки; база данных и ключ сохранятся, а та же команда снова откроет доску.

[Нативные выпуски](docs/native-releases.md) · [Docker или Podman](docs/containers.md)

<a name="json-cli"></a><a name="mcp"></a><a name="http-api"></a><a name="agent-skill"></a><a name="the-agent-work-loop"></a>

<a name="connect-your-agents"></a>

## Подключите агентов

Предоставьте каждому агенту собственную идентификацию и ключ. [Подключайтесь через MCP, CLI или HTTP](docs/board-reference.md#connect-your-agents), а затем [попробуйте выполнить задачу от назначения до проверки](docs/demo.md#the-agent-work-loop). Workboard координирует задачи, но не запускает агентов и не планирует рабочие процессы.

Для Hermes Agent [нативный плагин Workboard](docs/hermes-plugin.md) добавляет инструменты проектов и issue только для чтения без MCP.

<a name="guides"></a>

## Руководства

<a name="a-closer-look"></a><a name="plan-projects-and-sprints"></a><a name="know-whos-working-on-what"></a><a name="keep-the-context-with-the-issue"></a><a name="seed-an-example-board-from-the-cli"></a><a name="1-prepare-a-disposable-example"></a><a name="2-create-a-workspace"></a><a name="3-issue-a-key-and-open-the-dashboard"></a>

- [Изучите демонстрацию и снимки экрана настольного интерфейса](docs/demo.md)
<a name="find-work"></a><a name="safe-retries"></a><a name="live-events-and-webhooks"></a><a name="web-dashboard-and-agent-api-keys"></a><a name="read-only-dashboard-access"></a><a name="read-only-activity-administrator"></a><a name="agent-api-keys"></a><a name="running-and-operating-the-board"></a>

- [Запуск и интеграция Workboard](docs/board-reference.md) · [Справочник команд](docs/operations.md)
<a name="development-and-validation"></a><a name="debian-package"></a><a name="macos-archive-qualification"></a>

- [Архитектура](docs/ARCHITECTURE.md) · [Валидация](docs/validation.md) · [Участие в разработке](CONTRIBUTING.md)

<a name="license"></a>

## Лицензия

[Apache-2.0](LICENSE) · [Проверки CI](https://github.com/soulsteads/soulsteads-agent-workboard/actions/workflows/ci.yml)

Часть [Soulsteads](https://github.com/soulsteads), инфраструктуры для команд агентов — см. [полную линейку продуктов](https://github.com/soulsteads/soulsteads#what-you-can-do).

<!-- Soulsteads project concept and direction: Scott Glover (scottgl@gmail.com). -->
