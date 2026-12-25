"""Débranchements, redémarrages, applications éphémères, absence de tout périphérique."""

import subprocess
import threading
import time

from conftest import PROGRAM, until

SPEAKER = "analog-output-speaker"


def ready(bridge):
    bridge.wait(lambda: bridge.states, what="premier état")


def test_nothing_plugged(lab):
    status = lab.json("status")
    assert (status["output"], status["input"], status["apps"]) == (None, None, [])
    assert "aucune" in lab.run().stdout
    for role in ("sortie", "micro"):
        done = lab.run("volume", role, 20, check=False)
        assert done.returncode == 1 and "doctor" in done.stderr


def test_without_pipewire(bare):
    done = bare.run("list", check=False)
    assert done.returncode == 1 and "PipeWire ne répond pas" in done.stderr
    bridge = bare.bridge()
    ready(bridge)
    assert bridge.state["sound"] is None
    bare.start_pipewire()
    bridge.wait(lambda: bridge.state["sound"], what="PipeWire trouvé sans relancer la fenêtre")
    assert bridge.state["sound"]["wireplumber"] is False
    bare.start_wireplumber()
    bridge.wait(lambda: bridge.state["sound"]["wireplumber"], what="WirePlumber vu")


def test_unplugged_during_a_rise(lab):
    card = lab.card("interne")
    until(lambda: lab.state()["outputs"], what="sortie de la carte")
    bridge = lab.bridge()
    sink = bridge.wait(lambda: bridge.find("alsa_output.simulee.analog-stereo"), what="sortie")
    bridge.ask("volume", serial=sink["serial"], to=5)
    until(lambda: card.volumes(SPEAKER)[-1] == 0.05, what="volume bas")
    bridge.ask("watch", serials=[sink["serial"]])
    bridge.ask("volume", serial=sink["serial"], to=150)
    until(lambda: card.volumes(SPEAKER)[-1] > 0.3, every=0.005, what="hausse en cours")
    card.unplug()
    bridge.wait(lambda: not bridge.find("alsa_output.simulee.analog-stereo"), what="sortie disparue")
    bridge.ask("volume", serial=sink["serial"], to=150)
    bridge.wait(lambda: any("disparu" in n for n in bridge.notices), what="explication")
    # La carte revient sous un autre numéro : la hausse interrompue ne reprend pas.
    again = lab.card("interne")
    bridge.wait(lambda: bridge.find("alsa_output.simulee.analog-stereo"), what="sortie revenue")
    time.sleep(0.6)
    assert max(again.volumes(SPEAKER)) < 0.7
    assert bridge.process.poll() is None


def test_pipewire_restarts_during_a_rise(lab):
    lab.plug("usb")
    lab.play("mpv")
    bridge = lab.bridge()
    sink = bridge.wait(lambda: bridge.find("usb"), what="sortie")
    bridge.ask("watch", serials=[sink["serial"]])
    bridge.wait(lambda: bridge.levels, what="niveaux")
    bridge.ask("volume", serial=sink["serial"], to=10)
    bridge.ask("volume", serial=sink["serial"], to=150)
    time.sleep(0.2)
    lab.stop("wireplumber")
    lab.stop("pipewire")
    bridge.wait(lambda: bridge.state["sound"] is None, what="coupure annoncée")
    bridge.ask("volume", serial=sink["serial"], to=100)
    lab.start_pipewire()
    lab.start_wireplumber()
    fresh = lab.plug("usb")
    bridge.wait(lambda: bridge.find("usb"), what="sortie revenue")
    bridge.ask("watch", serials=[fresh["serial"]])
    bridge.ask("volume", serial=fresh["serial"], to=20)
    bridge.wait(lambda: bridge.find("usb")["volume"] == 20, what="réglage après le redémarrage")
    assert bridge.process.poll() is None


def test_wireplumber_restarts(lab):
    lab.plug("usb")
    bridge = lab.bridge()
    bridge.wait(lambda: bridge.find("usb"), what="sortie")
    lab.stop("wireplumber")
    bridge.wait(lambda: not bridge.state["sound"]["wireplumber"], what="arrêt annoncé")
    done = lab.run("default", "usb", check=False)
    assert done.returncode == 1 and "WirePlumber" in done.stderr
    lab.start_wireplumber()
    bridge.wait(lambda: (bridge.find("usb") or {}).get("default"), what="WirePlumber revenu")
    serial = bridge.find("usb")["serial"]
    bridge.ask("default", serial=serial)
    bridge.ask("volume", serial=serial, to=42)
    bridge.wait(lambda: bridge.find("usb")["volume"] == 42, what="réglage après le redémarrage")


def test_short_lived_apps(lab):
    """Des applications apparaissent et disparaissent pendant qu'on règle et mesure tout."""
    lab.plug("usb")
    bridge = lab.bridge()
    bridge.wait(lambda: bridge.find("usb"), what="sortie")
    stop = threading.Event()

    def burst():
        while not stop.is_set():
            subprocess.run(
                ["timeout", "0.12", "pw-cat", "--playback", str(lab.sound())],
                env=lab.env,
                stderr=subprocess.DEVNULL,
            )

    lab.sound()
    bursts = [threading.Thread(target=burst) for _ in range(4)]
    for thread in bursts:
        thread.start()
    seen = set()
    end = time.monotonic() + 5
    while time.monotonic() < end:
        serials = [a["serial"] for a in bridge.state["sound"]["apps"]]
        seen.update(serials)
        bridge.ask("watch", serials=serials)
        for serial in serials:
            bridge.ask("volume", serial=serial, to=60)
            bridge.ask("mute", serial=serial, on=True)
        time.sleep(0.02)
    stop.set()
    for thread in bursts:
        thread.join()
    assert len(seen) > 20
    bridge.wait(lambda: bridge.state["sound"]["apps"] == [], what="plus aucune application")
    assert bridge.process.poll() is None
    assert all("disparu" in n or "volume" in n for n in bridge.notices), bridge.notices


def test_invalid_requests_change_nothing(lab):
    usb = lab.plug("usb")
    bridge = lab.bridge()
    bridge.wait(lambda: bridge.find("usb"), what="sortie")
    bridge.process.stdin.write('pas du JSON\n{"method":"volume"}\n\n')
    bridge.ask("volume", serial=999999, to=10)
    bridge.ask("move", serial=usb["serial"], to=None)
    bridge.wait(lambda: len(bridge.notices) >= 5, what="cinq refus")
    bridge.ask("volume", serial=usb["serial"], to=30)
    bridge.wait(lambda: bridge.find("usb")["volume"] == 30, what="demande valable")


def test_the_last_volume_is_reached_after_closing(lab):
    usb = lab.plug("usb")
    lab.run("volume", "usb", 10)
    bridge = lab.bridge()
    bridge.wait(lambda: bridge.find("usb"), what="sortie")
    bridge.ask("volume", serial=usb["serial"], to=60)
    bridge.process.stdin.close()
    assert bridge.process.wait(5) == 0
    assert lab.output("usb")["volume"] == 60


def test_a_broken_pipe_is_not_a_crash(lab):
    lab.plug("usb")
    done = subprocess.run(
        f"'{PROGRAM}' level sortie --json | head -n 1", shell=True, env=lab.env, capture_output=True, text=True, timeout=10
    )
    assert done.stderr == ""
