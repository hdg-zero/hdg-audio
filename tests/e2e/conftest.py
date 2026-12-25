"""Session isolée pour chaque essai."""

import shutil

import pytest
from lab import Lab, build_card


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
