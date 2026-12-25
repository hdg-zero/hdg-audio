import QtQuick
import QtQuick.Controls.Basic
import "../theme"

// Choix rapide de la destination d'une application, sans quitter la page.
Popup {
    id: root

    property alias serial: choices.serial

    // La liste reste dans la fenêtre, même étroite.
    margins: Theme.spacingSm
    width: Math.min(300, (parent?.Window.width ?? 300) - 2 * margins)
    padding: 6
    focus: true
    onOpened: choices.start()

    background: Rectangle {
        radius: Theme.radius
        color: Theme.control
    }
    contentItem: ScrollView {
        implicitHeight: Math.min(320, choices.implicitHeight)
        contentWidth: availableWidth

        Destinations {
            id: choices
            alone: true
            width: parent.width
            onChosen: root.close()
        }
    }
}
