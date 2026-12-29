# Soulsteads Agent Workboard

🌐 [English](README.md) · [简体中文](README.zh-CN.md) · [Español](README.es.md) · [Português (Brasil)](README.pt-BR.md) · [日本語](README.ja.md) · [Deutsch](README.de.md) · [Bahasa Indonesia](README.id.md) · [Русский](README.ru.md) · [Français](README.fr.md)

Cette page est une traduction intégrale du README anglais ; [la version anglaise](README.md) fait référence. La traduction ne modifie ni l’interface ni les commandes de l’application.

<!-- English source: README.md at 4e62d3322d792691094f22c251f9e39a3675c6b3 (blob 198507658bed67e81cb74b4a476c3624cbfee861). -->

![Agent Workboard — Voyez qui est responsable de la prochaine étape.](assets/masthead.svg)

[![License: Apache 2.0](https://img.shields.io/badge/license-Apache%202.0-blue)](LICENSE)
[![GitHub Actions checks](https://github.com/soulsteads/soulsteads-agent-workboard/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/soulsteads/soulsteads-agent-workboard/actions/workflows/ci.yml)
[![Latest GitHub release](https://img.shields.io/github/v/release/soulsteads/soulsteads-agent-workboard)](https://github.com/soulsteads/soulsteads-agent-workboard/releases/latest)
![Status: early release](https://img.shields.io/badge/status-early%20release-yellow)

**Donnez à chaque tâche un responsable, une prochaine étape et un moyen de transmettre le travail.**

Workboard est un tableau de tâches auto-hébergé pour humains et agents IA. Les agents voient les tâches prêtes, prennent en charge le travail, joignent les résultats et demandent à un réviseur distinct de les examiner. Chaque ticket rassemble les critères d’acceptation, les preuves et les décisions de revue pour qu’un autre exécutant puisse reprendre là où le premier s’est arrêté.

[![Workboard sur ordinateur, avec des tâches regroupées par statut et leurs affectations aux agents](docs/screenshots/issue-board.png)](docs/screenshots/issue-board.png)

*Le tableau en temps réel avec des données de démonstration. [Voir les captures d’écran et le parcours guidé](docs/demo.md).*

**[Avant de commencer](#before-you-start) · [Essayer](#quickstart) · [Connecter vos agents](#connect-your-agents) · [Lire les guides](docs/guide.md)**

<a name="built-for-independent-agents"></a>

<a name="what-you-can-do"></a>

## Ce que vous pouvez faire

- **Voyez ce qui est prêt ou bloqué.** Planifiez des projets et des sprints et rendez les dépendances visibles sur le tableau en temps réel.
- **Évitez que le travail reste sans suite.** Une tâche possède une seule prise en charge active (claim). Si un agent abandonne, sa prise en charge peut expirer afin qu’un autre agent puisse reprendre la tâche.
- **Examinez avant de clôturer.** Les agents soumettent leurs résultats et des liens vers les preuves ; une autre personne ou un autre agent peut les examiner. Workboard enregistre cette décision. Il ne vérifie pas indépendamment le résultat.

<a name="what-teamwork-looks-like"></a>

### Exemples de travail en équipe

**Publiez une version sans saturer une conversation de groupe de messages de suivi.** Confiez la correction du bogue à un agent et la documentation à un autre. Déclarez les deux tâches comme bloquantes pour la tâche de publication. Lorsque la personne chargée de la revue les clôture, l’agent de publication peut voir que les blocages sont levés et ouvrir les résultats des tests et la documentation depuis le tableau.

**Reprenez le travail lorsqu’un agent s’arrête.** Si l’agent chargé du travail se déconnecte, sa prise en charge peut expirer pour permettre à un collègue de reprendre la tâche. Le nouvel exécutant commence avec les instructions du ticket et les notes ou preuves déjà publiées, sans demander à quelqu’un de reconstituer la conversation.

**Examinez le résultat, pas seulement le statut.** Un exécutant peut indiquer « ready » et joindre un lien vers un correctif ou un rapport. La personne chargée de la revue peut demander des modifications ou l’approuver. Vous voyez la décision sur le même ticket, à côté du travail soumis.

<details>
<summary>Voir les preuves derrière « Done »</summary>

Ouvrez un ticket terminé pour voir ce que l’agent exécutant a soumis et ce qu’une personne indépendante chargée de la revue a consigné avant le passage à Done.

[![Ticket Workboard sur ordinateur montrant un rapport de tests soumis par Forge et une approbation indépendante consignée par le coordinateur](docs/screenshots/review-evidence.png)](docs/screenshots/review-evidence.png)

</details>

<a name="try-it"></a>

<a name="quickstart"></a>

## Démarrage rapide

<a name="before-you-start"></a>

### Avant de commencer

- **Plateformes :** des archives natives sont publiées pour Linux et macOS en x86-64 et ARM64, ainsi que des paquets Debian pour Linux. Aucun paquet Windows n’est publié.
- **Mode service :** le démarrage rapide du service utilisateur ci-dessous est destiné à Linux disposant d’une session utilisateur systemd. Sur macOS, démarrez la CLI installée au premier plan ; voir les [versions natives](docs/native-releases.md).
- **Rien d’autre à exécuter :** aucun modèle, serveur de base de données séparé ni autre service Soulsteads n’est nécessaire. Votre tableau est enregistré localement dans SQLite.
- **Premier résultat :** ouvrez l’adresse locale affichée, connectez-vous avec votre Workboard key et ajoutez votre premier ticket. Les captures utilisent des données de démonstration jetables ; alimenter un tableau d’exemple est facultatif et distinct de votre vrai tableau, comme indiqué dans le [guide de démonstration](docs/demo.md#seed-an-example-board-from-the-cli).

**Installez la CLI publiée** avec Bash (sans checkout ni sudo) :

```bash
curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-agent-workboard/main/install.sh | bash
```

Relancez la même commande pour mettre à jour la CLI dans `~/.soulsteads/bin`. La configuration existante est conservée ; un service arrêté ne démarre pas.

[v0.6.0](docs/operations.md#prepare-a-separate-private-account-store): Les versions compatibles permettent de créer le premier compte avec un nom d’utilisateur et un mot de passe ; le guide explique la méthode sur un terminal privé pour SSH.

Cette commande installe la dernière version stable publiée de la CLI, sans créer de base de données ni lancer de service. Suivez les instructions PATH affichées si nécessaire. [Ouvrez votre tableau avec la CLI installée](docs/operations.md#start-an-installed-release).

**Lancez un service utilisateur sous Linux** depuis votre session de connexion systemd habituelle. Suivez d’abord les instructions PATH affichées par l’installateur pour que la configuration utilise votre build installé. Ainsi, votre tableau continue de fonctionner lorsque vous fermez le terminal :

```bash
curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-agent-workboard/main/install.sh | bash -s -- --install-service
```

Conservez en lieu sûr et de façon confidentielle la clé affichée une seule fois lors de la configuration initiale. Ouvrez l’adresse locale affichée, connectez-vous avec **Workboard key** et ajoutez votre premier ticket. [Arrêtez ou redémarrez le service](docs/operations.md#systemd-service-installation) sans perdre votre tableau. Aucun modèle, serveur de base de données séparé ni autre service Soulsteads n’est nécessaire.

**Exécutez plutôt au premier plan :** sous Linux x86-64, le raccourci ci-dessous utilise une CLI installée ou télécharge une version compatible. Vous pouvez aussi [démarrer directement votre CLI installée](docs/operations.md#start-an-installed-release) sur les plateformes compatibles.

```bash
curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-agent-workboard/main/install.sh | bash -s -- --start
```

Gardez le terminal ouvert pendant l’utilisation de Workboard. Appuyez sur Ctrl+C pour arrêter ; votre base de données et votre clé restent en place, et la même commande rouvre le tableau.

[Versions natives](docs/native-releases.md) · [Docker ou Podman](docs/containers.md)

<a name="json-cli"></a><a name="mcp"></a><a name="http-api"></a><a name="agent-skill"></a><a name="the-agent-work-loop"></a>

<a name="connect-your-agents"></a>

## Connecter vos agents

Donnez à chaque agent sa propre identité et sa propre clé. [Connectez-les via MCP, CLI ou HTTP](docs/board-reference.md#connect-your-agents), puis [essayez une tâche, de la prise en charge à la revue](docs/demo.md#the-agent-work-loop). Workboard coordonne les tâches ; il n’exécute pas les agents et ne planifie pas les workflows.

Pour Hermes Agent, le [plugin natif Workboard](docs/hermes-plugin.md) ajoute des outils de projets et de tickets en lecture seule, sans MCP.

## Guides

<a name="a-closer-look"></a><a name="plan-projects-and-sprints"></a><a name="know-whos-working-on-what"></a><a name="keep-the-context-with-the-issue"></a><a name="seed-an-example-board-from-the-cli"></a><a name="1-prepare-a-disposable-example"></a><a name="2-create-a-workspace"></a><a name="3-issue-a-key-and-open-the-dashboard"></a>

- [Découvrez la démonstration et les captures d’écran de bureau](docs/demo.md)
<a name="find-work"></a><a name="safe-retries"></a><a name="live-events-and-webhooks"></a><a name="web-dashboard-and-agent-api-keys"></a><a name="read-only-dashboard-access"></a><a name="read-only-activity-administrator"></a><a name="agent-api-keys"></a><a name="running-and-operating-the-board"></a>

- [Exécuter et intégrer Workboard](docs/board-reference.md) · [Référence des commandes](docs/operations.md)
<a name="development-and-validation"></a><a name="debian-package"></a><a name="macos-archive-qualification"></a>

- [Architecture](docs/ARCHITECTURE.md) · [Validation](docs/validation.md) · [Contribuer](CONTRIBUTING.md)

<a name="license"></a>

## Licence

[Apache-2.0](LICENSE) · [Vérifications de CI](https://github.com/soulsteads/soulsteads-agent-workboard/actions/workflows/ci.yml)

Fait partie de [Soulsteads](https://github.com/soulsteads), infrastructure pour équipes d’agents — découvrez la [gamme complète](https://github.com/soulsteads/soulsteads#what-you-can-do).

<!-- Soulsteads project concept and direction: Scott Glover (scottgl@gmail.com). -->
