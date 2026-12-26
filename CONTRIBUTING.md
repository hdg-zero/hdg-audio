# Contribuer

## Mise en place

Sur Arch :

```sh
sudo pacman -S --needed clang dbus gcc pipewire pipewire-audio pipewire-pulse pkgconf procps-ng python-pytest rust wireplumber
# Pour la fenêtre
sudo pacman -S --needed grim qt6-declarative qt6-wayland quickshell sway wayland wlr-protocols wtype
```

```sh
cargo run -- list
HDG_AUDIO_UI=ui cargo run -- ui      # fenêtre ; se recharge à chaque sauvegarde du QML
cargo test                           # règles, sans PipeWire
cargo clippy --all-targets
scripts/essais.sh                    # vrai PipeWire, environ 20 secondes
scripts/essais.sh ui                 # fenêtre, captures dans target/captures
scripts/essais.sh -k balance         # une partie seulement
scripts/qmllint.sh                   # contrôle statique du QML
```

## Essais

Chaque essai a sa propre session : un dossier temporaire, un bus D-Bus, un PipeWire et un WirePlumber. Rien ne touche au son de la machine, et une carte son est inutile.

| Fichier | Rôle |
| --- | --- |
| `tests/e2e/lab.py` | Démarre la session, branche des périphériques, lance des applications |
| `tests/e2e/carte.c` | Carte interne ou casque Bluetooth simulé. Note chaque volume reçu, ce qui prouve qu'une hausse est progressive |
| `tests/e2e/test_*.py` | Volumes, choix, robustesse, niveaux, diagnostic |
| `tests/ui/` | La fenêtre dans sway sans écran, avec un clavier et une souris virtuels |

## Règles

- `model`, `volume`, `label`, `pw/pod` et `pw/world` ne font aucune entrée-sortie.
- Une règle s'écrit en Rust, jamais dans le QML : la ligne de commande en profite et elle se teste sans écran.
- Rien n'est mémorisé par hdg-audio. Un nouveau réglage passe par ce que WirePlumber retient, ou n'entre pas dans le projet.
- `ui/theme/Theme.qml` et les composants communs suivent ceux de hdg-nm. `data/hdg-audio.svg` sert au menu et au README ; `ui/components/Logo.qml` en reprend le dessin.
- Un défaut corrigé s'accompagne d'un essai qui l'aurait détecté.
- Interface, commentaires et documentation sont en français.
- Messages de commit au format [Conventional Commits](https://www.conventionalcommits.org/fr/) ; un changement visible par l'utilisateur est noté dans [CHANGELOG.md](CHANGELOG.md).
- Aucune donnée réelle dans les essais et les captures : ni adresse Bluetooth, ni nom de machine.

Les captures de `docs/img` viennent de `scripts/essais.sh ui`, converties avec `cwebp -q 88`.

## CI

| Flux | Déclenchement | Contenu |
|:---|:---|:---|
| `ci.yml` | PR et `main`, si le programme change | Format, clippy, tests, essais sur un vrai PipeWire |
| `fenetre.yml` | PR et `main`, si la fenêtre change | qmllint, entrée de menu, essais de la fenêtre |
| `paquet.yml` | PR et `main`, si `packaging` change | Construction et installation du paquet |
| `pages.yml` | `main`, si `docs` change | Publication de la documentation |
| `release.yml` | étiquette `v*` | Paquet Arch, sommes de contrôle, attestations |

Un nouveau commit annule l'exécution précédente de la même branche. Seule `main` écrit dans le cache, partagé par les PR. Tout tourne dans un conteneur Arch, avec les versions que les utilisateurs ont.

## Publier une version

1. Mettre à jour `version` dans `Cargo.toml` et `pkgver` dans `packaging/PKGBUILD`, puis dater la section du CHANGELOG. Le flux refuse une étiquette qui ne correspond pas aux trois.
2. Essayer le paquet : `packaging/build.sh dist` le construit et l'installe dans un conteneur Arch, à partir du dernier commit.
3. Fusionner, attendre que `paquet.yml` soit vert, puis étiqueter `main` : `git tag v0.1.0 && git push origin v0.1.0`.
