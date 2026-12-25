import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "../services"
import "../theme"

// Sortie ou micro d'une application. En retrait tant qu'elle suit le choix par défaut.
AbstractButton {
    id: root

    property var item: null
    property var device: null
    readonly property bool follows: item?.follows_default ?? true

    text: device?.label ?? qsTr("Reliée à rien")
    implicitHeight: 24
    leftPadding: 8
    rightPadding: 4
    hoverEnabled: true
    focusPolicy: Qt.NoFocus
    Accessible.name: qsTr("Destination : %1").arg(text)

    HoverHandler { cursorShape: Qt.PointingHandCursor }
    Tip {
        visible: root.hovered
        text: root.follows ? qsTr("Suit le choix par défaut. Changer (D)") : qsTr("Placée ici. Changer (D)")
    }

    background: Rectangle {
        radius: Theme.radius
        color: root.hovered ? Theme.controlHover : root.follows ? "transparent" : Theme.control
    }
    contentItem: RowLayout {
        spacing: 2

        UiText {
            Layout.fillWidth: true
            text: root.text
            color: root.follows ? Theme.textMuted : Theme.textPrimary
            font.pixelSize: Theme.fontSizeSmall
        }
        Glyph {
            size: 12
            text: Glyphs.expand
            color: Theme.textMuted
            opacity: root.enabled ? 1 : 0
        }
    }
}
