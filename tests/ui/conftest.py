"""Fenêtre réelle, dans un compositeur sans écran, devant un vrai PipeWire et des périphériques simulés."""

import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "e2e"))

from lab import PROGRAM, ROOT, Lab, build_card, until  # noqa: E402

CAPTURES = Path(os.environ.get("CAPTURES", ROOT / "target/captures"))
MOUSE = ROOT / "target/e2e/souris"
ERRORS = re.compile(r"ERROR|TypeError|ReferenceError|Unable to assign|Binding loop|Cannot|is not a type")


def build_mouse():
    source = ROOT / "tests/ui/souris.c"
    if MOUSE.exists() and MOUSE.stat().st_mtime >= source.stat().st_mtime:
        return
    folder = subprocess.check_output(["pkg-config", "--variable=pkgdatadir", "wlr-protocols"], text=True).strip()
    protocol = f"{folder}/unstable/wlr-virtual-pointer-unstable-v1.xml"
    header = MOUSE.parent / "wlr-virtual-pointer-unstable-v1-client-protocol.h"
    code = MOUSE.parent / "wlr-virtual-pointer.c"
    MOUSE.parent.mkdir(parents=True, exist_ok=True)
    subprocess.check_call(["wayland-scanner", "client-header", protocol, header])
    subprocess.check_call(["wayland-scanner", "private-code", protocol, code])
    flags = subprocess.check_output(["pkg-config", "--cflags", "--libs", "wayland-client"], text=True).split()
    subprocess.check_call(["cc", "-std=gnu11", "-Wall", "-O1", "-o", MOUSE, source, code, f"-I{MOUSE.parent}", *flags])


class Desk:
    """Bureau sans écran : sway, la fenêtre, un clavier et une souris."""

    def __init__(self, lab, size=(860, 640)):
        self.lab = lab
        self.size = size
        run = Path(lab.env["XDG_RUNTIME_DIR"])
        config = lab.folder / "sway.conf"
        config.write_text(
            "output HEADLESS-1 resolution 1800x1480 scale 2\ndefault_border none\nfocus_follows_mouse no\n"
            f'for_window [app_id="hdg-audio"] floating enable, resize set {size[0]} {size[1]}, move position 0 0\n'
        )
        # Le paquet donne à sway une capacité que les conteneurs refusent ; une copie ne l'a pas.
        sway = shutil.copy(shutil.which("sway"), lab.folder / "sway")
        lab.env |= {
            "WLR_BACKENDS": "headless",
            "WLR_RENDERER": "pixman",
            "WLR_LIBINPUT_NO_DEVICES": "1",
            "LIBGL_ALWAYS_SOFTWARE": "1",
            "HDG_AUDIO_UI": str(ROOT / "ui"),
            "QT_QPA_PLATFORM": "wayland",
        }
        lab.start("sway", [str(sway), "-c", str(config)])
        until(lambda: list(run.glob("wayland-?")), what="compositeur")
        lab.env["WAYLAND_DISPLAY"] = next(run.glob("wayland-?")).name
        lab.env["SWAYSOCK"] = str(until(lambda: list(run.glob("sway-ipc*")), what="commandes de sway")[0])
        # Clavier et souris restent branchés : leur départ retirerait le focus à la fenêtre.
        lab.start("clavier", ["wtype", "-s", "600000"])
        self.pointer = subprocess.Popen(
            [MOUSE, "900", "740"], env=lab.env, text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE
        )
        lab.others.append(self.pointer)
        assert self.pointer.stdout.readline() == "prête\n"
        self.log = lab.folder / "fenetre.log"
        self.window = None

    def open(self):
        with open(self.log, "ab") as log:
            self.window = subprocess.Popen([PROGRAM, "ui"], env=self.lab.env, stdout=log, stderr=log)
        self.lab.others.append(self.window)
        until(lambda: "hdg-audio" in self.lab.tool("swaymsg", "-t", "get_tree"), what="fenêtre")
        time.sleep(1)

    def keys(self, *keys):
        """Touches, au format de wtype. « ^ » combine Ctrl, « + » Maj."""
        arguments = ["-s", "150"]
        for key in keys:
            modifier = {"^": "ctrl", "+": "shift"}.get(key[0]) if len(key) > 1 else None
            name = key[1:] if modifier else key
            arguments += (["-M", modifier] if modifier else []) + ["-k", name]
            arguments += (["-m", modifier] if modifier else []) + ["-s", "90"]
        self.lab.tool("wtype", *arguments)

    def mouse(self, *actions):
        """Suite d'actions : (x, y) déplace, « press » et « release » cliquent."""
        orders = {"press": "+", "release": "-"}
        for action in actions:
            self.pointer.stdin.write((orders.get(action) or "{} {}".format(*action)) + "\n")
            self.pointer.stdin.flush()
            time.sleep(0.06)

    def click(self, x, y):
        self.mouse((x, y), "press", "release")

    def capture(self, name):
        time.sleep(0.5)
        CAPTURES.mkdir(parents=True, exist_ok=True)
        width, height = self.size
        self.lab.tool("grim", "-g", f"0,0 {width}x{height}", str(CAPTURES / f"{name}.png"))

    def bridges(self):
        """Ponts en marche pour cette session."""
        found = subprocess.run(["pgrep", "-f", f"{PROGRAM} bridge"], text=True, capture_output=True).stdout.split()
        mine = self.lab.env["XDG_RUNTIME_DIR"].encode()
        return [pid for pid in found if mine in _environment(pid)]

    def check(self):
        lines = self.log.read_text().splitlines()
        errors = "\n".join(line for line in lines if ERRORS.search(line))
        assert not errors, errors


def _environment(pid):
    try:
        return Path(f"/proc/{pid}/environ").read_bytes()
    except OSError:
        return b""


@pytest.fixture(scope="session", autouse=True)
def programs():
    missing = [n for n in ("sway", "grim", "wtype", "quickshell") if not shutil.which(n)]
    assert not missing, f"programmes absents : {missing}"
    build_card()
    build_mouse()


@pytest.fixture
def lab(tmp_path):
    lab = Lab(tmp_path)
    lab.start_pipewire()
    lab.start_wireplumber()
    yield lab
    lab.close()


@pytest.fixture
def desk(lab, request):
    desk = Desk(lab, getattr(request, "param", (860, 640)))
    yield desk
    if desk.log.exists():
        desk.check()


@pytest.fixture
def scene(lab):
    """Machine ordinaire : carte interne, casque Bluetooth, enceintes USB, quelques applications."""
    lab.card("interne")
    lab.card("casque")
    lab.plug("usb", "Enceintes USB")
    lab.plug("webcam", "Micro de la webcam", media_class="Audio/Source/Virtual")
    internal = "alsa_output.simulee.analog-stereo"
    until(lambda: lab.output(internal), what="sortie de la carte")
    lab.run("default", internal)
    lab.run("default", "webcam")
    lab.play("Firefox", "Concert en direct", level=0.35, right=0.27)
    lab.play("mpv", "documentaire.mkv", level=0.2, right=0.2)
    lab.record("Discord")
    lab.run("volume", "mpv", 60)
    lab.run("move", "mpv", "usb")
    return lab
