# Limites

## Ce qui a été vérifié, et comment

Les [essais](../CONTRIBUTING.md#essais) font tourner les vrais PipeWire 1.6.12 et WirePlumber 0.5.21. Les périphériques sont virtuels. Une carte interne et un casque Bluetooth sont simulés par `tests/e2e/carte.c`, qui offre à WirePlumber les mêmes objets que les vrais : profils, ports, volumes par port.

| Domaine | Vérifié |
| --- | --- |
| Volumes | Accord avec `wpctl`, balance et canaux, hausse progressive vue par la carte |
| Choix | Défaut, déplacement, port, profil, codec ; retrouvés après un redémarrage de WirePlumber |
| Pannes | Carte retirée pendant une hausse, arrêt de PipeWire et de WirePlumber, applications éphémères, aucun périphérique |
| Niveaux | Exactitude par canal, lecture limitée à ce qui est affiché, sortie laissée endormie |
| Diagnostic | Les commandes `hdg-audio` proposées sont exécutées, et doivent corriger |
| Fenêtre | Clavier, souris, 360 pixels de large, autre bureau, fermeture sans processus restant (compositeur sway sans écran) |

## Ce qui n'a pas été vérifié

**Aucun essai n'a encore eu lieu avec une vraie carte son ni un vrai casque.** En particulier :

- le branchement d'une prise casque ou d'un écran HDMI, et la bascule de port qui suit ;
- le changement de codec d'un casque Bluetooth, qui prend plusieurs secondes et peut être refusé ;
- le volume d'un casque réglé depuis ses propres boutons pendant une hausse ;
- une carte dont le pilote arrondit fortement les volumes ;
- le niveau d'un micro réel, et la consommation d'une interface USB qu'il réveille ;
- la fenêtre sous Hyprland ;
- les réponses de `doctor` qui dépendent du noyau : carte absente, droits, `pulseaudio` en marche.

## Ce qui n'est pas pris en charge

| Absent | À la place |
| --- | --- |
| Décalage du son par rapport à l'image | `pactl set-port-latency-offset` |
| Formats transmis tels quels (AC-3, DTS) | `pactl set-sink-formats` |
| Graphe des liens entre nœuds | `qpwgraph`, `helvum` |
| Égaliseur et effets | `easyeffects`, ou un `filter-chain` de PipeWire |
| Volume par catégorie (notifications, musique) | Règles de WirePlumber |

## Particularités à connaître

- **Une hausse prend du temps**, une seconde pour 100 points. Une commande `volume` attend la fin.
- **Deux réglages simultanés.** PipeWire n'a pas d'écriture conditionnelle. Une baisse demandée ailleurs dans la même milliseconde qu'un pas d'une hausse peut passer inaperçue : environ une fois sur 80 pendant une hausse, dans les essais. La hausse continue alors, toujours progressive.
- **Les autres programmes ne sont pas retenus.** `wpctl set-volume 100%` ou la popup d'un shell montent d'un coup : la progressivité vaut pour ce que demande hdg-audio.
- **`wpctl set-volume` efface la balance**, y compris depuis une touche du clavier. [Voir comment l'éviter](utilisation.md#touches-de-volume-du-clavier).
- **La vue Entrées ouvre les micros affichés**, le temps de l'affichage. Un indicateur d'usage du micro peut donc s'allumer.
