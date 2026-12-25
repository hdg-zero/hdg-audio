pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import Quickshell
import "../components"
import "../services"

// Mélangeur, sorties ou entrées, selon la vue. Le mélangeur ne montre que ce qui sert : la sortie et le
// micro par défaut, et les applications.
Page {
    id: root

    property string view: "mixer"
    readonly property var titles: ({ mixer: qsTr("Mélangeur"), outputs: qsTr("Sorties"), inputs: qsTr("Entrées") })
    readonly property var groups: {
        const only = item => item === null ? [] : [item];
        return {
            mixer: [
                { title: qsTr("Sortie"), items: only(Bridge.output), empty: qsTr("Aucune sortie") },
                { title: qsTr("Applications"), items: Bridge.apps.filter(app => !app.capture), empty: qsTr("Aucune application n'utilise le son") },
                { title: qsTr("Enregistrements"), items: Bridge.apps.filter(app => app.capture), empty: "" },
                { title: qsTr("Micro"), items: only(Bridge.input), empty: qsTr("Aucun micro") }
            ],
            outputs: [{ title: "", items: Bridge.outputs, empty: qsTr("Brancher un casque, un écran ou des enceintes.") }],
            inputs: [{ title: "", items: Bridge.inputs, empty: qsTr("Brancher un micro, ou choisir le profil d'appel d'un casque Bluetooth dans « Cartes ».") }]
        }[view];
    }
    readonly property var serials: groups.reduce((all, group) => all.concat(group.items.map(item => item.serial)), [])

    signal opened(int serial)

    // Une vue qui change repart du haut.
    onViewChanged: column.contentY = 0

    ScrollColumn {
        id: column
        focus: true
        anchors.fill: parent

        PageTitle { title: root.titles[root.view] }

        Repeater {
            model: root.groups.length

            Section {
                id: section
                required property int index
                readonly property var group: root.groups[index] ?? { title: "", items: [], empty: "" }

                visible: group.items.length > 0 || group.empty !== ""
                title: group.title
                spacing: 2

                Repeater {
                    model: ScriptModel { values: section.group.items.map(item => item.serial) }

                    SoundRow {
                        required property int modelData
                        serial: modelData
                        choosable: root.view !== "mixer"
                        onOpened: root.opened(serial)
                    }
                }
                UiText {
                    visible: section.group.items.length === 0
                    Layout.fillWidth: true
                    text: section.group.empty
                    muted: true
                    wrapMode: Text.Wrap
                }
            }
        }
    }
}
