# Utilisation

## Fenêtre

`hdg-audio ui` l'ouvre ou la ramène au premier plan. `hdg-audio ui --toggle` la ferme si elle est ouverte. Sa classe est `hdg-audio`. Sous Hyprland :

```lua
hl.bind("SUPER + A", hl.dsp.exec_cmd("hdg-audio ui --toggle"))
```

| Vue | Contenu |
| --- | --- |
| **1 · Mélangeur** | Sortie par défaut, applications, enregistrements, micro par défaut |
| **2 · Sorties** | Toutes les sorties, et le choix de celle par défaut |
| **3 · Entrées** | Tous les micros, et le choix de celui par défaut |
| **4 · Cartes** | Cartes son et casques Bluetooth, avec leur profil |

Un clic sur le nom ouvre le détail : balance, canaux, destination, port et profil. Un clic sur le pictogramme coupe le son.

Le repère sur la piste marque 100 %. Au-delà, le son est amplifié et peut saturer. Le trait vert montre le niveau sonore : un trait par canal en stéréo. Au-delà de deux canaux, le second montre le plus fort des autres.

### Clavier

| Touche | Action |
| --- | --- |
| `↑` `↓` `Début` `Fin` | Changer de ligne |
| `←` `→` ou `−` `+` | Changer la valeur de 5 points, de 1 avec `Maj` |
| `Espace` | Couper ou rétablir le son de la ligne |
| `M` | Couper ou rétablir la sortie par défaut, ou l'objet ouvert |
| `D` | Choisir la destination d'une application, ou prendre ce périphérique par défaut |
| `Entrée` | Ouvrir le détail, activer un bouton |
| `1` à `4` | Changer de vue, sur un clavier QWERTY comme AZERTY |
| `Retour arrière` | Quitter le détail |
| `Échap` | Quitter le détail, puis fermer |
| `Ctrl+W` `Ctrl+Q` | Fermer |

## Ligne de commande

Une **cible** est `sortie` ou `micro` (ceux par défaut), un identifiant de `hdg-audio list`, un nom, ou une partie d'un nom. Un nom d'application désigne tous ses flux. Un nom qui convient à plusieurs objets est refusé, avec la liste des candidats.

| Commande | Effet |
| --- | --- |
| `hdg-audio` | Résumé |
| `hdg-audio list` | Tous les objets, avec leur identifiant |
| `hdg-audio show CIBLE` | Détails |
| `hdg-audio volume CIBLE [50\|+5\|-5]` | Montre ou change le volume |
| `hdg-audio mute CIBLE [on\|off\|toggle]` | Coupe ou rétablit le son |
| `hdg-audio balance CIBLE [-100..100]` | Montre ou change la balance |
| `hdg-audio channels CIBLE [FL=40 FR=60]` | Montre ou change le volume de chaque canal |
| `hdg-audio default CIBLE` | Choisit la sortie ou le micro par défaut |
| `hdg-audio move APPLICATION SORTIE` | Déplace une application. `default` lui fait suivre le choix par défaut |
| `hdg-audio port CIBLE [PORT]` | Montre ou choisit le port |
| `hdg-audio profile CARTE [PROFIL]` | Montre ou choisit le profil, ou le codec Bluetooth |
| `hdg-audio level [CIBLE] [--seconds N]` | Niveau sonore en direct |
| `hdg-audio doctor` | Diagnostic |

Une commande rend la main quand PipeWire a confirmé son effet. Elle sort avec 0 en cas de succès, 1 en cas d'échec et 2 pour une syntaxe refusée. `doctor` sort avec 1 s'il trouve une erreur.

### JSON

`--json` fonctionne avec toutes les commandes. Une action rend la liste des objets touchés, dans leur nouvel état.

```sh
hdg-audio --json | jq '.output.volume'
hdg-audio list --json | jq -r '.apps[] | "\(.label) : \(.volume) %"'
hdg-audio doctor --json | jq -r '.[] | select(.verdict != "ok") | .fix'
```

| Champ | Sens |
| --- | --- |
| `id` | Identifiant de PipeWire, celui de `wpctl`. Réutilisé après une disparition |
| `serial` | Numéro jamais réutilisé tant que PipeWire tourne |
| `name` | Nom technique, stable d'une session à l'autre |
| `volume` | Pourcentage du canal le plus fort, de 0 à 150. `null` si l'objet n'en a pas |
| `balance` | De −100 à 100. `null` sans canal gauche et droit |
| `device` | `serial` du périphérique auquel l'application est reliée |
| `follows_default` | Faux si l'application a été placée sur un périphérique précis |
| `available` | Faux si rien n'est branché sur ce port ou ce profil |

### Touches de volume du clavier

`wpctl set-volume` donne le même volume à tous les canaux et efface la balance. `hdg-audio volume` la garde :

```lua
hl.bind("XF86AudioRaiseVolume", hl.dsp.exec_cmd("hdg-audio volume sortie +5"), { repeating = true, locked = true })
hl.bind("XF86AudioLowerVolume", hl.dsp.exec_cmd("hdg-audio volume sortie -5"), { repeating = true, locked = true })
hl.bind("XF86AudioMute", hl.dsp.exec_cmd("hdg-audio mute sortie"), { locked = true })
```

## Casque Bluetooth

Les profils portent les mêmes noms que dans [hdg-bluetooth](https://github.com/hdg-zero/hdg-bluetooth) : « Haute fidélité · LDAC », « Appel avec micro · mSBC ». Le micro n'existe qu'avec un profil d'appel.

```sh
hdg-audio profile "Mon casque"                    # profils proposés
hdg-audio profile "Mon casque" a2dp-sink-ldac     # haute fidélité, codec LDAC
```

## Pas de son ?

`hdg-audio doctor` vérifie, dans l'ordre où une panne se propage :

```mermaid
flowchart LR
  A[PipeWire] --> B[WirePlumber] --> C[PulseAudio] --> D[Cartes] --> E[Sortie] --> F[Applications] --> G[Signal]
  E -.- H[Micro]
```

| Vérification | Pannes reconnues |
| --- | --- |
| PipeWire, WirePlumber | Service arrêté |
| PulseAudio | `pipewire-pulse` absent, ou vrai serveur PulseAudio encore en marche |
| Cartes | Aucune carte vue par le noyau, carte vue par le noyau mais pas par PipeWire, session sans droit d'accès |
| Sortie, Micro | Aucun, profil désactivé, son coupé, volume à 0, port sans rien de branché |
| Applications | Son coupé, volume à 0, reliée à rien, placée sur une sortie muette |
| Signal | Une application joue, mais seul du silence arrive |
