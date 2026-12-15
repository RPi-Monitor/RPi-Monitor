# Architecture cible — portage Rust de RPi-Monitor

> Proposition à valider avant développement.

## 1. Objectif

RPi-Monitor est réécrit en Rust sous forme d'un **monolithe modulaire** pour
Linux embarqué, avec conservation du comportement observable de la version
actuelle. Le Core orchestre et collecte ; les fonctionnalités sont des plugins
natifs `.so` chargés dynamiquement au démarrage du daemon.

## 2. Principes d'architecture

Ces règles guident directement le développement :

| # | Principe | Application concrète |
| --- | --- | --- |
| P1 | **Le Core ne fait que l'orchestration et la collecte** | Config, ordonnancement, collecte, expressions, registre d'état en mémoire, hôte de plugins. Aucune logique RRD, alerte, web, SNMP ou socket NDJSON dans le Core. |
| P2 | **Une seule collecte, un seul lot par cycle** | Les sources indépendantes tournent en parallèle avec timeout, puis les résultats sont remis dans l'ordre de la configuration et publiés une fois par cycle sous `DataCollected(Arc<CycleBatch>)`. |
| P3 | **Les événements ne sont pas l'état** | Le bus notifie (`DataCollected`, `AlertRaised`). Les données courantes se lisent dans le dernier snapshot/registre en lecture seule ; l'historique se demande directement à `rrd.so` par requête bus (`oneshot`). |
| P4 | **Communication par le bus, jamais par appel direct** | Une requête typée + réponse `oneshot` circule sur le bus directement entre plugins (ex. `web.so` → `status.so`/`rrd.so`), **sans passer par le Core**. Le Core ne route pas les requêtes métier et reste seul à écrire le registre. |
| P5 | **Plugins natifs chargés au démarrage** | Bibliothèques `.so` découvertes dans un répertoire protégé, ABI C versionnée, chargées et initialisées au démarrage. Pas de rechargement à chaud : toute modification de plugin ou de config passe par un redémarrage. |
| P6 | **Un seul runtime, un seul processus pour les plugins** | Runtime Tokio `current_thread` possédé par le Core, une tâche Core par plugin. Exception cadrée : `web.so` possède son thread HTTP dédié (`:8888`) et `snmp.so` son thread serveur socket Unix NDJSON, tous deux arrêtés au shutdown. Pas de runtime Tokio dans un plugin ; callbacks courts et non bloquants, travail bloquant exécuté par le Core. |
| P7 | **Frontières process uniquement quand elles sont justifiées** | `web.so` et `snmp.so` sont in-process et parlent aux autres plugins par le bus/Host API. Seul le shim `pass_persist` `rpimonitord-snmp` est externe (lancé par `snmpd`) : il est client du socket Unix NDJSON servi par `snmp.so`. |
| P8 | **Une seule configuration** | Les fichiers `*.conf` existants, sans migration. Chaque plugin possède son namespace (`web.*`, etc.) ; les clés par métrique (`rrd`, `min`, `max`) sont transmises comme attributs opaques. |
| P9 | **Pertes et redémarrages maîtrisés** | Canal borné : un retard RRD écrit `U` pour les intervalles manqués sans rattrapage. Les alertes ne publient que sur changement d'état. Un plugin qui démarre lit le registre courant. |
| P10 | **Compatibilité observable** | Le contrat est la suite noir boîte `tests/rust-e2e` et un corpus d'or Perl. Les expressions `postprocess` non supportées échouent bruyamment au chargement. |
| P11 | **Plugins de confiance uniquement** | Répertoire root non inscriptible par les autres, ABI majeure vérifiée, échec de chargement journalisé (plugin ignoré sauf s'il est requis). Un crash de plugin fait tomber le processus : coût accepté. |
| P12 | **Chemin critique de collecte isolé** | La tâche de collecte ne fait que collecter → mettre à jour le snapshot → publier. Aucune I/O HTTP/RRD, sérialisation JSON ni attente de plugin dedans. La publication est non bloquante ; callbacks et serveurs tournent dans leurs tâches/threads séparés. |

## 3. Vue d'ensemble

![Architecture cible](images/architecture.svg)

### Rôles des composants

| Composant | Responsabilités |
| --- | --- |
| `Core` | Parse la config, ordonnance et collecte, tient le registre/snapshot d'état (source de vérité, lecture seule exposée), charge les plugins, fournit le bus et l'API hôte (thread-safe), gère signaux/PID/respawn. Il ne traite jamais les requêtes HTTP/SNMP. |
| `Bus Tokio` | Diffuse les événements en lots et transporte les requêtes/réponses typées entre plugins. |
| `rrd.so` | Crée et met à jour les fichiers RRD via `rrrdb` ; sert l'historique via des requêtes bus directes. |
| `alerts.so` | Évalue les règles, tient la machine à états, émet `AlertRaised`. |
| `status.so` | Rendu JSON en lecture seule : lit le snapshot/registre via Host API et construit `static`, `dynamic`, `all`, `menu`, ... ; répond aux requêtes JSON du bus et écrit les fichiers en `--noserver`. |
| `web.so` | Serveur HTTP de l'application : thread dédié dans le processus principal, écoute sur le port 8888, sert fichiers statiques et endpoints JSON/RRD ; parle au bus/Host API. |
| `snmp.so` | Plugin in-process : logique MIB/arbre OID + serveur socket Unix NDJSON dans un thread dédié ; lit le snapshot via Host API et interroge `rrd.so` par le bus si besoin. |
| `rpimonitord-snmp` | Shim `pass_persist` lancé par `snmpd` ; client NDJSON du socket Unix de `snmp.so` (seule frontière process). |

Le **registre d'état** du Core et **`status.so`** ne sont pas des doublons : le
registre est l'unique état courant en mémoire (valeurs, statut, horodatage),
utilisé par la collecte, les alertes, RRD et l'API hôte ; `status.so` ne fait
que mettre en forme ces données en documents JSON compatibles et écrire les
fichiers en `--noserver`. Sans `status.so`, la collecte, RRD et les alertes
continuent de fonctionner ; seul l'export JSON est indisponible.

## 4. Flux de fonctionnement

### Démarrage du daemon

```text
1. Parse CLI et configuration (+ includes, défauts, UID/GID)
2. Scanne le répertoire protégé des plugins, vérifie l'ABI
3. Initialise les plugins configurés : init(config), tâche Core, abonnement bus
4. Démarre les serveurs des plugins : web.so (thread HTTP :8888), snmp.so (thread socket Unix NDJSON)
5. Démarre la boucle de collecte et le scheduler
```

### Cycle de collecte

```text
tick
  └─ collecte parallèle des sources (timeout par source)
       └─ regex + postprocess
            └─ mise à jour atomique du registre
                 └─ publish DataCollected(Arc<CycleBatch>)
                      ├─ rrd.so    : écrit valeurs / U
                      ├─ alerts.so : évalue les règles, émet AlertRaised si changement
                      ├─ status.so : régénère les JSON
                      └─ web/snmp  : prêts à servir registre et historique
```

### Requête web

```text
navigateur
  → HTTP :8888 → web.so (thread dédié, dans rpimonitord)
      ├─ fichier statique / RRD → lecture directe du datastore (empty.rrd fallback)
      ├─ /dynamic.json → requête bus directe → status.so (snapshot via Host API)
      └─ /stat/cpu.rrd → fichier RRD du datastore, sans passer par le Core
      ← réponse → web.so → navigateur
   Le Core n'est jamais dans le chemin d'une requête HTTP.
```

### Requête SNMP

```text
snmpd → rpimonitord-snmp (shim externe pass_persist)
  → NDJSON socket Unix → snmp.so (thread serveur dans rpimonitord)
  → Host API (snapshot) + bus direct (rrd.so) + logique MIB/OID
  → réponse NDJSON → PING / GET / NEXT
```

### Arrêt

```text
signal → arrêt de la collecte → arrêt des threads serveurs web.so et snmp.so
       → arrêt des tâches plugins (timeout) → shutdown des plugins → libération des .so
```

## 5. Contrat des plugins

### Cycle de vie

Un plugin est chargé uniquement au démarrage, s'il est configuré ou activé
explicitement. Un `.so` présent mais non configuré n'est pas lancé. Un échec de
chargement ou d'initialisation est journalisé et le plugin est ignoré, sauf s'il
est déclaré requis.

### ABI C versionnée

- Version majeure vérifiée au chargement, rejet sinon.
- Types de taille fixe, chaînes UTF-8 avec longueur explicite, mémoire libérée
  par le côté qui l'a allouée.
- Aucun type Rust, canal Tokio, future ou `Box` Rust ne traverse la frontière.
- Aucune panique ne traverse la frontière (`catch_unwind` + codes de statut).
- Fonctions exportées : métadonnées/version, `init(host_api, config)`,
  `on_event`, `on_request`, `shutdown`.
- Callbacks courts et séquentiels sur la tâche du plugin ; travail bloquant et
  commandes système exécutés par le Core.
- `web.so` et `snmp.so` possèdent un thread dédié pour leur serveur (HTTP ou
  socket Unix) : ils appellent la Host API thread-safe, ne créent pas de
  runtime Tokio et joignent leur thread au shutdown.

### API hôte

Le Core fournit uniquement : logs, lecture en lecture seule du dernier
snapshot/registre, publication d'événements, accès aux canaux du bus pour les
requêtes/réponses entre plugins, et demande de travaux asynchrones (commandes
d'alerte, etc.). Les appels sont thread-safe pour les threads serveurs de
`web.so` et `snmp.so`. Le Core ne relaie aucune requête métier ; les mutations
d'état passent par lui, seul propriétaire du registre.

## 6. Compatibilité et contraintes connues

À préserver : syntaxe et ordre des clés de configuration, CLI et codes de sortie,
aide, `-s` au format `Data::Dumper`, endpoints HTTP/JSON (ordre des clés avec
`serde_json` et `preserve_order`), schéma RRD (5 RRA, `GAUGE`, `COUNTER`,
`DERIVE`, heartbeat 600, `U`), alertes, MIB/OIDs, `pass_persist`, signaux et
PID file.

Points à traiter pendant le développement :

- `rrrdb` v1 ne gère pas encore `COUNTER` ; l'ajouter et le tester en
  différentiel avec `rrdtool`.
- Les expressions `postprocess` Perl arbitraires ne seront pas toutes
  supportées : définir le sous-ensemble livré et échouer au chargement avec
  fichier et ligne pour le reste.
- Vérifier musl/anciennes glibc avant de figer l'ABI ; trancher la politique de
  licence des plugins tiers (processus GPLv3).
- `web.so` tournant dans le processus principal, il hérite des privilèges du
  daemon : la baisse UID/GID du serveur HTTP de la version Perl n'est plus
  isolée. Si cette isolation reste obligatoire, il faut au contraire un
  processus HTTP séparé relié par un pont socket.
- `snmp.so` crée et nettoie le socket Unix dans un répertoire protégé, supprime
  un socket résiduel au démarrage et restreint les permissions au seul shim.

## 7. Organisation du code

```text
rpimonitord/
├── Cargo.toml
├── crates/
│   ├── plugin-api/           ABI C, types partagés, Host API
│   ├── core/                 config, collecte, expressions, état, bus, hôte
│   ├── snmp-protocol/        types NDJSON partagés snmp.so ↔ shim
│   └── plugins/
│       ├── rrd/              pilote rrrdb
│       ├── alerts/           machine à états
│       ├── status/           documents JSON
│       ├── web/              serveur HTTP (thread, port 8888)
│       └── snmp/             MIB/OID + serveur socket Unix NDJSON (thread)
├── bin/
│   ├── rpimonitord.rs        daemon, CLI, signaux, respawn
│   └── rpimonitord-snmp.rs   shim pass_persist (client NDJSON)
└── rrrdb/                    dépendance locale
```

## 8. Phasage

1. Squelette : workspace, CLI, parseur de configuration ordonné, `-s`, `-h`, `-V`.
2. Core : collecte parallèle, expressions, registre, scheduler (LCM), bus.
3. Hôte de plugins : ABI C, chargement au démarrage, shutdown, tests de chargement.
4. Plugins `status`/JSON et `rrd` (avec `rrrdb` et `COUNTER`).
5. Serveur socket Unix NDJSON dans `snmp.so` + shim `pass_persist`.
6. Plugin `alerts`.
7. Orchestrateur : daemonize, PID file, signaux, respawn, UID/GID.
8. Mode interactif `-i` en dernier.

Chaque phase se valide par la suite e2e complète.
