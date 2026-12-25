# Architecture

Un programme et une fenêtre, dans un seul paquet. Aucun service.

| Élément | Rôle | Vie |
| --- | --- | --- |
| `hdg-audio` | Ligne de commande et diagnostic | Le temps d'une commande |
| `hdg-audio bridge` | Relie la fenêtre à PipeWire | Celle de la fenêtre |
| Fenêtre (`ui/`) | Quickshell, simple vue de l'état envoyé par le pont | À la demande |
| WirePlumber | Applique et mémorise les choix | Déjà là : hdg-audio ne le remplace pas |

## Choix techniques

| Choix | Raison | Écarté |
| --- | --- | --- |
| Protocole natif de PipeWire (`libpipewire`) | Donne tout ce que le projet demande : routes, profils, métadonnées, niveaux par flux. Aucun processus à lancer, et un changement est annoncé, jamais attendu par scrutation | API PulseAudio, comme pavucontrol : passe par `pipewire-pulse`, une couche de plus qui peut manquer. Lancer `wpctl` ou `pactl` : lent, et leur sortie n'est pas une interface stable |
| Rust | Le langage de hdg-nm et hdg-bluetooth. Un périphérique peut disparaître entre deux lignes : l'oubli d'un cas est une erreur de compilation. Le code du projet n'a aucun `unsafe` | C++ et libwireplumber : la bibliothèque sert à écrire un gestionnaire de session, pas un client |
| Boucle de PipeWire, sans tokio | Une seule source d'événements, un seul fil : pas de verrou, et un exécutable de 1,2 Mo | Deux boucles à faire cohabiter |
| Quickshell | Déjà présent avec hdg-hyprland, même thème et mêmes composants que hdg-nm, rendu Wayland natif | GTK 4 : seconde charte graphique |
| Un pont par lignes JSON, pas `Quickshell.Services.Pipewire` | Une seule implémentation pour la fenêtre et le terminal, donc une seule à éprouver. Le module de Quickshell n'offre ni ports, ni profils | Logique écrite en QML, difficile à tester |
| WirePlumber pour la mémoire | Un second système de réglages finirait par contredire le premier | Fichier de configuration propre |

## Vue d'ensemble

```mermaid
flowchart TB
  subgraph fenetre["Fenêtre, à la demande"]
    qml["ui/ · pages et composants"] <--> service["services/Bridge.qml"]
  end
  subgraph programme["hdg-audio"]
    bridge["gui/bridge · demandes et états"]
    cli["cli · commandes"]
    doctor["doctor · diagnostic"]
    mixer["pw · Mixer"]
    volume["volume · balance, hausses"]
    world["pw/world · objets connus"]
    meter["pw/meter · niveaux"]
    bridge & cli & doctor --> mixer
    mixer --- volume & world & meter
  end
  service <-->|"une ligne JSON par message"| bridge
  mixer <-->|"nœuds, cartes, métadonnées"| pw[("PipeWire")]
  meter <-.->|"maxima, 30 fois par seconde"| pw
  wp[("WirePlumber")] <--> pw
```

| Module | Ce qu'il sait | Entrées-sorties |
| --- | --- | --- |
| `model` | L'état publié : sorties, entrées, applications, cartes | Aucune |
| `volume` | Échelle, balance, hausse progressive | Aucune |
| `label` | Noms lisibles des objets, canaux et profils | Aucune |
| `pw/world` | Traduit les objets de PipeWire en `model` | Aucune |
| `pw/pod` | Lit et écrit les paramètres de PipeWire | Aucune |
| `pw`, `pw/meter` | Connexion, demandes, niveaux | PipeWire |

## Qui mémorise quoi

Chaque choix emprunte le chemin que WirePlumber surveille déjà.

| Choix | Chemin | Retenu par WirePlumber |
| --- | --- | --- |
| Volume ou silence d'une sortie de carte | Paramètre `Route` de la carte, avec `save` | Par port : le casque et les haut-parleurs ont chacun le leur |
| Volume d'un périphérique sans carte, ou d'une application | Paramètre `Props` du nœud | Par nom de périphérique ou d'application |
| Port | `Route` avec `save`, sans volume | Celui du nouveau port revient avec lui |
| Profil et codec | `Profile` avec `save` | Par carte |
| Sortie et micro par défaut | Métadonnée `default.configured.audio.sink` ou `.source` | Oui |
| Destination d'une application | Métadonnée `target.object` du flux, `-1` pour suivre le choix par défaut | Par application |

## Une hausse de volume

```mermaid
sequenceDiagram
  actor U as Utilisateur
  participant F as Fenêtre
  participant H as hdg-audio
  participant P as PipeWire
  U->>F: lâche le curseur à 90 %
  F->>H: {"method":"volume","serial":79,"to":90}
  loop jusqu'à 90 %
    H->>P: +2 points au plus
    P-->>H: volume appliqué
    Note over H: 20 ms au moins entre deux pas
  end
  U->>P: touche « volume − » du clavier
  P-->>H: volume inattendu
  Note over H: quelqu'un d'autre a pris la main : hausse abandonnée
```

- Le pas suivant attend l'écho du précédent : une baisse demandée ailleurs est vue avant de continuer à monter. Si un pas parti juste avant l'écrase, elle est rétablie.
- Une hausse vise un objet, un port et un nombre de canaux précis. Si l'un d'eux change, elle s'arrête. Après une coupure, elle ne reprend pas : le volume du périphérique qui revient est celui que WirePlumber a retenu.
- L'échelle est celle de `wpctl` : le cube du volume perçu. Le maximum est de 150 %.
- À volume nul, une balance est conservée par des volumes inaudibles (−180 dB) au lieu de zéros.

## Pannes

```mermaid
stateDiagram-v2
  [*] --> Connecté
  Connecté --> Déconnecté: PipeWire s'arrête
  Déconnecté --> Connecté: nouvel essai, chaque seconde
  Connecté --> SansGestionnaire: WirePlumber s'arrête
  SansGestionnaire --> Connecté: WirePlumber revient
  note right of Déconnecté
    État vidé, demandes en cours abandonnées.
    La fenêtre montre la commande qui répare.
  end note
```

- **Un identifiant est réutilisé, un numéro de série jamais.** Les demandes désignent l'objet par son numéro de série : un clic ne peut pas toucher le périphérique qui vient de prendre la place d'un autre.
- **Une liste ne change que complète.** Les réponses de PipeWire sont gardées de côté jusqu'à la fin de l'énumération, puis remplacent l'ancienne d'un coup. Une réponse vide est redemandée.
- **Une mesure perdue ne se rabat pas** sur une autre sortie (`node.dont-fallback`).

## Niveaux sonores

PipeWire calcule les maxima (`resample.peaks`) : trente valeurs par seconde et par canal arrivent au pont, jamais le son.

- La page affichée donne la liste des objets à mesurer. Les autres n'ont pas de mesure ouverte.
- Une fenêtre sur un autre bureau ne reçoit plus d'images du compositeur. Au bout d'une seconde sans image, plus rien n'est lu.
- Mesurer une sortie ne la réveille pas (`node.passive`). Un micro affiché, lui, est ouvert : c'est le seul moyen de voir qu'il capte.
- Les mesures sont marquées `stream.monitor` : WirePlumber ne fait pas basculer un casque Bluetooth en mode appel, et les autres mélangeurs les cachent.

## Protocole du pont

Une ligne JSON par message. Le pont s'arrête quand son entrée se ferme, après avoir mené à son terme la hausse en cours.

| Sens | Message | Contenu |
| --- | --- | --- |
| Pont vers fenêtre | `state` | État complet, à chaque changement, 33 fois par seconde au plus |
| | `levels` | Niveaux des objets affichés, seulement s'ils changent |
| | `notice` | Raison d'un refus |
| Fenêtre vers pont | `volume`, `step`, `balance`, `channel`, `mute` | Réglage d'un objet, par numéro de série |
| | `default`, `move`, `port`, `profile` | Choix |
| | `watch` | Objets dont le niveau est affiché |

La fenêtre ne décide de rien : elle montre l'état reçu. Le curseur garde la valeur demandée jusqu'à ce qu'elle prenne effet.

## Sécurité

- hdg-audio n'a aucun privilège : il voit et change ce que PipeWire accorde à la session.
- Les noms d'applications et d'appareils viennent de l'extérieur. Les caractères de contrôle et les marques de sens de lecture en sont retirés, et la fenêtre les affiche sans balisage.
- Les commandes proposées par `doctor` désignent les objets par leur identifiant, jamais par un nom : rien d'extérieur n'arrive dans une ligne à copier dans un terminal.
- Le code du projet est compilé avec `unsafe_code = "forbid"`.
