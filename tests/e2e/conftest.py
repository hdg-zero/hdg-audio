"""Banc d'essai : un vrai PipeWire et un vrai WirePlumber, isolés de la session, sans carte son."""

import json
import math
import os
import re
import shutil
import signal
import struct
import subprocess
import threading
import time
import wave
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
PROGRAM = os.environ.get("HDG_AUDIO", str(ROOT / "target/debug/hdg-audio"))
CARD = ROOT / "target/e2e/carte"

# Aucun matériel de la machine : ni ALSA, ni Bluetooth, ni caméra. Rien n'est lu dans la configuration
# de l'utilisateur, et rien n'est écrit hors du dossier temporaire.
WIREPLUMBER = """
wireplumber.profiles = {
  main = {
    monitor.alsa = disabled
    monitor.alsa-midi = disabled
    monitor.bluez = disabled
    monitor.bluez-midi = disabled
    monitor.v4l2 = disabled
    monitor.libcamera = disabled
    support.reserve-device = disabled
    support.portal-permissionstore = disabled
  }
}
"""

BUS = """<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:path={path}</listen>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
"""


def until(condition, within=8.0, every=0.05, what="condition"):
    """Attend qu'une condition devienne vraie, et rend sa valeur."""
    end = time.monotonic() + within
    while True:
        value = condition()
        if value:
            return value
        if time.monotonic() > end:
            raise AssertionError(f"jamais obtenu en {within} s : {what}")
        time.sleep(every)


def build_card():
    source = ROOT / "tests/e2e/carte.c"
    if CARD.exists() and CARD.stat().st_mtime >= source.stat().st_mtime:
        return
    CARD.parent.mkdir(parents=True, exist_ok=True)
    flags = subprocess.check_output(["pkg-config", "--cflags", "--libs", "libpipewire-0.3"], text=True).split()
    warnings = ["-Wall", "-Wextra", "-Wno-unused-parameter", "-Wno-missing-field-initializers"]
    subprocess.check_call(["cc", "-std=gnu11", *warnings, "-O1", "-o", CARD, source, *flags, "-lm"])


class Card:
    """Carte son ou casque Bluetooth simulé (carte.c)."""

    def __init__(self, lab, kind):
        self.lines = []
        self.process = subprocess.Popen(
            [CARD, kind], env=lab.env, text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE
        )
        self.reader = threading.Thread(target=self._read, daemon=True)
        self.reader.start()
        until(lambda: any(line.startswith("prête") for line in self.lines), what="carte simulée")

    def _read(self):
        for line in self.process.stdout:
            self.lines.append(line.strip())

    def port(self, name, plugged):
        self.process.stdin.write(f"port {name} {'oui' if plugged else 'non'}\n")
        self.process.stdin.flush()

    def profile(self, name, available):
        self.process.stdin.write(f"profil {name} {'oui' if available else 'non'}\n")
        self.process.stdin.flush()

    def volumes(self, port):
        """Volumes reçus par un port, dans l'ordre, sur l'échelle perçue."""
        rows = (line.split() for line in self.lines if line.startswith(f"volume {port} "))
        return [float(row[2]) for row in rows]

    def unplug(self):
        self.process.kill()
        self.process.wait()


class Lab:
    def __init__(self, folder):
        self.folder = folder
        run = folder / "run"
        run.mkdir(mode=0o700)
        self.env = {
            **os.environ,
            "HOME": str(folder),
            "XDG_RUNTIME_DIR": str(run),
            "XDG_CONFIG_HOME": str(folder / "config"),
            "XDG_STATE_HOME": str(folder / "state"),
            "XDG_CACHE_HOME": str(folder / "cache"),
            "LC_ALL": "C.UTF-8",
            "NO_COLOR": "1",
        }
        for name in ("PIPEWIRE_REMOTE", "PULSE_SERVER", "DBUS_SESSION_BUS_ADDRESS"):
            self.env.pop(name, None)
        drop = folder / "config/wireplumber/wireplumber.conf.d"
        drop.mkdir(parents=True)
        (drop / "essais.conf").write_text(WIREPLUMBER)
        self.processes = {}
        self.others = []
        self.env["DBUS_SESSION_BUS_ADDRESS"] = f"unix:path={run}/bus"
        (folder / "bus.conf").write_text(BUS.format(path=run / "bus"))
        self.start("dbus", ["dbus-daemon", "--nofork", f"--config-file={folder}/bus.conf"])
        until((run / "bus").exists, what="bus de session")

    # --- Services ----------------------------------------------------------------------

    def start(self, name, command):
        log = open(self.folder / f"{name}.log", "ab")
        self.processes[name] = subprocess.Popen(command, env=self.env, stdout=log, stderr=log)

    def start_pipewire(self):
        self.start("pipewire", ["pipewire"])
        until((self.folder / "run/pipewire-0").exists, what="socket de PipeWire")

    def start_wireplumber(self):
        self.start("wireplumber", ["wireplumber"])
        until(lambda: self.state().get("wireplumber"), what="WirePlumber")

    def stop(self, name, how=signal.SIGTERM):
        process = self.processes.pop(name)
        process.send_signal(how)
        process.wait(5)

    def close(self):
        for process in [*self.others, *reversed(self.processes.values())]:
            if process.poll() is None:
                process.kill()
                process.wait()

    # --- hdg-audio ---------------------------------------------------------------------

    def run(self, *arguments, check=True, within=10):
        done = subprocess.run(
            [PROGRAM, *map(str, arguments)], env=self.env, text=True, capture_output=True, timeout=within
        )
        if check:
            assert done.returncode == 0, f"{arguments} : {done.stderr}"
        return done

    def json(self, *arguments, **options):
        return json.loads(self.run("--json", *arguments, **options).stdout)

    def state(self):
        done = self.run("--json", "list", check=False)
        return json.loads(done.stdout) if done.returncode == 0 else {}

    def output(self, name):
        return next((o for o in self.state().get("outputs", []) if name in (o["name"], o["label"])), None)

    def app(self, label):
        return next((a for a in self.state().get("apps", []) if a["label"] == label), None)

    # --- Périphériques et applications ----------------------------------------------------

    def tool(self, *command):
        return subprocess.run(command, env=self.env, text=True, capture_output=True, timeout=10, check=True).stdout

    def plug(self, name, label=None, media_class="Audio/Sink", channels="[ FL FR ]"):
        """Branche un périphérique virtuel."""
        properties = (
            f'{{ factory.name=support.null-audio-sink node.name="{name}" node.description="{label or name}" '
            f"media.class={media_class} audio.position={channels} object.linger=true node.virtual=false }}"
        )
        self.tool("pw-cli", "create-node", "adapter", properties)
        kind = "inputs" if "Source" in media_class else "outputs"
        count = len(channels.split()) - 2

        def ready():
            # Un nœud commence en stéréo, et WirePlumber choisit ensuite le périphérique par défaut.
            found = self.state()[kind]
            node = next((e for e in found if e["name"] == name and len(e["channels"]) == count), None)
            return node if any(e["default"] for e in found) else None

        return until(ready, what=f"périphérique {name}")

    def unplug(self, name):
        state = self.state()
        node = next(e for e in state["outputs"] + state["inputs"] if e["name"] == name)
        self.tool("pw-cli", "destroy", str(node["id"]))

    def sound(self, level=0.5, seconds=60):
        path = self.folder / f"son-{level}.wav"
        if not path.exists():
            rate = 48000
            one = b"".join(
                struct.pack("<hh", int(32767 * level * math.sin(math.tau * 440 * n / rate)), 0) for n in range(rate)
            )
            with wave.open(str(path), "wb") as file:
                file.setnchannels(2)
                file.setsampwidth(2)
                file.setframerate(rate)
                file.writeframes(one * seconds)
        return path

    def play(self, name, title="Concert", level=0.5):
        """Application qui joue un son, à gauche seulement."""
        properties = json.dumps({"application.name": name, "media.name": title, "node.name": name})
        process = subprocess.Popen(
            ["pw-cat", "--playback", "-P", properties, str(self.sound(level))], env=self.env, stderr=subprocess.DEVNULL
        )
        self.others.append(process)
        until(lambda: (self.app(name) or {}).get("device"), what=f"application {name}")
        return process

    def record(self, name):
        properties = json.dumps({"application.name": name, "media.name": "Enregistrement", "node.name": name})
        process = subprocess.Popen(
            ["pw-cat", "--record", "-P", properties, str(self.folder / f"{name}.wav")],
            env=self.env,
            stderr=subprocess.DEVNULL,
        )
        self.others.append(process)
        until(lambda: (self.app(name) or {}).get("device"), what=f"application {name}")
        return process

    def card(self, kind):
        card = Card(self, kind)
        self.others.append(card.process)
        return card

    def bridge(self):
        return Bridge(self)


class Bridge:
    """`hdg-audio bridge`, tel que la fenêtre s'en sert."""

    def __init__(self, lab):
        self.state = {}
        self.states = []
        self.levels = []
        self.notices = []
        self.process = subprocess.Popen(
            [PROGRAM, "bridge"], env=lab.env, text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE
        )
        lab.others.append(self.process)
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        for line in self.process.stdout:
            message = json.loads(line)
            now = time.monotonic()
            if "state" in message:
                self.state = message["state"]
                self.states.append((now, message["state"]))
            elif "levels" in message:
                self.levels.append((now, message["levels"]))
            elif "notice" in message:
                self.notices.append(message["notice"])

    def ask(self, method, **parameters):
        self.process.stdin.write(json.dumps({"method": method, **parameters}) + "\n")
        self.process.stdin.flush()

    def find(self, name, kind="outputs"):
        sound = self.state.get("sound") or {}
        return next((e for e in sound.get(kind, []) if name in (e.get("name"), e["label"])), None)

    def wait(self, condition, **options):
        return until(condition, every=0.02, **options)

    def processor(self):
        """Temps de processeur consommé, en secondes."""
        fields = re.sub(r".*\) ", "", Path(f"/proc/{self.process.pid}/stat").read_text()).split()
        return (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")


@pytest.fixture(scope="session", autouse=True)
def programs():
    missing = [name for name in ("pipewire", "wireplumber", "pw-cat", "dbus-daemon") if not shutil.which(name)]
    assert not missing, f"programmes absents : {missing}"
    build_card()


@pytest.fixture
def bare(tmp_path):
    """Session sans PipeWire."""
    lab = Lab(tmp_path)
    yield lab
    lab.close()


@pytest.fixture
def lab(bare):
    bare.start_pipewire()
    bare.start_wireplumber()
    return bare
