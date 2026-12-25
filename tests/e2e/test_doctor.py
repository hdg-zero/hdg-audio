"""Diagnostic : chaque commande proposée est exécutée, et doit corriger."""

import json
import os

from lab import PROGRAM, until

INTERNAL = "alsa_output.simulee.analog-stereo"


def diagnose(lab):
    done = lab.run("--json", "doctor", check=False)
    return {check["name"]: check for check in json.loads(done.stdout)}, done.returncode


def apply(lab, fix):
    program, *arguments = fix.split()
    assert program == os.path.basename(PROGRAM)
    lab.run(*arguments)


def problem(lab, name, verdict="error"):
    check = diagnose(lab)[0][name]
    assert check["verdict"] == verdict, check
    return check


def test_services(bare):
    checks, code = diagnose(bare)
    assert code == 1
    assert "systemctl --user" in checks["PipeWire"]["fix"]
    bare.start_pipewire()
    checks, code = diagnose(bare)
    assert checks["PipeWire"]["verdict"] == "ok" and code == 1
    assert checks["WirePlumber"]["fix"] == "systemctl --user enable --now wireplumber"
    assert "pipewire-pulse" in checks["PulseAudio"]["fix"]
    bare.start_wireplumber()
    bare.start("pulse", ["pipewire-pulse"])
    until(lambda: diagnose(bare)[0]["PulseAudio"]["verdict"] == "ok", what="pipewire-pulse")
    assert "✓ WirePlumber" in bare.run("doctor", check=False).stdout


def test_silent_output(lab):
    lab.plug("usb")
    lab.run("mute", "sortie", "on")
    apply(lab, problem(lab, "Sortie")["fix"])
    lab.run("volume", "sortie", 0)
    apply(lab, problem(lab, "Sortie")["fix"])
    assert diagnose(lab)[0]["Sortie"]["verdict"] == "ok"


def test_card_switched_off(lab):
    lab.card("interne")
    until(lambda: lab.output(INTERNAL), what="sortie de la carte")
    lab.run("profile", "alsa_card.simulee", "off")
    until(lambda: not lab.state()["outputs"], what="carte désactivée")
    apply(lab, problem(lab, "Sortie")["fix"])
    until(lambda: lab.output(INTERNAL), what="sortie revenue")


def test_wrong_port(lab):
    card = lab.card("interne")
    until(lambda: lab.output(INTERNAL), what="sortie de la carte")
    card.port("analog-output-headphones", False)
    unplugged = lambda: any(not p["available"] for p in lab.output(INTERNAL)["ports"])
    until(unplugged, what="casque débranché")
    # La carte quitte d'elle-même un port débranché : la panne vient d'un port choisi à la main.
    lab.run("port", INTERNAL, "analog-output-headphones")
    apply(lab, problem(lab, "Sortie")["fix"])
    assert diagnose(lab)[0]["Sortie"]["verdict"] == "ok"


def test_headset_without_microphone(lab):
    lab.card("casque")
    until(lambda: lab.state()["cards"], what="casque")
    apply(lab, problem(lab, "Micro", "warning")["fix"])
    until(lambda: lab.state()["inputs"], what="micro du casque")


def test_apps(lab):
    lab.plug("usb")
    lab.plug("muette")
    lab.run("default", "usb")
    lab.play("mpv")
    assert "atteint la sortie" in diagnose(lab)[0]["Signal"]["detail"]
    lab.run("mute", "mpv", "on")
    apply(lab, problem(lab, "Applications", "warning")["fix"])
    lab.run("move", "mpv", "muette")
    lab.run("mute", "muette", "on")
    apply(lab, problem(lab, "Applications", "warning")["fix"])
    until(lambda: lab.app("mpv")["follows_default"], what="retour à la sortie par défaut")
    assert diagnose(lab)[0]["Applications"]["verdict"] == "ok"


def test_silence_is_noticed(lab):
    lab.plug("usb")
    lab.play("mpv", level=0.0)
    assert "silence" in problem(lab, "Signal", "warning")["detail"]
