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
| P1 | **Le Core ne fait que l'orchestration et la collecte** | Config, ordonnancement, collecte, expressions, registre d'état, hôte de plugins. Aucune logique RRD, alerte, web ou SNMP dans le Core. |
| P2 | **Une seule collecte, un seul lot par cycle** | Les sources indépendantes tournent en parallèle avec timeout, puis les résultats sont remis dans l'ordre de la configuration et publiés une fois par cycle sous `DataCollected(Arc<CycleBatch>)`. |
| P3 | **Les événements ne sont pas l'état** | Le bus notifie (`DataCollected`, `AlertRaised`). Les données courantes se lisent dans le registre du Core ; l'historique se demande par `query_history`. |
| P4 | **Les plugins ne s'appellent jamais entre eux** | Le Core publie les événements d'un plugin et route les requêtes transverses vers le plugin concerné. |
| P5 | **Plugins natifs chargés au démarrage** | Bibliothèques `.so` découvertes dans un répertoire protégé, ABI C versionnée, chargées et initialisées au démarrage. Pas de rechargement à chaud : toute modification de plugin ou de config passe par un redémarrage. |
| P6 | **Un seul runtime, un seul processus pour les plugins** | Runtime Tokio `current_thread` possédé par le Core, une tâche Core par plugin. Callbacks courts et non bloquants ; le travail bloquant est exécuté par le Core. Pas de runtime ni de thread par plugin. |
| P7 | **Frontières process uniquement quand elles sont justifiées** | Le serveur HTTP tourne sous l'UID/GID configuré ; l'agent SNMP reste le shim `pass_persist` lancé par `snmpd`. Les deux parlent au Core en NDJSON sur socket Unix. |
| P8 | **Une seule configuration** | Les fichiers `*.conf` existants, sans migration. Chaque plugin possède son namespace (`web.*`, etc.) ; les clés par métrique (`rrd`, `min`, `max`) sont transmises comme attributs opaques. |
| P9 | **Pertes et redémarrages maîtrisés** | Canal borné : un retard RRD écrit `U` pour les intervalles manqués sans rattrapage. Les alertes ne publient que sur changement d'état. Un plugin qui démarre lit le registre courant. |
| P10 | **Compatibilité observable** | Le contrat est la suite noir boîte `tests/rust-e2e` et un corpus d'or Perl. Les expressions `postprocess` non supportées échouent bruyamment au chargement. |
| P11 | **Plugins de confiance uniquement** | Répertoire root non inscriptible par les autres, ABI majeure vérifiée, échec de chargement journalisé (plugin ignoré sauf s'il est requis). Un crash de plugin fait tomber le processus : coût accepté. |

## 3. Vue d'ensemble

```text
  /etc/rpimonitor/*.conf
            │ lus au démarrage
            ▼
┌──────────────────────────── PROCESSUS rpimonitord (root) ─────────────────────────────┐
│                                                                                       │
│  CORE                                                                                 │
│  ┌────────────┬────────────┬───────────────┬──────────────┬──────────────────────┐    │
│  │ Config     │ Scheduler  │ Collector     │ Expressions  │ Registre d'état      │    │
│  │ *.conf     │ delay, LCM │ parallèle +   │ regex +      │ métriques courantes  │    │
│  │ ordre/index│ ticks      │ timeout       │ postprocess  │ dernier statut       │    │
│  └────────────┴────────────┴───────────────┴──────────────┴──────────────────────┘    │
│          │ publie un DataCollected par cycle                    ▲ Host API           │
│          ▼                                                      │ (registre, requêtes)│
│  ┌────────────────────────────── BUS TOKIO ─────────────────────┴──────────────────┐  │
│  │ broadcast : DataCollected, AlertRaised, ...                                     │  │
│  │ requêtes/réponses : query_history, lecture registre                             │  │
│  └───────┬──────────────────┬──────────────────┬──────────────────┬───────────────┘  │
│          ▼                  ▼                  ▼                  ▼                  │
│   ┌────────────┐    ┌────────────┐    ┌──────────────┐    ┌────────────────┐          │
│   │ rrd.so     │    │ alerts.so  │    │ status.so    │    │ web.so         │          │
│   │ stockage   │    │ règles     │    │ JSON / menu  │    │ snmp.so        │          │
│   │ historique │    │ alertes    │    │              │    │ endpoints/OID  │          │
│   └────────────┘    └────────────┘    └──────────────┘    └────────────────┘          │
│   Plugins natifs chargés dynamiquement au démarrage du daemon                         │
│                                                                                       │
│  ┌──────────────────── Ponts socket Unix (NDJSON) ────────────────────────────────┐   │
└──┴─────────────────────────┬────────────────────────────────────────┬──────────────┬──┘
                             ▲                                        ▲
                   requêtes HTTP (JSON, RRD, fichiers)      PING / GET / NEXT (OID)
                             │                                        │
                  ┌──────────┴──────────┐                  ┌──────────┴─────────────┐
                  │ rpimonitord-web     │                  │ rpimonitord-snmp       │
                  │ UID/GID configuré   │                  │ lancé par snmpd        │
                  │ serveur HTTP        │                  │ pass_persist stdin/out │
                  └─────────────────────┘                  └────────────────────────┘
```

### Rôles des composants

| Composant | Responsabilités |
| --- | --- |
| `Core` | Parse la config, ordonnance et collecte, tient le registre, charge les plugins, expose l'API hôte, gère signaux/PID/respawn. |
| `Bus Tokio` | Diffuse les événements en lots et transporte les requêtes/réponses typées. |
| `rrd.so` | Crée et met à jour les fichiers RRD via `rrrdb` ; répond à `query_history`. |
| `alerts.so` | Évalue les règles, tient la machine à états, émet `AlertRaised`. |
| `status.so` | Construit les documents JSON (`static`, `dynamic`, `all`, `menu`, ...). |
| `web.so` / `snmp.so` | Logique des endpoints HTTP et de l'arbre OID/MIB. |
| `rpimonitord-web` | Processus HTTP séparé sous l'UID/GID configuré ; sert les fichiers statiques et relaie les requêtes au Core. |
| `rpimonitord-snmp` | Shim `pass_persist` lancé par `snmpd` ; relaie les opérations SNMP au Core. |

## 4. Flux de fonctionnement

### Démarrage du daemon

```text
1. Parse CLI et configuration (+ includes, défauts, UID/GID)
2. Scanne le répertoire protégé des plugins, vérifie l'ABI
3. Initialise les plugins configurés : init(config), tâche Core, abonnement bus
4. Démarre les ponts (socket web, socket SNMP)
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
  → rpimonitord-web (UID/GID configuré)
      ├─ fichier statique → réponse directe
      └─ JSON / RRD → NDJSON socket Unix → Core
           ├─ /dynamic.json → registre / status.so
           └─ /stat/cpu.rrd → query_history → rrd.so → chemin du fichier
```

### Requête SNMP

```text
snmpd → rpimonitord-snmp (pass_persist)
  → NDJSON socket Unix → Core → snmp.so / registre
  → réponse PING / GET / NEXT
```

### Arrêt

```text
signal → arrêt de la collecte → arrêt des tâches plugins (timeout)
       → shutdown des plugins → fermeture des ponts → libération des .so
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

### API hôte

Le Core fournit uniquement : logs, lecture du registre courant, publication
d'événements, `query_history` et demande de travaux asynchrones. Les mutations
d'état passent par le Core, seul propriétaire du registre.

## 6. Compatibilité et contraintes connues

À préserver : syntaxe et ordre des clés de configuration, CLI et codes de sortie,
aide, `-s` au format `Data::Dumper`, endpoints HTTP/JSON (ordre des clés avec
`serde_json` et `preserve_order`), schéma RRD (5 RRA, `GAUGE`, `COUNTER`,
`DERIVE`, heartbeat 600, `U`), alertes, MIB/OIDs, `pass_persist`, signaux, PID
file et séparation UID/GID du serveur web.

Points à traiter pendant le développement :

- `rrrdb` v1 ne gère pas encore `COUNTER` ; l'ajouter et le tester en
  différentiel avec `rrdtool`.
- Les expressions `postprocess` Perl arbitraires ne seront pas toutes
  supportées : définir le sous-ensemble livré et échouer au chargement avec
  fichier et ligne pour le reste.
- Vérifier musl/anciennes glibc avant de figer l'ABI ; trancher la politique de
  licence des plugins tiers (processus GPLv3).

## 7. Organisation du code

```text
rpimonitord/
├── Cargo.toml
├── crates/
│   ├── plugin-api/           ABI C, types partagés, Host API
│   ├── core/                 config, collecte, expressions, état, bus, hôte
│   ├── bridge/               socket Unix ↔ messages Core (NDJSON)
│   └── plugins/
│       ├── rrd/              pilote rrrdb
│       ├── alerts/           machine à états
│       ├── status/           documents JSON
│       ├── web/              logique HTTP
│       └── snmp/             MIB et arbre OID
├── bin/
│   ├── rpimonitord.rs        daemon, CLI, signaux, respawn
│   └── rpimonitord-snmp.rs   shim pass_persist
└── rrrdb/                    dépendance locale
```

## 8. Phasage

1. Squelette : workspace, CLI, parseur de configuration ordonné, `-s`, `-h`, `-V`.
2. Core : collecte parallèle, expressions, registre, scheduler (LCM), bus.
3. Hôte de plugins : ABI C, chargement au démarrage, shutdown, tests de chargement.
4. Plugins `status`/JSON et `rrd` (avec `rrrdb` et `COUNTER`).
5. Ponts web et SNMP (Unix NDJSON) + shim `pass_persist`.
6. Plugin `alerts`.
7. Orchestrateur : daemonize, PID file, signaux, respawn, UID/GID.
8. Mode interactif `-i` en dernier.

Chaque phase se valide par la suite e2e complète.
