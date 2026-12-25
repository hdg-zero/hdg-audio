"""Niveaux sonores : justes, sans effet sur le reste, et lus seulement quand ils sont affichés."""

import json
import time

from conftest import until


def meters(lab):
    """Flux de mesure ouverts dans PipeWire, tous programmes confondus."""
    nodes = json.loads(lab.tool("pw-dump"))
    props = [n.get("info", {}).get("props", {}) for n in nodes if n["type"].endswith(":Node")]
    return [p for p in props if p.get("node.name") == "hdg-audio-niveau"]


def peak(bridge, serial, since=0.0):
    """Maximum par canal depuis un instant."""
    rows = [levels[str(serial)] for at, levels in bridge.levels if at >= since and str(serial) in levels]
    return [max(channel) for channel in zip(*rows)] if rows else []


def test_levels_are_exact_per_channel(lab):
    lab.plug("usb")
    bridge = lab.bridge()
    lab.play("mpv", level=0.125)  # −18 dB, soit 50 % sur l'échelle des volumes, à gauche seulement
    app = bridge.wait(lambda: bridge.find("mpv", "apps"), what="application")
    sink = bridge.wait(lambda: bridge.find("usb"), what="sortie")
    bridge.ask("watch", serials=[app["serial"], sink["serial"]])
    for serial in (app["serial"], sink["serial"]):
        left, right = bridge.wait(lambda: peak(bridge, serial) if max(peak(bridge, serial) or [0]) else 0, what="niveau")
        time.sleep(0.3)
        left, right = peak(bridge, serial)
        assert abs(left - 0.5) < 0.02 and right < 0.02, (left, right)


def test_levels_are_only_read_while_displayed(lab):
    usb = lab.plug("usb")
    lab.play("mpv")
    bridge = lab.bridge()
    bridge.wait(lambda: bridge.find("usb"), what="sortie")
    time.sleep(0.3)
    assert meters(lab) == [] and bridge.levels == []
    bridge.ask("watch", serials=[usb["serial"]])
    until(lambda: len(meters(lab)) == 1, what="mesure ouverte")
    bridge.ask("watch", serials=[])
    until(lambda: meters(lab) == [], what="mesure fermée")
    seen = len(bridge.levels)
    time.sleep(0.4)
    assert len(bridge.levels) == seen
    bridge.ask("watch", serials=[usb["serial"]])
    until(lambda: meters(lab), what="mesure rouverte")
    bridge.process.stdin.close()
    bridge.process.wait(5)
    until(lambda: meters(lab) == [], what="plus rien après la fermeture")


def test_meters_are_invisible_and_leave_outputs_asleep(lab):
    usb = lab.plug("usb")
    bridge = lab.bridge()
    bridge.wait(lambda: bridge.find("usb"), what="sortie")
    bridge.ask("watch", serials=[usb["serial"]])
    until(lambda: meters(lab), what="mesure ouverte")
    time.sleep(0.5)
    state = lab.state()
    assert state["apps"] == [] and bridge.state["sound"]["apps"] == []
    assert state["outputs"][0]["running"] is False, "mesurer une sortie inutilisée ne la réveille pas"


def test_the_level_of_a_recording_is_the_one_of_its_microphone(lab):
    lab.plug("source", media_class="Audio/Source/Virtual")
    bridge = lab.bridge()
    lab.record("arecord")
    app = bridge.wait(lambda: bridge.find("arecord", "apps"), what="enregistrement")
    bridge.ask("watch", serials=[app["serial"]])
    until(lambda: meters(lab), what="mesure ouverte")
    source = lab.state()["inputs"][0]["serial"]
    assert meters(lab)[0]["target.object"] in (source, str(source))


def test_a_vanished_target_is_not_replaced(lab):
    usb = lab.plug("usb")
    lab.plug("autre")
    lab.run("default", "autre")
    lab.play("mpv")
    bridge = lab.bridge()
    bridge.wait(lambda: bridge.find("usb"), what="sortie")
    bridge.ask("watch", serials=[usb["serial"]])
    until(lambda: meters(lab), what="mesure ouverte")
    lab.unplug("usb")
    bridge.wait(lambda: not bridge.find("usb"), what="sortie disparue")
    time.sleep(0.4)
    assert meters(lab) == []
    assert max(peak(bridge, usb["serial"]) or [0]) == 0, "le niveau d'une autre sortie s'est affiché"


def test_an_idle_window_costs_nothing(lab):
    usb = lab.plug("usb")
    bridge = lab.bridge()
    bridge.wait(lambda: bridge.find("usb"), what="sortie")
    bridge.ask("watch", serials=[usb["serial"]])
    time.sleep(0.5)
    before, lines = bridge.processor(), len(bridge.levels) + len(bridge.states)
    time.sleep(3)
    assert bridge.processor() - before <= 0.02
    assert len(bridge.levels) + len(bridge.states) == lines


def test_level_command(lab):
    lab.plug("usb")
    lab.play("mpv")
    rows = [json.loads(line) for line in lab.run("--json", "level", "sortie", "--seconds", 1).stdout.splitlines()]
    assert 15 <= len(rows) <= 30
    assert max(max(row["levels"]) for row in rows) in range(78, 81)
