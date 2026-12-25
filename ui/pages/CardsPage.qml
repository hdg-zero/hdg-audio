pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Quickshell
import "../components"
import "../services"
import "../theme"

// Cartes son et casques Bluetooth, avec leur profil actif.
Page {
    id: root

    signal opened(int serial)

    ScrollColumn {
        focus: true
        anchors.fill: parent

        PageTitle { title: qsTr("Cartes") }

        ColumnLayout {
            visible: Bridge.cards.length > 0
            Layout.fillWidth: true
            spacing: 2

            Repeater {
                model: ScriptModel { values: Bridge.cards.map(card => card.serial) }

                AbstractButton {
                    id: row
                    required property int modelData
                    readonly property var live: Bridge.items[modelData] ?? null
                    property var item: ({ label: "", kind: "card", profiles: [] })
                    readonly property string profile: item.profiles.find(profile => profile.active)?.label ?? ""
                    readonly property bool navigable: true

                    onLiveChanged: if (live !== null) item = live
                    onClicked: root.opened(modelData)

                    Layout.fillWidth: true
                    Layout.leftMargin: -Theme.spacingMd
                    Layout.rightMargin: -Theme.spacingMd
                    leftPadding: Theme.spacingMd
                    rightPadding: Theme.spacingMd
                    implicitHeight: 54
                    focusPolicy: Qt.StrongFocus
                    Accessible.name: item.label
                    Accessible.description: profile

                    HoverHandler {
                        id: pointer
                        cursorShape: Qt.PointingHandCursor
                    }
                    background: Rectangle {
                        radius: Theme.radius
                        color: pointer.hovered ? Theme.surface : "transparent"

                        FocusRing { visible: row.visualFocus }
                    }
                    contentItem: RowLayout {
                        spacing: Theme.spacingMd

                        Glyph {
                            size: 17
                            text: Glyphs.item(row.item)
                        }
                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 3

                            UiText {
                                Layout.fillWidth: true
                                text: row.item.label
                                font.pixelSize: Theme.fontSizeName
                            }
                            UiText {
                                Layout.fillWidth: true
                                text: row.profile
                                muted: true
                                font.pixelSize: Theme.fontSizeSmall
                            }
                        }
                    }
                }
            }
        }
        UiText {
            visible: Bridge.cards.length === 0
            Layout.fillWidth: true
            text: qsTr("Aucune carte son. « hdg-audio doctor » en cherche la raison.")
            muted: true
            wrapMode: Text.Wrap
        }
        UiText {
            Layout.fillWidth: true
            text: qsTr("hdg-audio %1 · PipeWire %2").arg(Bridge.program).arg(Bridge.sound?.pipewire ?? "")
            muted: true
            font.pixelSize: Theme.fontSizeSmall
        }
    }
}
