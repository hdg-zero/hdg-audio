pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import "../components"
import "../services"
import "../theme"

// Détail d'une application, d'un périphérique ou d'une carte : ce qui encombrerait l'écran principal.
Page {
    id: root

    property int serial: -1
    // Vue à laquelle ramène le retour.
    property string parentTitle: ""
    readonly property var live: Bridge.items[serial] ?? null
    // Dernier état connu : la page reste remplie pendant qu'elle se retire.
    property var item: null
    readonly property bool app: item?.follows_default !== undefined
    readonly property bool card: item?.profiles !== undefined
    readonly property bool device: item !== null && !app && !card
    readonly property bool input: device && Bridge.inputs.some(input => input.serial === item.serial)
    readonly property var channels: item?.channels ?? []
    readonly property var levels: Bridge.levels[serial] ?? []
    // Carte dont le profil se choisit ici : la carte elle-même, ou celle du périphérique.
    readonly property var owner: card ? item : Bridge.items[item?.card ?? -1] ?? null

    signal returned()

    onLiveChanged: if (live !== null) item = live
    onSerialChanged: view.contentY = 0

    function ask(method, params) {
        Bridge.request(method, Object.assign({ serial: item.serial }, params));
    }

    function side(balance) {
        return balance === 0 ? qsTr("centre") : (balance < 0 ? qsTr("G %1") : qsTr("D %1")).arg(Math.abs(balance));
    }

    function toggle() {
        if (item !== null && !card) {
            ask("mute", { on: !item.muted });
        }
    }

    // Choix exclusif parmi des ports ou des profils.
    component Choices: Section {
        id: choices

        property var values: []

        signal chosen(string name)

        visible: values.length > 0
        spacing: 1

        Repeater {
            model: choices.values.length

            ChoiceRow {
                required property int index
                readonly property var value: choices.values[index] ?? { name: "", label: "", active: false, available: true }
                readonly property bool navigable: true

                Layout.leftMargin: -10
                Layout.rightMargin: -10
                enabled: value.available || value.active
                opacity: enabled ? 1 : 0.5
                text: value.available ? value.label : qsTr("%1 · rien de branché").arg(value.label)
                current: value.active
                onClicked: if (!value.active) choices.chosen(value.name)
            }
        }
    }

    ScrollColumn {
        id: view
        anchors.fill: parent
        visible: root.item !== null

        PageTitle {
            focus: true
            title: root.item?.label ?? ""
            status: root.item?.muted ? qsTr("Son coupé") : root.item?.default ? qsTr("Par défaut") : ""
            tint: root.item?.muted ? Theme.danger : Theme.success
            detail: root.app ? root.item.title : root.card ? "" : root.item?.ports.find(port => port.active)?.label ?? ""
            parentTitle: root.parentTitle
            onReturned: root.returned()

            IconButton {
                visible: !root.card
                glyph: root.item === null || root.card ? "" : root.item.muted ? Glyphs.mute(root.item) : Glyphs.item(root.item)
                tint: root.item?.muted ? Theme.danger : Theme.textSecondary
                text: root.item?.muted ? qsTr("Rétablir le son (M)") : qsTr("Couper le son (M)")
                onClicked: root.toggle()
            }
            ActionButton {
                visible: root.device && !root.item.default
                primary: true
                text: qsTr("Choisir par défaut")
                onClicked: root.ask("default")
            }
        }

        // --- Volume --------------------------------------------------------------------------
        Section {
            visible: !root.card && root.item?.volume !== null
            title: qsTr("Volume")
            spacing: 2

            SliderRow {
                label: qsTr("Ensemble")
                value: root.item?.volume ?? 0
                muted: root.item?.muted ?? false
                levels: root.levels
                onMoved: value => root.ask("volume", { to: value })
            }
            SliderRow {
                visible: root.item?.balance != null
                label: qsTr("Balance")
                from: -100
                to: 100
                mark: 0
                metered: false
                value: root.item?.balance ?? 0
                unit: root.side(shown)
                onMoved: value => root.ask("balance", { to: value })
            }
        }
        Section {
            visible: root.channels.length > 1
            title: qsTr("Canaux")
            spacing: 2

            Repeater {
                model: root.channels.length

                SliderRow {
                    required property int index
                    readonly property var channel: root.channels[index] ?? { name: "", label: "", volume: 0 }

                    label: channel.label
                    value: channel.volume
                    muted: root.item?.muted ?? false
                    levels: root.levels.length > index ? [root.levels[index]] : []
                    onMoved: value => root.ask("channel", { name: channel.name, to: value })
                }
            }
        }

        // --- Choix ---------------------------------------------------------------------------
        Section {
            visible: root.app && root.item.movable
            title: root.item?.capture ? qsTr("Source") : qsTr("Destination")

            Destinations {
                Layout.fillWidth: true
                Layout.leftMargin: -10
                Layout.rightMargin: -10
                serial: root.app ? root.item.serial : -1
            }
        }
        Choices {
            title: qsTr("Port")
            values: root.item?.ports ?? []
            onChosen: name => root.ask("port", { name: name })
        }
        Choices {
            title: root.card ? qsTr("Profil") : qsTr("Profil · %1").arg(root.owner?.label ?? "")
            values: root.owner?.profiles ?? []
            onChosen: name => Bridge.request("profile", { serial: root.owner.serial, name: name })
        }

        // --- Informations --------------------------------------------------------------------
        Section {
            title: qsTr("Informations")
            spacing: 0

            InfoRow {
                visible: value !== ""
                label: qsTr("Nom")
                value: root.item?.name ?? ""
            }
            InfoRow {
                label: qsTr("Identifiant")
                value: root.item?.id ?? ""
            }
        }
    }
}
