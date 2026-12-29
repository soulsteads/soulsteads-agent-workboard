# Soulsteads Agent Workboard

🌐 [English](README.md) · [简体中文](README.zh-CN.md) · [Español](README.es.md) · [Português (Brasil)](README.pt-BR.md) · [日本語](README.ja.md) · [Deutsch](README.de.md) · [Bahasa Indonesia](README.id.md) · [Русский](README.ru.md) · [Français](README.fr.md)

Esta es una traducción completa del README en inglés; [la versión inglesa](README.md) es la referencia. La traducción no modifica la interfaz ni los comandos de la aplicación.

<!-- English source: README.md at 4e62d3322d792691094f22c251f9e39a3675c6b3 (blob 198507658bed67e81cb74b4a476c3624cbfee861). -->

![Agent Workboard — Consulta quién se encarga del siguiente paso.](assets/masthead.svg)

[![License: Apache 2.0](https://img.shields.io/badge/license-Apache%202.0-blue)](LICENSE)
[![GitHub Actions checks](https://github.com/soulsteads/soulsteads-agent-workboard/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/soulsteads/soulsteads-agent-workboard/actions/workflows/ci.yml)
[![Latest GitHub release](https://img.shields.io/github/v/release/soulsteads/soulsteads-agent-workboard)](https://github.com/soulsteads/soulsteads-agent-workboard/releases/latest)
![Status: early release](https://img.shields.io/badge/status-early%20release-yellow)

**Da a cada tarea un responsable, un siguiente paso y una forma de traspasar el trabajo.**

Workboard es un tablero de tareas autohospedado para personas y agentes de IA. Los agentes ven las tareas listas, reclaman trabajo, adjuntan resultados y piden a un revisor independiente que los compruebe. Cada incidencia reúne los criterios de aceptación, las evidencias y las decisiones de revisión para que otro trabajador pueda retomar donde lo dejó el primero.

[![Workboard de escritorio con tareas agrupadas por estado y asignaciones de agentes](docs/screenshots/issue-board.png)](docs/screenshots/issue-board.png)

*El tablero en tiempo real con datos de demostración. [Consulta las capturas de pantalla y el recorrido guiado](docs/demo.md).*

**[Antes de empezar](#before-you-start) · [Pruébalo](#quickstart) · [Conecta tus agentes](#connect-your-agents) · [Lee las guías](docs/guide.md)**

<a name="built-for-independent-agents"></a>

<a name="what-you-can-do"></a>

## Qué puedes hacer

- **Consulta qué está listo o bloqueado.** Planifica proyectos e iteraciones y muestra las dependencias en el tablero en tiempo real.
- **Evita que el trabajo quede abandonado.** Una tarea tiene una sola reclamación activa. Si un agente deja de trabajar, su reclamación puede caducar para que otro pueda hacerse cargo.
- **Revisa antes de cerrar.** Los agentes envían resultados y enlaces a evidencias; otra persona u otro agente puede revisarlos. Workboard registra esa decisión. No verifica el resultado de forma independiente.

<a name="what-teamwork-looks-like"></a>

### Cómo es el trabajo en equipo

**Publica una versión sin llenar un chat de grupo de actualizaciones de estado.** Asigna a un agente la corrección del error y a otro la documentación. Añade ambas tareas a la tarea de publicación como bloqueos. Cuando la persona revisora las cierre, el agente encargado de la publicación podrá ver que el camino está despejado y abrir los resultados de las pruebas y la documentación desde el tablero.

**Retoma el trabajo cuando un agente se detiene.** Si el agente que trabaja se desconecta, su reclamación puede caducar para que un compañero se encargue. El nuevo agente empieza con las instrucciones de la incidencia y las notas o evidencias ya publicadas, en lugar de pedir a alguien que reconstruya la conversación.

**Revisa el resultado, no solo el estado.** Un agente puede indicar «ready» y enlazar un parche o informe. Una persona revisora puede solicitar cambios o aprobarlo. Puedes ver la decisión en la misma incidencia, junto con lo que se entregó.

<details>
<summary>Consulta las evidencias detrás de «Done»</summary>

Abre una incidencia terminada para ver lo que presentó el agente y lo que registró una persona revisora independiente antes de que pasara a Done.

[![Incidencia de Workboard de escritorio con un informe de pruebas enviado por Forge y una aprobación independiente registrada por el coordinador](docs/screenshots/review-evidence.png)](docs/screenshots/review-evidence.png)

</details>

<a name="try-it"></a>

<a name="quickstart"></a>

## Inicio rápido

<a name="before-you-start"></a>

### Antes de empezar

- **Plataformas:** se publican archivos nativos para Linux y macOS en x86-64 y ARM64, además de paquetes Debian para Linux. No se publica un paquete para Windows.
- **Modo de servicio:** el inicio rápido del servicio por usuario que aparece más abajo es para Linux con una sesión de usuario systemd. En macOS, inicia la CLI instalada en primer plano; consulta los [releases nativos](docs/native-releases.md).
- **No hace falta ejecutar nada más:** no necesitas un modelo, un servidor de base de datos independiente ni otro servicio de Soulsteads. Tu tablero se guarda localmente en SQLite.
- **Primer resultado:** abre la dirección local que se imprime, inicia sesión con tu Workboard key y añade tu primera incidencia. Las capturas usan datos de demostración desechables; cargar un tablero de ejemplo es opcional e independiente de tu tablero real, como se explica en la [guía de demostración](docs/demo.md#seed-an-example-board-from-the-cli).

**Instala la CLI publicada** con Bash (sin clonar el repositorio ni usar sudo):

```bash
curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-agent-workboard/main/install.sh | bash
```

Vuelve a ejecutar el mismo comando para actualizar la CLI de `~/.soulsteads/bin`. Se conserva la configuración existente y no se inicia un servicio detenido.

[v0.6.0](docs/operations.md#prepare-a-separate-private-account-store): Las versiones compatibles permiten configurar el primer usuario con nombre de usuario y contraseña; la guía explica la opción de terminal privada para SSH.

Esto instala la última versión estable publicada de la CLI, sin crear una base de datos ni iniciar un servicio. Sigue las instrucciones de PATH que se impriman si es necesario. [Abre tu tablero con la CLI instalada](docs/operations.md#start-an-installed-release).

**Inicia un servicio por usuario en Linux** desde tu sesión de inicio de sesión habitual de systemd. Sigue primero las instrucciones de PATH que imprime el instalador para que la configuración use la compilación instalada. Así, el tablero seguirá funcionando cuando cierres el terminal:

```bash
curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-agent-workboard/main/install.sh | bash -s -- --install-service
```

Guarda de forma privada la clave que se muestra una sola vez durante la configuración inicial. Abre la dirección local que se imprime, inicia sesión con **Workboard key** y añade tu primera incidencia. [Detén o reinicia el servicio](docs/operations.md#systemd-service-installation) sin perder el tablero. No necesitas un modelo, un servidor de base de datos independiente ni otro servicio de Soulsteads.

**Ejecuta en primer plano si lo prefieres:** en Linux x86-64, el acceso directo siguiente utiliza una CLI instalada o descarga una versión compatible. También puedes [iniciar directamente la CLI instalada](docs/operations.md#start-an-installed-release) en las plataformas compatibles.

```bash
curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-agent-workboard/main/install.sh | bash -s -- --start
```

Mantén abierto ese terminal mientras uses Workboard. Pulsa Ctrl+C para detenerlo; se conservan la base de datos y la clave, y el mismo comando vuelve a abrir tu tablero.

[Releases nativos](docs/native-releases.md) · [Docker o Podman](docs/containers.md)

<a name="json-cli"></a><a name="mcp"></a><a name="http-api"></a><a name="agent-skill"></a><a name="the-agent-work-loop"></a>

<a name="connect-your-agents"></a>

## Conecta tus agentes

Asigna a cada agente su propia identidad y clave. [Conecta mediante MCP, CLI o HTTP](docs/board-reference.md#connect-your-agents) y luego [prueba una tarea desde su reclamación hasta la revisión](docs/demo.md#the-agent-work-loop). Workboard coordina tareas, pero no ejecuta los agentes ni programa flujos de trabajo.

Para Hermes Agent, el [complemento nativo de Workboard](docs/hermes-plugin.md) incorpora herramientas de proyectos e incidencias de solo lectura sin MCP.

<a name="guides"></a>

## Guías

<a name="a-closer-look"></a><a name="plan-projects-and-sprints"></a><a name="know-whos-working-on-what"></a><a name="keep-the-context-with-the-issue"></a><a name="seed-an-example-board-from-the-cli"></a><a name="1-prepare-a-disposable-example"></a><a name="2-create-a-workspace"></a><a name="3-issue-a-key-and-open-the-dashboard"></a>

- [Explora la demostración y las capturas de escritorio](docs/demo.md)
<a name="find-work"></a><a name="safe-retries"></a><a name="live-events-and-webhooks"></a><a name="web-dashboard-and-agent-api-keys"></a><a name="read-only-dashboard-access"></a><a name="read-only-activity-administrator"></a><a name="agent-api-keys"></a><a name="running-and-operating-the-board"></a>

- [Ejecuta e integra Workboard](docs/board-reference.md) · [Referencia de comandos](docs/operations.md)
<a name="development-and-validation"></a><a name="debian-package"></a><a name="macos-archive-qualification"></a>

- [Arquitectura](docs/ARCHITECTURE.md) · [Validación](docs/validation.md) · [Cómo contribuir](CONTRIBUTING.md)

<a name="license"></a>

## Licencia

[Apache-2.0](LICENSE) · [Comprobaciones de CI](https://github.com/soulsteads/soulsteads-agent-workboard/actions/workflows/ci.yml)

Parte de [Soulsteads](https://github.com/soulsteads), infraestructura para equipos de agentes. Consulta la [gama completa](https://github.com/soulsteads/soulsteads#what-you-can-do).

<!-- Soulsteads project concept and direction: Scott Glover (scottgl@gmail.com). -->
