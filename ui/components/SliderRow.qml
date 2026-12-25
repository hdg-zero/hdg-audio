import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "../theme"

// Réglage du détail : un intitulé, un curseur et sa valeur. ← et → le déplacent, comme sur les pages. Dans
// une fenêtre étroite, le curseur passe sous l'intitulé pour garder toute la largeur.
Control {
    id: root

    property string label: ""
    property alias from: slider.from
    property alias to: slider.to
    property alias mark: slider.mark
    property alias value: slider.value
    property alias muted: slider.muted
    property alias levels: slider.levels
    property alias metered: slider.metered
    property string unit: slider.shown + " %"
    readonly property alias shown: slider.shown
    readonly property bool navigable: true
    readonly property bool narrow: width < 440

    signal moved(int value)

    Layout.fillWidth: true
    Layout.leftMargin: -Theme.spacingMd
    Layout.rightMargin: -Theme.spacingMd
    leftPadding: Theme.spacingMd
    rightPadding: Theme.spacingMd
    topPadding: 4
    bottomPadding: 2
    focusPolicy: Qt.StrongFocus
    Accessible.role: Accessible.Slider
    Accessible.name: label + " : " + unit

    Keys.onPressed: event => {
        const step = event.modifiers & Qt.ShiftModifier ? 1 : 5;
        if (event.key === Qt.Key_Left || event.key === Qt.Key_Minus) {
            slider.set(slider.shown - step);
        } else if (event.key === Qt.Key_Right || event.key === Qt.Key_Plus) {
            slider.set(slider.shown + step);
        } else {
            return;
        }
        event.accepted = true;
    }

    background: Rectangle {
        radius: Theme.radius
        color: "transparent"

        FocusRing { visible: root.visualFocus }
    }
    contentItem: GridLayout {
        columnSpacing: Theme.spacingMd
        rowSpacing: 0

        UiText {
            Layout.preferredWidth: 130
            Layout.fillWidth: root.narrow
            Layout.row: 0
            Layout.column: 0
            text: root.label
            secondary: true
        }
        LevelSlider {
            id: slider
            Layout.row: root.narrow ? 1 : 0
            Layout.column: root.narrow ? 0 : 1
            Layout.columnSpan: root.narrow ? 3 : 1
            Layout.fillWidth: true
            Layout.leftMargin: root.narrow ? -7 : 0
            Layout.rightMargin: root.narrow ? -7 : 0
            focused: root.visualFocus
            onMoved: value => root.moved(value)
        }
        UiText {
            Layout.row: 0
            Layout.column: 2
            Layout.preferredWidth: 58
            horizontalAlignment: Text.AlignRight
            text: root.unit
            color: slider.shown > 100 ? Theme.warning : Theme.textPrimary
            font.features: ({ tnum: 1 })
        }
    }
}
