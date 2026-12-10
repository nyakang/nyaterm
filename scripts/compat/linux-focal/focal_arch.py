"""Native focal architecture contracts (also usable with Python 3.8)."""

import platform
from typing import NamedTuple


class Architecture(NamedTuple):
    machine: str
    artifact: str
    deb: str
    elf_machine: int
    interpreter: str
    runtime_lock: str

    @property
    def target(self):
        return self.machine + "-unknown-linux-gnu"


ARCHITECTURES = {
    "x86_64": Architecture("x86_64", "x64", "amd64", 62,
                           "/lib64/ld-linux-x86-64.so.2", "opengl-lock.txt"),
    "aarch64": Architecture("aarch64", "arm64", "arm64", 183,
                            "/lib/ld-linux-aarch64.so.1", "opengl-arm64-lock.txt"),
}


def architecture(machine=None):
    machine = machine or platform.machine()
    try:
        return ARCHITECTURES[machine]
    except KeyError:
        raise ValueError("unsupported focal architecture: " + machine) from None
