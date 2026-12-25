import QtQuick
import "../components"
import "../services"

// PipeWire ou WirePlumber absent : la raison, et la commande qui le relance. La page s'efface d'elle-même
// au retour du service.
Page {
    id: root

    readonly property bool server: Bridge.unavailable !== "wireplumber"

    ScrollColumn {
        focus: true
        anchors.fill: parent

        Notice {
            glyph: Glyphs.offline
            heading: root.server ? qsTr("PipeWire ne répond pas") : qsTr("WirePlumber est arrêté")
            detail: root.server ? qsTr("Aucun son n'est possible. La page revient dès qu'il répond.")
                : qsTr("Rien ne relie les applications aux sorties. La page revient dès qu'il redémarre.")
            command: root.server ? "systemctl --user restart pipewire.socket pipewire"
                : "systemctl --user restart wireplumber"
        }
    }
}
