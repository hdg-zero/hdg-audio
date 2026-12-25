//@ pragma AppId hdg-audio
//@ pragma UseQApplication
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Quickshell
import Quickshell.Io
import "pages"
import "services"
import "theme"

// Fenêtre du mélangeur. Le processus s'arrête quand elle se ferme : rien ne tourne en son absence.
ShellRoot {
    id: shell

    FloatingWindow {
        id: window

        readonly property var views: [
            { name: "mixer", title: qsTr("Mélangeur") },
            { name: "outputs", title: qsTr("Sorties") },
            { name: "inputs", title: qsTr("Entrées") },
            { name: "cards", title: qsTr("Cartes") }
        ]
        property string view: "mixer"
        // Objet dont le détail est ouvert.
        property int serial: -1
        readonly property bool detailed: serial >= 0
        readonly property bool out: Bridge.unavailable !== ""

        title: "hdg-audio"
        implicitWidth: 860
        implicitHeight: 640
        minimumSize: Qt.size(360, 400)
        color: Theme.canvas
        onClosed: Qt.quit()

        // Échap : referme le détail, puis la fenêtre.
        function leave() {
            if (detailed) {
                serial = -1;
            } else {
                Qt.quit();
            }
        }

        function show(name) {
            view = name;
            serial = -1;
        }

        Item {
            id: surface
            anchors.fill: parent

            Keys.onEscapePressed: window.leave()
            // Entrée active le bouton qui a le clavier, comme Espace.
            Keys.onReturnPressed: press()
            Keys.onEnterPressed: press()
            Keys.onPressed: event => {
                const control = event.modifiers & Qt.ControlModifier;
                if (control && (event.key === Qt.Key_W || event.key === Qt.Key_Q)) {
                    Qt.quit();
                } else if (event.key === Qt.Key_Backspace && window.detailed) {
                    window.leave();
                } else if (event.key === Qt.Key_M && !control) {
                    window.mute();
                } else if (window.views[rank(event.text)]) {
                    window.show(window.views[rank(event.text)].name);
                } else {
                    return;
                }
                event.accepted = true;
            }

            // Rangée des chiffres, en QWERTY comme en AZERTY.
            function rank(text) {
                return text === "" ? -1 : Math.max("1234".indexOf(text), "&é\"'".indexOf(text));
            }

            function press() {
                const target = Window.activeFocusItem;
                if (target instanceof AbstractButton && target.enabled) {
                    target.click();
                }
            }

            RowLayout {
                anchors.fill: parent
                spacing: 0

                Sidebar {
                    Layout.fillHeight: true
                    views: window.views
                    view: window.view
                    compact: window.width < 760
                    onSelected: name => window.show(name)
                }
                FocusScope {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    focus: true

                    SoundPage {
                        id: sounds
                        focus: true
                        shown: Bridge.ready && !window.out && window.view !== "cards" && !window.detailed
                        view: window.view === "cards" ? "mixer" : window.view
                        onOpened: serial => window.serial = serial
                    }
                    CardsPage {
                        shown: !window.out && window.view === "cards" && !window.detailed
                        onOpened: serial => window.serial = serial
                    }
                    DetailPage {
                        id: detail
                        shown: !window.out && window.detailed
                        serial: window.serial
                        parentTitle: window.views.find(view => view.name === window.view).title
                        onReturned: window.leave()
                    }
                    OutagePage {
                        shown: window.out
                    }

                    Toast {}
                }
            }
        }

        // M : coupe ou rétablit le son de l'objet ouvert, ou de la sortie par défaut.
        function mute() {
            if (detailed) {
                detail.toggle();
            } else if (Bridge.output !== null) {
                Bridge.request("mute", { serial: Bridge.output.serial, on: !Bridge.output.muted });
            }
        }

        // Un objet qui disparaît referme son détail. Après un redémarrage de PipeWire, les numéros changent.
        readonly property bool lost: detailed && Bridge.ready && Bridge.items[serial] === undefined
        onLostChanged: if (lost) Qt.callLater(() => { if (window.lost) window.serial = -1; })

        // --- Niveaux -------------------------------------------------------------------------
        // Seul ce qui est à l'écran est mesuré. Une fenêtre sur un autre bureau ne reçoit plus d'images du
        // compositeur : sans image pendant une seconde, plus rien n'est lu.
        property bool seen: true
        readonly property var displayed: !seen || out ? [] : detailed ? [serial] : view === "cards" ? [] : sounds.serials
        readonly property string displayedKey: displayed.join()
        onDisplayedKeyChanged: Bridge.watched = displayed

        Connections {
            target: surface.Window.window
            function onFrameSwapped() {
                absence.stop();
                window.seen = true;
            }
        }
        Connections {
            target: Bridge
            // Un niveau qui change demande une image : elle doit arriver.
            function onLevelsChanged() {
                if (!absence.running) {
                    absence.start();
                }
            }
        }
        Timer {
            id: absence
            interval: 1000
            onTriggered: window.seen = false
        }
    }

    // Commandes de `hdg-audio ui`.
    IpcHandler {
        target: "window"

        // Refermer puis rouvrir ramène la fenêtre sur le bureau courant, au premier plan.
        function show(): void {
            window.visible = false;
            window.visible = true;
        }

        function toggle(): void {
            Qt.quit();
        }
    }
}
