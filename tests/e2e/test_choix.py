"""Sortie par défaut, déplacement, profils, ports, Bluetooth."""

from conftest import until

INTERNAL = "alsa_output.simulee.analog-stereo"


def default(lab, kind="outputs"):
    return next((e["name"] for e in lab.state()[kind] if e["default"]), None)


def profile(card):
    return next(p["name"] for p in card["profiles"] if p["active"])


def test_default_output_and_input(lab):
    for name in ("a", "b"):
        lab.plug(name)
        lab.plug(f"micro-{name}", media_class="Audio/Source/Virtual")
    for name in ("a", "b"):
        assert lab.json("default", name)[0]["default"] is True
        assert default(lab) == name
        lab.run("default", f"micro-{name}")
        assert default(lab, "inputs") == f"micro-{name}"
    status = lab.json("status")
    assert (status["output"]["name"], status["input"]["name"]) == ("b", "micro-b")


def test_an_app_moves_and_comes_back(lab):
    first, second = lab.plug("a"), lab.plug("b")
    lab.run("default", "a")
    lab.play("mpv")
    assert lab.app("mpv")["device"] == first["serial"]
    moved = lab.json("move", "mpv", "b")[0]
    assert (moved["device"], moved["follows_default"]) == (second["serial"], False)
    # Une application déplacée ne suit plus la sortie par défaut…
    lab.run("default", "b")
    lab.run("move", "mpv", "a")
    lab.run("default", "a")
    lab.run("default", "b")
    assert lab.app("mpv")["device"] == first["serial"]
    # … jusqu'à ce qu'on le lui demande.
    lab.run("move", "mpv", "default")
    until(lambda: lab.app("mpv")["device"] == second["serial"], what="retour à la sortie par défaut")


def test_a_recording_changes_microphone(lab):
    lab.plug("a", media_class="Audio/Source/Virtual")
    other = lab.plug("b", media_class="Audio/Source/Virtual")
    lab.plug("sortie-c")
    lab.run("default", "a")
    lab.record("arecord")
    assert lab.json("move", "arecord", "b")[0]["device"] == other["serial"]
    lab.play("mpv")
    refused = lab.run("move", "mpv", "b", check=False)
    assert refused.returncode == 1 and "va vers une sortie" in refused.stderr


def test_all_streams_of_an_app_act_together(lab):
    lab.plug("a")
    lab.play("Firefox", "Concert")
    lab.play("Firefox", "Entretien")
    until(lambda: len(lab.state()["apps"]) == 2, what="deux flux")
    lab.run("volume", "firefox", 30)
    assert {a["volume"] for a in lab.state()["apps"]} == {30}
    lab.run("volume", "entretien", 50)
    assert sorted(a["volume"] for a in lab.state()["apps"]) == [30, 50]


def test_ports_keep_their_own_volume(lab):
    lab.card("interne")
    until(lambda: lab.output(INTERNAL), what="sortie de la carte")
    lab.run("port", INTERNAL, "analog-output-headphones")
    lab.run("volume", INTERNAL, 25)
    lab.run("port", INTERNAL, "Haut-parleurs")
    lab.run("volume", INTERNAL, 60)
    lab.run("port", INTERNAL, "analog-output-headphones")
    until(lambda: lab.output(INTERNAL)["volume"] == 25, what="volume du casque")
    assert "analog-output-headphones" in lab.run("port", INTERNAL).stdout


def test_card_profiles(lab):
    card = lab.card("interne")
    until(lambda: lab.output(INTERNAL), what="sortie de la carte")
    refused = lab.run("profile", "alsa_card.simulee", "output:hdmi-stereo", check=False)
    assert refused.returncode == 1 and "rien n'est branché" in refused.stderr
    card.profile("output:hdmi-stereo", True)
    until(
        lambda: next(p for p in lab.state()["cards"][0]["profiles"] if "hdmi" in p["name"])["available"],
        what="écran branché",
    )
    changed = lab.json("profile", "alsa_card.simulee", "output:hdmi-stereo")[0]
    assert profile(changed) == "output:hdmi-stereo"
    until(lambda: any("hdmi" in o["name"] for o in lab.state()["outputs"]), what="sortie HDMI")
    lab.run("profile", "alsa_card.simulee", "off")
    until(lambda: not lab.state()["outputs"], what="carte désactivée")


def test_bluetooth_profile_and_codec(lab):
    lab.card("casque")
    until(lambda: lab.state()["cards"], what="casque")
    names = [p["label"] for p in lab.state()["cards"][0]["profiles"]]
    assert names[1:] == [
        "Haute fidélité · LDAC",
        "Appel avec micro · mSBC",
        "Haute fidélité · SBC",
        "Haute fidélité · AAC",
        "Appel avec micro · CVSD",
    ]
    assert lab.state()["inputs"] == []
    lab.run("profile", "Casque de salon", "headset-head-unit")
    until(lambda: lab.state()["inputs"], what="micro du casque")
    lab.run("profile", "Casque de salon", "a2dp-sink-aac")
    until(lambda: not lab.state()["inputs"], what="retour en haute fidélité")
    assert profile(lab.state()["cards"][0]) == "a2dp-sink-aac"


def test_unknown_targets_are_refused(lab):
    lab.plug("casque-a")
    lab.plug("casque-b")
    for command in (["volume", "absent", 10], ["default", "casque"], ["profile", "casque", "off"], ["volume", "micro"]):
        done = lab.run(*command, check=False)
        assert (done.returncode, done.stdout) == (1, ""), command
        assert done.stderr.startswith("hdg-audio : ")
    assert lab.run("volume", "sortie", "200", check=False).returncode == 2
