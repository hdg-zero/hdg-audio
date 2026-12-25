pragma ComponentBehavior: Bound
import QtQuick
import "../theme"

// Même dessin que data/hdg-audio.svg, dans un repère de 512, sans son cadre.
Item {
    id: root

    readonly property real unit: width / 512

    component Bar: Rectangle {
        property real center: 0
        property real from: 0
        property real to: 0

        x: (center - 25) * root.unit
        y: from * root.unit
        width: 50 * root.unit
        height: (to - from) * root.unit
    }

    implicitWidth: 32
    implicitHeight: 32
    Accessible.ignored: true

    Bar { center: 126; from: 196; to: 316; color: Theme.dim }
    Bar { center: 256; from: 206; to: 416; color: Theme.accent }
    Bar { center: 386; from: 146; to: 366; color: Theme.dim }
    Rectangle {
        x: 256 * root.unit - width / 2
        y: 128 * root.unit - height / 2
        width: 64 * root.unit
        height: width
        radius: width / 2
        color: Theme.textPrimary
    }
}
