pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import "../services"

// Destinations possibles d'une application : le choix par défaut, puis chaque périphérique.
ColumnLayout {
    id: root

    property int serial: -1
    readonly property var item: Bridge.items[serial] ?? null
    readonly property bool capture: item?.capture ?? false
    readonly property var preferred: capture ? Bridge.input : Bridge.output
    readonly property var choices: {
        const choice = (serial, text) => ({ serial: serial, text: text });
        const follow = choice(null, qsTr("Suivre le choix par défaut (%1)").arg(preferred?.label ?? qsTr("aucun")));
        const devices = (capture ? Bridge.inputs : Bridge.outputs).map(device => choice(device.serial, device.label));
        // Un enregistrement peut aussi capter ce que joue une sortie.
        const played = capture ? Bridge.outputs.map(device => choice(device.serial, qsTr("Ce que joue %1").arg(device.label))) : [];
        return [follow, ...devices, ...played];
    }

    // Vrai dans un menu : ↑ et ↓ n'y sont pas gérés par une page.
    property bool alone: false

    signal chosen()

    spacing: 1
    Keys.onUpPressed: event => step(event, -1)
    Keys.onDownPressed: event => step(event, 1)

    // Donne le clavier au choix actuel.
    function start() {
        const rank = choices.findIndex((choice, index) => rows.itemAt(index).current);
        rows.itemAt(Math.max(0, rank))?.forceActiveFocus(Qt.TabFocusReason);
    }

    function step(event, delta) {
        event.accepted = alone;
        if (alone) {
            const from = choices.findIndex((choice, index) => rows.itemAt(index).activeFocus);
            rows.itemAt(from + delta)?.forceActiveFocus(Qt.TabFocusReason);
        }
    }

    Repeater {
        id: rows
        model: root.choices.length

        ChoiceRow {
            required property int index
            readonly property bool navigable: true
            readonly property var choice: root.choices[index] ?? { serial: null, text: "" }

            text: choice.text
            current: root.item !== null && (choice.serial === null ? root.item.follows_default
                : !root.item.follows_default && root.item.device === choice.serial)
            onClicked: {
                Bridge.request("move", { serial: root.serial, to: choice.serial });
                root.chosen();
            }
            Keys.onReturnPressed: click()
            Keys.onEnterPressed: click()
        }
    }
}
