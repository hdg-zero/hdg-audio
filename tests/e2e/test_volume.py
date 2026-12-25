"""Volumes : exactitude, balance, progressivité, mémoire de WirePlumber."""

import time

from lab import until

SPEAKER = "analog-output-speaker"


def volume(entry):
    return entry["volume"]


def wpctl(lab, target="@DEFAULT_AUDIO_SINK@"):
    return float(lab.tool("wpctl", "get-volume", str(target)).split()[1])


def reaches(card, wanted):
    """La trace de la carte passe par un tube : elle peut arriver juste après la fin de la commande."""
    until(lambda: abs(card.volumes(SPEAKER)[-1] - wanted) < 0.005, what=f"volume de {wanted} reçu par la carte")


def assert_gradual(volumes, step=0.021):
    """Aucune hausse d'un seul coup : 2 points au plus entre deux volumes reçus par la carte."""
    jumps = [after - before for before, after in zip(volumes, volumes[1:])]
    assert max(jumps, default=0) <= step, f"hausse brusque : {volumes}"


def test_volume_matches_wpctl(lab):
    usb = lab.plug("usb", "Enceintes USB")
    lab.run("volume", "sortie", 35)
    assert wpctl(lab) == 0.35
    lab.run("volume", "sortie", "+7")
    lab.run("volume", "usb", "-2%")
    assert lab.run("volume", "sortie").stdout == "40 %\n"
    assert lab.json("volume", usb["id"], 41)[0]["volume"] == 41
    lab.tool("wpctl", "set-volume", str(usb["id"]), "0.62")
    assert volume(lab.output("usb")) == 62


def test_mute_toggles(lab):
    lab.plug("usb")
    lab.run("mute", "sortie")
    assert "MUTED" in lab.tool("wpctl", "get-volume", "@DEFAULT_AUDIO_SINK@")
    assert lab.run("volume", "sortie").stdout == "100 % (coupé)\n"
    lab.run("mute", "sortie", "on")
    assert lab.output("usb")["muted"]
    assert lab.json("mute", "sortie")[0]["muted"] is False


def test_balance_survives_volume_changes(lab):
    lab.plug("usb")
    lab.run("volume", "sortie", 60)
    lab.run("balance", "sortie", "-50")
    assert [c["volume"] for c in lab.output("usb")["channels"]] == [60, 30]
    for step in ("80", "0", "40"):
        lab.run("volume", "sortie", step)
    state = lab.output("usb")
    assert (state["volume"], state["balance"]) == (40, -50)
    lab.run("balance", "sortie", 0)
    assert [c["volume"] for c in lab.output("usb")["channels"]] == [40, 40]


def test_the_volume_keys_of_the_shell_lose_the_balance(lab):
    """Raison de préférer `hdg-audio volume` à `wpctl` dans les raccourcis : voir docs/limites.md."""
    lab.plug("usb")
    lab.run("volume", "sortie", 60)
    lab.run("balance", "sortie", "-50")
    lab.tool("wpctl", "set-volume", "@DEFAULT_AUDIO_SINK@", "5%+")
    assert lab.output("usb")["balance"] == 0


def test_channels_are_set_one_by_one(lab):
    lab.plug("ampli", channels="[ FL FR RL RR FC LFE ]")
    lab.run("channels", "ampli", "RL=20", "lfe=30")
    assert lab.run("channels", "ampli").stdout == "FL=100 FR=100 RL=20 RR=100 FC=100 LFE=30\n"
    wrong = lab.run("channels", "ampli", "XX=20", check=False)
    assert wrong.returncode == 1 and "FL, FR, RL" in wrong.stderr


def test_a_rise_is_never_abrupt_and_a_fall_is_immediate(lab):
    card = lab.card("interne")
    until(lambda: lab.state()["outputs"], what="sortie de la carte")
    lab.run("volume", "sortie", 20)
    reaches(card, 0.2)
    received = len(card.volumes(SPEAKER))
    start = time.monotonic()
    lab.run("volume", "sortie", 90)
    assert 0.6 < time.monotonic() - start < 1.8
    reaches(card, 0.9)
    rise = [0.2, *card.volumes(SPEAKER)[received:]]
    assert_gradual(rise)
    assert abs(rise[-1] - 0.9) < 0.01
    received = len(card.volumes(SPEAKER))
    lab.run("volume", "sortie", 10)
    reaches(card, 0.1)
    assert card.volumes(SPEAKER)[received:] == [0.1], "une baisse se fait en un seul pas"


def test_every_rise_reaches_its_target(lab):
    """Pendant qu'une carte change, PipeWire répond parfois que rien n'est actif : la hausse s'arrêtait en chemin."""
    card = lab.card("interne")
    for _ in range(15):
        lab.run("volume", "sortie", 20)
        lab.run("volume", "sortie", 45)
        reaches(card, 0.45)


def test_a_drag_to_the_top_is_smoothed(lab):
    card = lab.card("interne")
    until(lambda: lab.state()["outputs"], what="sortie de la carte")
    bridge = lab.bridge()
    sink = bridge.wait(lambda: bridge.find("alsa_output.simulee.analog-stereo"), what="sortie dans la fenêtre")
    bridge.ask("volume", serial=sink["serial"], to=10)
    until(lambda: card.volumes(SPEAKER)[-1] == 0.1, what="volume bas")
    received = len(card.volumes(SPEAKER)) - 1
    for to in (30, 60, 40, 100, 80):
        bridge.ask("volume", serial=sink["serial"], to=to)
        time.sleep(0.05)
    until(lambda: abs(card.volumes(SPEAKER)[-1] - 0.8) < 0.005, what="fin de la hausse")
    time.sleep(0.6)
    assert_gradual(card.volumes(SPEAKER)[received:])
    assert abs(card.volumes(SPEAKER)[-1] - 0.8) < 0.005


def test_someone_else_wins_over_a_rise(lab):
    """Une baisse demandée ailleurs pendant une hausse l'emporte.

    PipeWire ne sait pas refuser une écriture dépassée : une baisse suivie d'un pas dans la même milliseconde
    peut passer inaperçue (environ 1 fois sur 80 ici). La hausse continue alors, toujours progressive.
    """
    card = lab.card("interne")
    bridge = lab.bridge()
    sink = bridge.wait(lambda: bridge.find("alsa_output.simulee.analog-stereo"), what="sortie de la carte")
    lost = 0
    for attempt in range(12):
        bridge.ask("volume", serial=sink["serial"], to=10)
        until(lambda: abs(card.volumes(SPEAKER)[-1] - 0.1) < 0.005, what="volume bas")
        time.sleep(0.05)
        bridge.ask("volume", serial=sink["serial"], to=100)
        until(lambda: card.volumes(SPEAKER)[-1] > 0.25, every=0.002, what="hausse en cours")
        time.sleep(attempt * 0.0017)
        lab.tool("wpctl", "set-volume", str(sink["id"]), "0.05")
        time.sleep(0.15)
        lost += wpctl(lab) != 0.05
    assert lost <= 2


def test_wireplumber_remembers(lab):
    """Volume, balance, port, profil, défaut et destination reviennent sans que hdg-audio tourne."""
    lab.card("interne")
    lab.plug("usb", "Enceintes USB")
    sink = "alsa_output.simulee.analog-stereo"
    until(lambda: lab.output(sink), what="sortie de la carte")
    lab.play("mpv")
    lab.run("default", sink)
    lab.run("port", sink, "analog-output-headphones")
    lab.run("volume", sink, 33)
    lab.run("balance", sink, 40)
    lab.run("move", "mpv", "usb")
    lab.run("volume", "mpv", 70)
    # WirePlumber regroupe ses écritures.
    time.sleep(1.5)
    lab.stop("wireplumber")
    lab.start_wireplumber()
    until(lambda: (lab.output(sink) or {}).get("default"), what="sortie par défaut retrouvée")
    state = until(lambda: (o := lab.output(sink)) and o["volume"] == 33 and o, what="volume retrouvé")
    assert state["balance"] == 40
    assert next(p["name"] for p in state["ports"] if p["active"]) == "analog-output-headphones"
    usb = lab.output("usb")["serial"]
    until(lambda: (lab.app("mpv") or {}).get("device") == usb, what="destination retrouvée")
    assert lab.app("mpv")["volume"] == 70
    files = [p.name for p in lab.folder.rglob("*") if "hdg-audio" in p.name]
    assert files == [], "hdg-audio n'écrit aucun réglage"
