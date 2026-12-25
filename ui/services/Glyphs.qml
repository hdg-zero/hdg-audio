pragma Singleton
import QtQuick

// Pictogrammes Material Design de la Nerd Font, par nom.
QtObject {
    readonly property string back: "\u{F0141}"
    readonly property string expand: "\u{F0140}"
    readonly property string check: "\u{F012C}"
    readonly property string warning: "\u{F002A}"
    readonly property string info: "\u{F02FD}"
    readonly property string copy: "\u{F018F}"
    readonly property string offline: "\u{F0425}"
    readonly property string muted: "\u{F0581}"
    readonly property string mutedMicrophone: "\u{F036D}"

    // Vues de la barre latérale.
    readonly property var views: ({
        mixer: "\u{F062E}",
        outputs: "\u{F04C3}",
        inputs: "\u{F036C}",
        cards: "\u{F08AE}"
    })

    readonly property var kinds: ({
        speaker: "\u{F04C3}",
        headphones: "\u{F02CB}",
        headset: "\u{F02CE}",
        hdmi: "\u{F0379}",
        digital: "\u{F093D}",
        microphone: "\u{F036C}",
        webcam: "\u{F05A0}",
        virtual: "\u{F147D}",
        card: "\u{F08AE}",
        playback: "\u{F075A}",
        capture: "\u{F0EC2}"
    })

    function item(item) {
        return kinds[item.kind ?? (item.capture ? "capture" : "playback")];
    }

    function mute(item) {
        return item.capture || item.kind === "microphone" || item.kind === "webcam" ? mutedMicrophone : muted;
    }
}
