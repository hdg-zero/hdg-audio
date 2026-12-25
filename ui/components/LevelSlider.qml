pragma ComponentBehavior: Bound
import QtQuick
import "../theme"

// Curseur avec, dessous, le niveau sonore en direct. La valeur affichée est celle de PipeWire, sauf pendant
// un geste et jusqu'à ce qu'il ait fait effet : une hausse est progressive. Rien n'est envoyé sans geste.
Item {
    id: root

    property int from: 0
    property int to: 150
    // Repère sur la piste : 100 % pour un volume, le centre pour une balance.
    property int mark: 100
    property int value: 0
    property bool muted: false
    property var levels: []
    property bool metered: true
    property bool focused: false
    property color tint: Theme.volume(shown, muted)
    readonly property int shown: pending ?? value
    // Valeur demandée, pas encore atteinte.
    property var pending: null

    signal moved(int value)

    implicitHeight: metered ? 26 : 22
    onValueChanged: {
        if (value === pending && !area.pressed) {
            pending = null;
        } else if (pending !== null) {
            settle.restart();
        }
    }

    function set(value) {
        value = Math.max(from, Math.min(to, value));
        if (value !== shown) {
            pending = value;
            settle.restart();
            moved(value);
        }
    }

    function place(value) {
        return (value - from) / (to - from);
    }

    // Demande sans effet : la vraie valeur reprend sa place.
    Timer {
        id: settle
        interval: 700
        onTriggered: if (!area.pressed) root.pending = null
    }

    Rectangle {
        id: track
        x: knob.width / 2
        y: 9
        width: parent.width - knob.width
        height: 4
        radius: 2
        color: Theme.controlHover

        Rectangle {
            // Une balance se remplit depuis le centre, un volume depuis la gauche.
            readonly property real origin: root.from < 0 ? root.place(0) : 0
            readonly property real end: root.place(root.shown)

            x: Math.min(origin, end) * track.width
            width: Math.abs(end - origin) * track.width
            height: parent.height
            radius: 2
            color: root.tint
        }
        Rectangle {
            x: root.place(root.mark) * track.width - 1
            y: -3
            width: 2
            height: 10
            radius: 1
            color: Theme.dim
        }
    }

    Rectangle {
        id: knob
        x: root.place(root.shown) * track.width
        y: track.y + track.height / 2 - height / 2
        width: 14
        height: 14
        radius: 7
        color: root.muted ? Theme.textSecondary : Theme.textPrimary
        border.width: root.focused || area.containsMouse || area.pressed ? 3 : 0
        border.color: root.tint
    }

    // Niveau : 100 % s'arrête au repère, comme le volume.
    Column {
        visible: root.metered
        x: track.x
        y: 20
        spacing: 1

        Repeater {
            model: root.metered ? Math.min(2, root.levels.length) : 0

            Rectangle {
                required property int index
                readonly property real level: root.levels.length > 2 && index === 1
                    ? Math.max(...root.levels.slice(1)) : root.levels[index] ?? 0

                width: level * root.place(100) * track.width
                height: root.levels.length > 1 ? 1.5 : 3
                color: level > 0.98 ? Theme.danger : Theme.success
                opacity: root.muted ? 0.4 : 1
            }
        }
    }

    MouseArea {
        id: area
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        preventStealing: true
        onPressed: mouse => pick(mouse.x)
        onPositionChanged: mouse => { if (pressed) pick(mouse.x); }
        onReleased: settle.restart()

        function pick(x) {
            const value = root.from + (x - track.x) / track.width * (root.to - root.from);
            // Le repère attire le curseur : viser 100 % ou le centre ne demande pas d'adresse.
            const snap = (root.to - root.from) * 0.015;
            root.set(Math.round(Math.abs(value - root.mark) < snap ? root.mark : value));
        }
    }
}
