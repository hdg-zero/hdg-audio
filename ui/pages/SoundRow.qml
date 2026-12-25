import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "../components"
import "../services"
import "../theme"

// Application, sortie ou micro : son volume et son niveau. Un clic sur le nom ouvre le détail, sur le
// pictogramme coupe le son. Au clavier : ← → le volume, Espace le son, Entrée le détail, D la destination.
AbstractButton {
    id: root

    required property int serial
    readonly property var live: Bridge.items[serial] ?? null
    // Dernier état connu : la ligne reste lisible pendant qu'elle disparaît.
    property var item: ({ label: "", muted: false, volume: null, title: "", kind: "virtual", channels: [] })
    readonly property bool app: item.follows_default !== undefined
    readonly property var device: app ? Bridge.items[item.device] ?? null : null
    readonly property string port: item.ports?.find(port => port.active)?.label ?? ""
    readonly property string detail: app ? item.title : port
    // Vrai là où toutes les sorties sont montrées : celle par défaut s'y distingue.
    property bool choosable: false
    readonly property bool navigable: true

    signal opened()

    onLiveChanged: if (live !== null) item = live
    onClicked: opened()

    function silence() {
        Bridge.request("mute", { serial: serial, on: !item.muted });
    }

    // Destination d'une application, ou choix par défaut.
    function choose() {
        if (app && item.movable) {
            menu.open();
        } else if (choosable && !item.default) {
            Bridge.request("default", { serial: serial });
        }
    }

    Layout.fillWidth: true
    Layout.leftMargin: -Theme.spacingMd
    Layout.rightMargin: -Theme.spacingMd
    leftPadding: Theme.spacingMd - 7
    rightPadding: Theme.spacingMd
    topPadding: 7
    bottomPadding: 7
    focusPolicy: Qt.StrongFocus
    Accessible.role: Accessible.Slider
    Accessible.name: item.label
    Accessible.description: [item.muted ? qsTr("son coupé") : "", slider.shown + " %", device?.label ?? detail].filter(part => part !== "").join(", ")

    Keys.onSpacePressed: silence()
    Keys.onPressed: event => {
        const step = event.modifiers & Qt.ShiftModifier ? 1 : 5;
        if (event.key === Qt.Key_Left || event.key === Qt.Key_Minus) {
            slider.set(slider.shown - step);
        } else if (event.key === Qt.Key_Right || event.key === Qt.Key_Plus) {
            slider.set(slider.shown + step);
        } else if (event.key === Qt.Key_D) {
            choose();
        } else {
            return;
        }
        event.accepted = true;
    }

    HoverHandler {
        id: pointer
        cursorShape: Qt.PointingHandCursor
    }

    background: Rectangle {
        radius: Theme.radius
        color: pointer.hovered ? Theme.surface : "transparent"

        FocusRing { visible: root.visualFocus }
    }

    contentItem: RowLayout {
        spacing: Theme.spacingSm

        IconButton {
            Layout.alignment: Qt.AlignTop
            focusPolicy: Qt.NoFocus
            glyph: root.item.muted ? Glyphs.mute(root.item) : Glyphs.item(root.item)
            tint: root.item.muted ? Theme.danger : Theme.textSecondary
            text: root.item.muted ? qsTr("Rétablir le son (Espace)") : qsTr("Couper le son (Espace)")
            onClicked: root.silence()
        }
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 1

            RowLayout {
                Layout.fillWidth: true
                Layout.preferredHeight: 26
                spacing: Theme.spacingSm

                UiText {
                    Layout.maximumWidth: parent.width * 0.6
                    text: root.item.label
                    font.pixelSize: Theme.fontSizeName
                }
                UiText {
                    Layout.fillWidth: true
                    text: root.detail
                    muted: true
                    font.pixelSize: Theme.fontSizeSmall
                }
                UiText {
                    visible: root.choosable && (root.item.default ?? false)
                    text: qsTr("Par défaut")
                    color: Theme.success
                    font.pixelSize: Theme.fontSizeSmall
                }
                ActionButton {
                    visible: root.choosable && !root.item.default && (pointer.hovered || root.visualFocus)
                    implicitHeight: 24
                    focusPolicy: Qt.NoFocus
                    text: qsTr("Choisir")
                    onClicked: root.choose()
                }
                DestinationButton {
                    id: destination
                    visible: root.app
                    Layout.maximumWidth: root.width * 0.38
                    enabled: root.item.movable ?? false
                    item: root.item
                    device: root.device
                    onClicked: root.choose()

                    DestinationMenu {
                        id: menu
                        serial: root.app ? root.serial : -1
                        y: parent.height + 4
                        x: parent.width - width
                        onClosed: root.forceActiveFocus(Qt.TabFocusReason)
                    }
                }
                UiText {
                    Layout.preferredWidth: 42
                    horizontalAlignment: Text.AlignRight
                    text: root.item.volume === null ? "" : slider.shown + " %"
                    color: root.item.muted ? Theme.textMuted : slider.shown > 100 ? Theme.warning : Theme.textPrimary
                    font.features: ({ tnum: 1 })
                }
            }
            LevelSlider {
                id: slider
                Layout.fillWidth: true
                Layout.leftMargin: -7
                Layout.rightMargin: -7
                enabled: root.item.volume !== null
                value: root.item.volume ?? 0
                muted: root.item.muted
                focused: root.visualFocus
                levels: Bridge.levels[root.serial] ?? []
                onMoved: value => Bridge.request("volume", { serial: root.serial, to: value })
            }
        }
    }
}
