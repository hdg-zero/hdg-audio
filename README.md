<div align="center">

<img src="data/hdg-audio.svg" alt="Icône de hdg-audio" width="96">

# hdg-audio

**Le son de votre session, réglé en fenêtre ou en ligne de commande : une alternative à `pavucontrol` pour PipeWire et WirePlumber, sur Arch Linux.**

[![CI](https://github.com/hdg-zero/hdg-audio/actions/workflows/ci.yml/badge.svg)](https://github.com/hdg-zero/hdg-audio/actions/workflows/ci.yml)
[![Arch Linux](https://img.shields.io/badge/Arch_Linux-testé-8297a6?style=flat-square&logo=archlinux&logoColor=white)](https://archlinux.org)
[![Rust](https://img.shields.io/badge/Rust-1.89%2B-8297a6?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org)
[![Licence MIT](https://img.shields.io/badge/licence-MIT-8297a6?style=flat-square)](LICENSE)

<img src="docs/img/melangeur.webp" width="100%" alt="Mélangeur : sortie, applications, enregistrements et micro, avec leur niveau en direct">

<img src="docs/img/detail.webp" width="49%" alt="Détail d'une sortie : balance, canaux, port et profil"> <img src="docs/img/bluetooth.webp" width="49%" alt="Profils et codecs d'un casque Bluetooth">

**[Documentation interactive](https://hdg-zero.github.io/hdg-audio/)** · [Utilisation](docs/utilisation.md) · [Architecture](docs/architecture.md) · [Limites](docs/limites.md) · [Contribuer](CONTRIBUTING.md)

</div>

## Ce que fait hdg-audio

- **Volumes** de chaque application, sortie et entrée, avec le niveau sonore en direct.
- **Destinations** : sortie et micro par défaut, déplacement d'une application d'une sortie à l'autre.
- **Matériel** : port (haut-parleurs, casque, HDMI), profil d'une carte, profil et codec d'un casque Bluetooth.
- **Balance et canaux**, sur la page de détail.
- **Ligne de commande** complète, avec une sortie JSON.
- **Diagnostic** : `hdg-audio doctor` dit ce qui empêche le son de fonctionner et donne la commande qui corrige.

Trois règles guident le reste :

1. **WirePlumber décide et mémorise.** hdg-audio n'a ni fichier de réglages, ni service. Ce qui est choisi ici est ce que `wpctl` montre, et revient au démarrage suivant.
2. **Un volume ne saute jamais vers le haut.** Une baisse est immédiate, une hausse progresse de 2 points toutes les 20 ms au plus.
3. **Fenêtre fermée, rien ne tourne.** Fenêtre ouverte, seuls les niveaux affichés sont lus.

## Installer

```sh
curl -LO https://github.com/hdg-zero/hdg-audio/releases/latest/download/hdg-audio-x86_64.pkg.tar.zst
sudo pacman -U hdg-audio-x86_64.pkg.tar.zst
```

Le paquet contient le programme, la fenêtre, l'entrée de menu, les pages de manuel et les complétions. Quickshell et les polices sont installés avec lui. La même commande installe les versions suivantes.

<details>
<summary>Vérifier l'origine du paquet, ou le compiler</summary>

Chaque fichier publié a une attestation qui le relie au commit et au flux qui l'ont produit :

```sh
gh attestation verify hdg-audio-x86_64.pkg.tar.zst --repo hdg-zero/hdg-audio
```

Pour compiler le paquet : `makepkg -si` dans le dossier `packaging`.

</details>

## Démarrer

```sh
hdg-audio ui                      # fenêtre
hdg-audio ui --toggle             # l'ouvre ou la ferme, pour un raccourci clavier
hdg-audio                         # résumé dans le terminal
hdg-audio volume sortie +5        # garde la balance, contrairement à wpctl
hdg-audio move firefox casque     # déplace une application
hdg-audio doctor                  # pourquoi n'y a-t-il pas de son ?
```

| Touche | Action | Touche | Action |
|:---:|:---|:---:|:---|
| <kbd>↑</kbd> <kbd>↓</kbd> | Changer de ligne | <kbd>⏎</kbd> | Ouvrir le détail |
| <kbd>←</kbd> <kbd>→</kbd> | Volume, par 5 (<kbd>Maj</kbd> : par 1) | <kbd>D</kbd> | Destination, ou choix par défaut |
| <kbd>Espace</kbd> | Couper ou rétablir le son | <kbd>M</kbd> | Couper la sortie par défaut |
| <kbd>1</kbd> à <kbd>4</kbd> | Changer de vue | <kbd>Échap</kbd> | Revenir, puis fermer |

## Fonctionnement

```mermaid
flowchart LR
  F[Fenêtre QML] <-- "JSON, tant qu'elle est ouverte" --> P[hdg-audio bridge]
  T[Terminal] --> C[hdg-audio]
  P & C <-- protocole natif --> PW[(PipeWire)]
  WP[(WirePlumber)] <-- applique et mémorise --> PW
```

Le lien avec PipeWire occupe 2,7 Mo de mémoire, 6,3 Mo quand quatre niveaux sont affichés, et 0,3 % d'un cœur. Au repos il ne réveille pas le processeur. Une commande répond en 6 ms.

<sub>Mesures dans une machine virtuelle avec PipeWire 1.6.12, sans compter Quickshell, qui affiche la fenêtre.</sub>

Les choix techniques et les schémas détaillés sont dans [docs/architecture.md](docs/architecture.md). Ce qui a été vérifié, et ce qui ne l'a pas encore été sur du vrai matériel, est dans [docs/limites.md](docs/limites.md).

## Licence

[MIT](LICENSE)
