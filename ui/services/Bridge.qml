pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Io

// Lien avec `hdg-audio bridge`, lancé et arrêté avec la fenêtre. Il envoie l'état complet à chaque
// changement ; l'interface l'affiche et renvoie des demandes, sans rien décider elle-même.
Singleton {
    id: root

    // Faux jusqu'au premier état, pour ne pas annoncer une panne pendant le chargement.
    property bool ready: false
    property string program: ""
    property var sound: null
    // Niveaux des objets affichés, par numéro.
    property var levels: ({})
    property string notice: ""

    readonly property string unavailable: !ready ? "" : sound === null ? "pipewire" : sound.wireplumber ? "" : "wireplumber"
    readonly property bool available: ready && unavailable === ""
    readonly property var outputs: sound?.outputs ?? []
    readonly property var inputs: sound?.inputs ?? []
    readonly property var apps: sound?.apps ?? []
    readonly property var cards: sound?.cards ?? []
    readonly property var output: outputs.find(item => item.default) ?? null
    readonly property var input: inputs.find(item => item.default) ?? null

    // Objets par numéro. Un numéro n'est jamais réutilisé tant que PipeWire tourne.
    readonly property var items: {
        const items = {};
        for (const item of [...outputs, ...inputs, ...apps, ...cards]) {
            items[item.serial] = item;
        }
        return items;
    }

    // Objets dont le niveau est à l'écran : rien d'autre n'est mesuré.
    property var watched: []

    onWatchedChanged: watch()

    function watch() {
        request("watch", { serials: watched });
    }

    function request(method, params) {
        if (process.running) {
            process.write(JSON.stringify(Object.assign({ method: method }, params)) + "\n");
        }
    }

    function dismiss() {
        expiry.stop();
        notice = "";
    }

    function read(line) {
        const news = JSON.parse(line);
        if (news.levels !== undefined) {
            levels = news.levels;
        } else if (news.state !== undefined) {
            program = news.state.program;
            const back = sound === null && news.state.sound !== null;
            sound = news.state.sound;
            ready = true;
            if (back) {
                watch();
            }
        } else if (news.notice !== undefined) {
            notice = news.notice;
            expiry.restart();
        }
    }

    Timer {
        id: expiry
        interval: 6000
        onTriggered: root.notice = ""
    }

    Process {
        id: process
        running: true
        stdinEnabled: true
        command: [Quickshell.env("HDG_AUDIO_PROGRAM") || "hdg-audio", "bridge"]
        stdout: SplitParser { onRead: line => root.read(line) }
        onExited: {
            root.levels = {};
            root.sound = null;
            retry.start();
        }
    }

    Timer {
        id: retry
        interval: 1000
        onTriggered: process.running = true
    }
}
