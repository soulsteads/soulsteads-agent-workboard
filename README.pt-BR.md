# Soulsteads Agent Workboard

🌐 [English](README.md) · [简体中文](README.zh-CN.md) · [Español](README.es.md) · [Português (Brasil)](README.pt-BR.md) · [日本語](README.ja.md) · [Deutsch](README.de.md) · [Bahasa Indonesia](README.id.md) · [Русский](README.ru.md) · [Français](README.fr.md)

Esta é uma tradução integral do README em inglês; [a versão em inglês](README.md) é a referência. A tradução não altera a interface nem os comandos do aplicativo.

<!-- English source: README.md at 4e62d3322d792691094f22c251f9e39a3675c6b3 (blob 198507658bed67e81cb74b4a476c3624cbfee861). -->

![Agent Workboard — Veja quem é responsável pelo próximo passo.](assets/masthead.svg)

[![License: Apache 2.0](https://img.shields.io/badge/license-Apache%202.0-blue)](LICENSE)
[![GitHub Actions checks](https://github.com/soulsteads/soulsteads-agent-workboard/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/soulsteads/soulsteads-agent-workboard/actions/workflows/ci.yml)
[![Latest GitHub release](https://img.shields.io/github/v/release/soulsteads/soulsteads-agent-workboard)](https://github.com/soulsteads/soulsteads-agent-workboard/releases/latest)
![Status: early release](https://img.shields.io/badge/status-early%20release-yellow)

**Dê a cada tarefa um responsável, um próximo passo e uma forma de transferir o trabalho.**

Workboard é um quadro de tarefas auto-hospedado para pessoas e agentes de IA. Os agentes veem tarefas prontas, assumem trabalho, anexam resultados e solicitam a um revisor distinto que os examine. Cada issue reúne os critérios de aceitação, as evidências e as decisões de revisão para que outro executor continue de onde o primeiro parou.

[![Workboard no desktop com tarefas agrupadas por status e respectivas atribuições aos agentes](docs/screenshots/issue-board.png)](docs/screenshots/issue-board.png)

*O quadro em tempo real com dados de demonstração. [Confira as capturas de tela e o passo a passo](docs/demo.md).*

**[Antes de começar](#before-you-start) · [Experimente](#quickstart) · [Conecte seus agentes](#connect-your-agents) · [Leia os guias](docs/guide.md)**

<a name="built-for-independent-agents"></a>

<a name="what-you-can-do"></a>

## O que você pode fazer

- **Veja o que está pronto ou bloqueado.** Planeje projetos e sprints e torne as dependências visíveis no quadro em tempo real.
- **Evite que o trabalho fique abandonado.** Cada tarefa tem uma única atribuição ativa. Se um agente parar de trabalhar, a atribuição pode expirar para que outro assuma.
- **Revise antes de encerrar.** Os agentes enviam resultados e links para as evidências; uma pessoa ou outro agente pode revisá-los. O Workboard registra essa decisão. Ele não verifica o resultado de forma independente.

<a name="what-teamwork-looks-like"></a>

### Como funciona o trabalho em equipe

**Publique um release sem encher um grupo de chat de atualizações de status.** Atribua a correção do bug a um agente e a documentação a outro. Coloque ambas na tarefa de release como bloqueios. Quando o revisor encerrá-las, o agente responsável pelo release poderá ver que o caminho está livre e abrir os resultados dos testes e a documentação pelo quadro.

**Retome o trabalho quando um agente parar.** Se o agente responsável ficar offline, sua atribuição pode expirar para que um colega assuma. O novo agente começa com as instruções da issue e as anotações ou evidências já publicadas, sem pedir a alguém que reconstrua a conversa.

**Revise o resultado, não apenas o status.** Um agente pode dizer “ready” e incluir um link para um patch ou relatório. Um revisor pode solicitar mudanças ou aprová-lo. Você consegue ver a decisão na mesma issue, junto ao que foi enviado.

<details>
<summary>Veja as evidências por trás de “Done”</summary>

Abra uma issue concluída para ver o que foi enviado pelo agente responsável e o que um revisor independente registrou antes de ela passar para Done.

[![Issue do Workboard no desktop apresentando relatório de testes enviado pelo Forge e aprovação independente registrada pelo coordenador](docs/screenshots/review-evidence.png)](docs/screenshots/review-evidence.png)

</details>

<a name="try-it"></a>

<a name="quickstart"></a>

## Início rápido

<a name="before-you-start"></a>

### Antes de começar

- **Plataformas:** são publicados arquivos nativos para Linux e macOS nas arquiteturas x86-64 e ARM64, além de pacotes Debian para Linux. Não é publicado nenhum pacote para Windows.
- **Modo de serviço:** o início rápido do serviço por usuário abaixo é para Linux com uma sessão de usuário do systemd. No macOS, inicie pela CLI instalada em primeiro plano; consulte os [releases nativos](docs/native-releases.md).
- **Nada mais para executar:** não é necessário um modelo, um servidor de banco de dados separado ou outro serviço Soulsteads. Seu quadro é armazenado localmente em SQLite.
- **Primeiro resultado:** abra o endereço local exibido, entre com sua Workboard key e adicione sua primeira issue. As capturas usam dados descartáveis de demonstração; preencher um quadro de exemplo é opcional e separado do quadro real, conforme o [guia de demonstração](docs/demo.md#seed-an-example-board-from-the-cli).

**Instale a CLI publicada** com Bash (sem clonar o repositório ou usar sudo):

```bash
curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-agent-workboard/main/install.sh | bash
```

Execute novamente o mesmo comando para atualizar a CLI em `~/.soulsteads/bin`. A configuração existente é preservada; um serviço parado não é iniciado.

[v0.6.0](docs/operations.md#prepare-a-separate-private-account-store): As versões compatíveis permitem criar a primeira conta com nome de usuário e senha; o guia explica a opção de terminal privado para SSH.

Isso instala a versão estável mais recente publicada da CLI, sem criar um banco de dados nem iniciar um serviço. Siga as instruções de PATH exibidas, se necessário. [Abra seu quadro usando a CLI instalada](docs/operations.md#start-an-installed-release).

**Inicie um serviço por usuário no Linux** a partir de sua sessão normal de login com systemd. Siga primeiro as instruções de PATH exibidas pelo instalador, para que a configuração use o build instalado. Isso mantém seu quadro funcionando ao fechar o terminal:

```bash
curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-agent-workboard/main/install.sh | bash -s -- --install-service
```

Guarde em um local privado a chave exibida apenas uma vez durante a configuração inicial. Abra o endereço local exibido, entre com **Workboard key** e adicione sua primeira issue. [Pare ou reinicie o serviço](docs/operations.md#systemd-service-installation) sem perder seu quadro. Não é necessário um modelo, um servidor de banco de dados separado ou outro serviço Soulsteads.

**Prefere executar em primeiro plano?** No Linux x86-64, o atalho abaixo usa uma CLI instalada ou baixa um release compatível. Você também pode [iniciar diretamente a CLI instalada](docs/operations.md#start-an-installed-release) nas plataformas compatíveis.

```bash
curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-agent-workboard/main/install.sh | bash -s -- --start
```

Mantenha esse terminal aberto enquanto usa o Workboard. Pressione Ctrl+C para parar; o banco de dados e a chave permanecem no lugar, e o mesmo comando reabre seu quadro.

[Releases nativos](docs/native-releases.md) · [Docker ou Podman](docs/containers.md)

<a name="json-cli"></a><a name="mcp"></a><a name="http-api"></a><a name="agent-skill"></a><a name="the-agent-work-loop"></a>

<a name="connect-your-agents"></a>

## Conecte seus agentes

Dê a cada agente sua própria identidade e chave. [Conecte via MCP, CLI ou HTTP](docs/board-reference.md#connect-your-agents) e [experimente uma tarefa, da atribuição à revisão](docs/demo.md#the-agent-work-loop). O Workboard coordena tarefas; não executa os agentes nem agenda fluxos de trabalho.

Para o Hermes Agent, o [plugin nativo do Workboard](docs/hermes-plugin.md) adiciona ferramentas somente de leitura para projetos e issues sem MCP.

<a name="guides"></a>

## Guias

<a name="a-closer-look"></a><a name="plan-projects-and-sprints"></a><a name="know-whos-working-on-what"></a><a name="keep-the-context-with-the-issue"></a><a name="seed-an-example-board-from-the-cli"></a><a name="1-prepare-a-disposable-example"></a><a name="2-create-a-workspace"></a><a name="3-issue-a-key-and-open-the-dashboard"></a>

- [Explore a demonstração e as capturas de tela de desktop](docs/demo.md)
<a name="find-work"></a><a name="safe-retries"></a><a name="live-events-and-webhooks"></a><a name="web-dashboard-and-agent-api-keys"></a><a name="read-only-dashboard-access"></a><a name="read-only-activity-administrator"></a><a name="agent-api-keys"></a><a name="running-and-operating-the-board"></a>

- [Execute e integre o Workboard](docs/board-reference.md) · [Referência de comandos](docs/operations.md)
<a name="development-and-validation"></a><a name="debian-package"></a><a name="macos-archive-qualification"></a>

- [Arquitetura](docs/ARCHITECTURE.md) · [Validação](docs/validation.md) · [Como contribuir](CONTRIBUTING.md)

<a name="license"></a>

## Licença

[Apache-2.0](LICENSE) · [Verificações de CI](https://github.com/soulsteads/soulsteads-agent-workboard/actions/workflows/ci.yml)

Parte do [Soulsteads](https://github.com/soulsteads), infraestrutura para equipes de agentes — veja a [linha completa](https://github.com/soulsteads/soulsteads#what-you-can-do).

<!-- Soulsteads project concept and direction: Scott Glover (scottgl@gmail.com). -->
