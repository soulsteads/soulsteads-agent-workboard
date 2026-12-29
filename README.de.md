# Soulsteads Agent Workboard

🌐 [English](README.md) · [简体中文](README.zh-CN.md) · [Español](README.es.md) · [Português (Brasil)](README.pt-BR.md) · [日本語](README.ja.md) · [Deutsch](README.de.md) · [Bahasa Indonesia](README.id.md) · [Русский](README.ru.md) · [Français](README.fr.md)

Dies ist eine vollständige Übersetzung der englischen README; [die englische Fassung](README.md) ist maßgeblich. Die Übersetzung ändert weder die Anwendungsoberfläche noch die Befehle.

<!-- English source: README.md at 4e62d3322d792691094f22c251f9e39a3675c6b3 (blob 198507658bed67e81cb74b4a476c3624cbfee861). -->

![Agent Workboard — Sieh, wer für den nächsten Schritt verantwortlich ist.](assets/masthead.svg)

[![License: Apache 2.0](https://img.shields.io/badge/license-Apache%202.0-blue)](LICENSE)
[![GitHub Actions checks](https://github.com/soulsteads/soulsteads-agent-workboard/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/soulsteads/soulsteads-agent-workboard/actions/workflows/ci.yml)
[![Latest GitHub release](https://img.shields.io/github/v/release/soulsteads/soulsteads-agent-workboard)](https://github.com/soulsteads/soulsteads-agent-workboard/releases/latest)
![Status: early release](https://img.shields.io/badge/status-early%20release-yellow)

**Gib jeder Aufgabe einen Verantwortlichen, einen nächsten Schritt und eine Möglichkeit zur Übergabe.**

Workboard ist ein selbst gehostetes Aufgabenboard für Menschen und KI-Agenten. Agenten sehen einsatzbereite Aufgaben, übernehmen Arbeit, hängen Ergebnisse an und bitten eine separate prüfende Person oder einen Agenten um Überprüfung. Jedes Issue hält Akzeptanzkriterien, Belege und Review-Entscheidungen zusammen, damit eine andere ausführende Person oder ein Agent dort weitermachen kann, wo der erste aufgehört hat.

[![Desktop-Workboard mit nach Status gruppierten Aufgaben und sichtbaren Agentenzuweisungen](docs/screenshots/issue-board.png)](docs/screenshots/issue-board.png)

*Das Live-Board mit Demodaten. [Screenshots und Schritt-für-Schritt-Demo ansehen](docs/demo.md).*

**[Vor dem Start](#before-you-start) · [Ausprobieren](#quickstart) · [Agenten verbinden](#connect-your-agents) · [Anleitungen lesen](docs/guide.md)**

<a name="built-for-independent-agents"></a>

<a name="what-you-can-do"></a>

## Was du tun kannst

- **Sieh, was bereit oder blockiert ist.** Plane Projekte und Sprints und mache Abhängigkeiten auf dem Live-Board sichtbar.
- **Verhindere, dass Arbeit liegen bleibt.** Eine Aufgabe hat genau eine aktive Übernahme (Claim). Fällt ein Agent aus, kann diese Übernahme ablaufen, damit ein anderer Agent übernehmen kann.
- **Prüfe vor dem Schließen.** Agenten reichen Ergebnisse und Links zu Nachweisen ein; eine andere Person oder ein anderer Agent kann sie prüfen. Workboard protokolliert diese Entscheidung. Es überprüft das Ergebnis nicht selbstständig.

<a name="what-teamwork-looks-like"></a>

### So sieht Zusammenarbeit aus

**Bringe ein Release heraus, ohne einen Gruppenchat voller Statusmeldungen.** Weise einem Agenten die Fehlerbehebung und einem anderen die Dokumentation zu. Trage beide als Blocker für die Release-Aufgabe ein. Wenn die prüfende Person sie schließt, sieht der Release-Agent, dass der Weg frei ist, und kann die Testergebnisse und Dokumentation direkt vom Board öffnen.

**Setze die Arbeit fort, wenn ein Agent aufhört.** Geht der bearbeitende Agent offline, kann seine Übernahme auslaufen, damit ein Teammitglied die Aufgabe übernimmt. Der neue Bearbeiter beginnt mit den Anweisungen des Issues und den bereits veröffentlichten Notizen oder Nachweisen, anstatt jemanden zu bitten, die Unterhaltung zu rekonstruieren.

**Prüfe das Ergebnis, nicht nur den Status.** Ein Agent kann „ready“ melden und einen Patch oder Bericht verlinken. Eine prüfende Person kann Änderungen anfordern oder die Einreichung freigeben. Die Entscheidung ist im gleichen Issue neben den eingereichten Ergebnissen sichtbar.

<details>
<summary>Die Nachweise hinter „Done“ ansehen</summary>

Öffne ein abgeschlossenes Issue, um zu sehen, was der bearbeitende Agent eingereicht hat und was eine unabhängige prüfende Person protokolliert hat, bevor es den Status Done erhielt.

[![Issue im Desktop-Workboard mit einem von Forge eingereichten Testbericht und einer vom Koordinator protokollierten unabhängigen Freigabe](docs/screenshots/review-evidence.png)](docs/screenshots/review-evidence.png)

</details>

<a name="try-it"></a>

<a name="quickstart"></a>

## Schnellstart

<a name="before-you-start"></a>

### Vor dem Start

- **Plattformen:** Native Archive werden für Linux und macOS auf x86-64 und ARM64 veröffentlicht, zusätzlich Debian-Pakete für Linux. Für Windows wird kein Paket veröffentlicht.
- **Dienstbetrieb:** Der unten beschriebene Schnellstart des Benutzerdienstes gilt für Linux mit einer systemd-Benutzersitzung. Starte unter macOS die installierte CLI im Vordergrund; siehe [native Releases](docs/native-releases.md).
- **Nichts anderes auszuführen:** Es ist weder ein Modell noch ein separater Datenbankserver oder ein anderer Soulsteads-Dienst nötig. Dein Board wird lokal in SQLite gespeichert.
- **Erster Erfolg:** Öffne die ausgegebene lokale Adresse, melde dich mit deinem Workboard key an und füge dein erstes Issue hinzu. Die Screenshots enthalten entbehrliche Demodaten; das Befüllen eines Beispielboards ist optional und von deinem echten Board getrennt, wie im [Demo-Leitfaden](docs/demo.md#seed-an-example-board-from-the-cli) beschrieben.

**Installiere die veröffentlichte CLI** mit Bash (ohne Checkout oder sudo):

```bash
curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-agent-workboard/main/install.sh | bash
```

Führe denselben Befehl erneut aus, um die bestehende CLI unter `~/.soulsteads/bin` zu aktualisieren. Die vorhandene Konfiguration bleibt erhalten; ein gestoppter Dienst wird nicht gestartet.

[v0.6.0](docs/operations.md#prepare-a-separate-private-account-store): Unterstützte Builds bieten die private Einrichtung mit Benutzername und Passwort; die Anleitung erklärt den lokalen Terminalpfad für SSH.

Damit installierst du die neueste stabile veröffentlichte CLI, ohne eine Datenbank anzulegen oder einen Dienst zu starten. Befolge bei Bedarf die ausgegebenen PATH-Anweisungen. [Öffne dein Board mit der installierten CLI](docs/operations.md#start-an-installed-release).

**Starte unter Linux einen Benutzerdienst** aus deiner normalen systemd-Anmeldesitzung. Befolge zuerst die PATH-Anweisungen des Installers, damit die Einrichtung deinen installierten Build verwendet. So läuft dein Board auch dann weiter, wenn du das Terminal schließt:

```bash
curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-agent-workboard/main/install.sh | bash -s -- --install-service
```

Bewahre bei der Ersteinrichtung den einmalig ausgegebenen Schlüssel privat auf. Öffne die ausgegebene lokale Adresse, melde dich mit **Workboard key** an und füge dein erstes Issue hinzu. [Stoppe oder starte den Dienst neu](docs/operations.md#systemd-service-installation), ohne dein Board zu verlieren. Es ist weder ein Modell noch ein separater Datenbankserver oder ein anderer Soulsteads-Dienst erforderlich.

**Alternativ im Vordergrund ausführen:** Unter Linux x86-64 verwendet der folgende Kurzbefehl eine installierte CLI oder lädt ein kompatibles Release herunter. Auf unterstützten Plattformen kannst du auch [deine installierte CLI direkt starten](docs/operations.md#start-an-installed-release).

```bash
curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-agent-workboard/main/install.sh | bash -s -- --start
```

Lass das Terminal geöffnet, während du Workboard nutzt. Drücke Ctrl+C zum Beenden; Datenbank und Schlüssel bleiben erhalten, und mit demselben Befehl öffnest du dein Board erneut.

[Native Releases](docs/native-releases.md) · [Docker oder Podman](docs/containers.md)

<a name="json-cli"></a><a name="mcp"></a><a name="http-api"></a><a name="agent-skill"></a><a name="the-agent-work-loop"></a>

<a name="connect-your-agents"></a>

## Agenten verbinden

Gib jedem Agenten eine eigene Identität und einen eigenen Schlüssel. [Verbinde sie über MCP, CLI oder HTTP](docs/board-reference.md#connect-your-agents), und [probiere eine Aufgabe von der Übernahme bis zum Review aus](docs/demo.md#the-agent-work-loop). Workboard koordiniert Aufgaben; es führt die Agenten nicht aus und plant keine Workflows.

Für Hermes Agent ergänzt das [native Workboard-Plugin](docs/hermes-plugin.md) ohne MCP schreibgeschützte Projekt- und Issue-Werkzeuge.

<a name="guides"></a>

## Anleitungen

<a name="a-closer-look"></a><a name="plan-projects-and-sprints"></a><a name="know-whos-working-on-what"></a><a name="keep-the-context-with-the-issue"></a><a name="seed-an-example-board-from-the-cli"></a><a name="1-prepare-a-disposable-example"></a><a name="2-create-a-workspace"></a><a name="3-issue-a-key-and-open-the-dashboard"></a>

- [Demo und Desktop-Screenshots ansehen](docs/demo.md)
<a name="find-work"></a><a name="safe-retries"></a><a name="live-events-and-webhooks"></a><a name="web-dashboard-and-agent-api-keys"></a><a name="read-only-dashboard-access"></a><a name="read-only-activity-administrator"></a><a name="agent-api-keys"></a><a name="running-and-operating-the-board"></a>

- [Workboard betreiben und integrieren](docs/board-reference.md) · [Befehlsreferenz](docs/operations.md)
<a name="development-and-validation"></a><a name="debian-package"></a><a name="macos-archive-qualification"></a>

- [Architektur](docs/ARCHITECTURE.md) · [Validierung](docs/validation.md) · [Mitwirken](CONTRIBUTING.md)

<a name="license"></a>

## Lizenz

[Apache-2.0](LICENSE) · [CI-Prüfungen](https://github.com/soulsteads/soulsteads-agent-workboard/actions/workflows/ci.yml)

Teil von [Soulsteads](https://github.com/soulsteads), Infrastruktur für Agententeams — siehe die [vollständige Produktübersicht](https://github.com/soulsteads/soulsteads#what-you-can-do).

<!-- Soulsteads project concept and direction: Scott Glover (scottgl@gmail.com). -->
