"""Writes firmware/contract/vectors.txt, the golden frames both sides are tested against. Run it only when the
contract changes, then update the values table in docs/reference/MCU_CONTRACT.md and both test suites."""

import pathlib
import struct

import wire

VECTORS = [
    ("heartbeat", wire.frame(wire.HEARTBEAT, 0x1234, 1, wire.heartbeat(1000))),
    ("setpoint", wire.frame(wire.SETPOINT, 0x1234, 2,
                            wire.setpoint(wire.POSITION, (100.5, -20.25, 120.0), heading=90.0, speed=15.0, valid_ms=500))),
    ("arm_return", wire.frame(wire.ARM, 0x1234, 3, bytes([wire.RETURN]))),
    ("resume", wire.frame(wire.RESUME, 0x1234, 4)),
    ("state", wire.frame(wire.STATE, 0x00AB, 7, struct.pack("<BBB3f3ffBII", wire.POSITION, wire.NONE, wire.RETURN,
                                                            1.5, 2.5, 30.0, 0.25, -0.5, 0.0, 45.0, 82, 2, 123456))),
    ("health", wire.frame(wire.HEALTH, 0x00AB, 8, struct.pack("<IHHHHHH", 0b10010, 1, 2, 3, 4, 850, 0))),
    ("controller", wire.frame(wire.CONTROLLER, 0x00AB, 9, wire.controller(123456, 850, 12, 0.03125,
                                                                          wire.CONVERGED | wire.SATURATED,
                                                                          (12.5, 8.0, 3.75, 0.0)))),
    ("identity", wire.frame(wire.IDENTITY, 0x00AB, 10, wire.identity("quadcopter", "nucleo-g474re"))),
]

HEADER = """\
# Golden frames for the MCU link, as sent on the wire (COBS-encoded, delimiter included), one per line: name hex.
# The values behind each one are in docs/reference/MCU_CONTRACT.md. Both firmware/tests and node/c2-node's
# tests encode those values and must produce exactly these bytes, and decode these bytes back to them.
# Made by an independent Python implementation, not by either side: firmware/tools/vectors.py.
"""

if __name__ == "__main__":
    out = pathlib.Path(__file__).resolve().parent.parent / "contract" / "vectors.txt"
    out.write_text(HEADER + "".join(f"{name} {data.hex()}\n" for name, data in VECTORS), newline="\n")
    print(f"wrote {out}")
