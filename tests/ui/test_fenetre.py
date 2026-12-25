"""La fenêtre au clavier et à la souris, large et étroite, et ce qu'il en reste une fois fermée."""

import json
import time

import pytest
from lab import PROGRAM, until

INTERNAL = "alsa_output.simulee.analog-stereo"


def meters(lab):
    nodes = json.loads(lab.tool("pw-dump"))
    return [
        n["info"]["props"]["target.object"]
        for n in nodes
        if n["type"].endswith(":Node") and n["info"]["props"].get("node.name") == "hdg-audio-niveau"
    ]


def test_keyboard(desk, scene):
    desk.open()
    desk.capture("mixeur")
    volume = scene.output(INTERNAL)["volume"]
    desk.keys("Down", "Left", "Left", "+Right")
    until(lambda: scene.output(INTERNAL)["volume"] == volume - 9, what="volume au clavier")
    desk.keys("space")
    until(lambda: scene.output(INTERNAL)["muted"], what="son coupé")
    desk.capture("coupe")
    desk.keys("m")
    until(lambda: not scene.output(INTERNAL)["muted"], what="son rétabli")
    # Firefox change de sortie : D, puis le choix dans la liste.
    desk.keys("Down", "d")
    desk.capture("destination")
    desk.keys("Down", "Down", "Return")
    until(lambda: not scene.app("Firefox")["follows_default"], what="application déplacée")
    desk.keys("Return")
    desk.capture("application")
    desk.keys("Escape", "2")
    desk.capture("sorties")
    desk.keys("Escape")
    assert desk.window.wait(5) == 0


def test_device_details(desk, scene):
    desk.open()
    desk.keys("Down", "Return", "Down", "Down", "Left", "Left")
    until(lambda: scene.output(INTERNAL)["balance"] == -10, what="balance au clavier")
    desk.capture("peripherique")
    desk.keys("3")
    desk.capture("entrees")
    desk.keys("4")
    desk.capture("cartes")
    desk.keys("Down", "Down", "Return")
    desk.capture("bluetooth")
    desk.keys("Down", "Down", "Down", "Return")
    active = lambda: [p["name"] for c in scene.state()["cards"] for p in c["profiles"] if c["bluetooth"] and p["active"]]
    until(lambda: active() == ["headset-head-unit"], what="profil d'appel")


@pytest.mark.parametrize("desk", [(360, 640)], indirect=True)
def test_narrow_window(desk, scene):
    desk.open()
    desk.capture("etroit-mixeur")
    desk.keys("Down", "Down", "Return")
    desk.capture("etroit-application")
    desk.keys("Escape", "2", "Down", "Return")
    desk.capture("etroit-peripherique")


def test_mouse(desk, scene):
    desk.open()
    # La glissière de la première ligne : la piste commence après la barre latérale.
    scene.run("volume", INTERNAL, 20)
    time.sleep(0.8)
    desk.mouse((405, 158), "press", (560, 158), (640, 158))
    time.sleep(1.2)
    desk.capture("souris")
    desk.mouse("release")
    reached = until(lambda: (v := scene.output(INTERNAL)["volume"]) > 60 and v, what="volume à la souris")
    time.sleep(1)
    assert abs(scene.output(INTERNAL)["volume"] - reached) <= 40
    desk.click(228, 134)
    until(lambda: scene.output(INTERNAL)["muted"], what="son coupé à la souris")


def test_only_displayed_levels_are_read(desk, scene):
    desk.open()
    until(lambda: len(meters(scene)) == 4, what="quatre niveaux : deux sorties d'applications, sortie et micro")
    desk.keys("4")
    until(lambda: meters(scene) == [], what="aucun niveau sur la page des cartes")
    desk.keys("1")
    until(lambda: meters(scene), what="niveaux de retour")
    # Sur un autre bureau, la fenêtre n'est plus visible.
    scene.tool("swaymsg", "workspace", "2")
    until(lambda: meters(scene) == [], what="aucun niveau sur un autre bureau")
    scene.tool("swaymsg", "workspace", "1")
    until(lambda: meters(scene), what="niveaux au retour sur le bureau")


def test_window_is_unique_and_leaves_nothing(desk, scene):
    desk.open()
    scene.run("ui")
    time.sleep(0.5)
    assert len(desk.bridges()) == 1
    assert '"app_id": "hdg-audio"' in scene.tool("swaymsg", "-t", "get_tree")
    scene.run("ui", "--toggle")
    assert desk.window.wait(5) == 0
    until(lambda: desk.bridges() == [], what="aucun processus")
    assert meters(scene) == []


def test_outages(desk, scene):
    desk.open()
    desk.keys("Down", "Return")
    scene.stop("wireplumber")
    time.sleep(0.3)
    desk.capture("sans-wireplumber")
    scene.stop("pipewire")
    time.sleep(0.5)
    desk.capture("sans-pipewire")
    scene.start_pipewire()
    scene.start_wireplumber()
    scene.plug("usb", "Enceintes USB")
    until(lambda: meters(scene), what="fenêtre repartie")
    desk.capture("reprise")
    assert desk.window.poll() is None


def test_empty_machine(desk, lab):
    desk.open()
    desk.capture("rien")
    assert PROGRAM
