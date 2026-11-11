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
    # The route and its guard data (ROUTE_PLANNING_PLAN step 7.1): one upload, id 7, then the MCU saying it holds it.
    ("guard_begin", wire.frame(wire.GUARD_BEGIN, 0x1234, 5,
                               wire.guard_begin(7, 1794268800, 2000, 2, 1, 1, 4, 1, wire.LOST_LINK, 5.0))),
    ("guard_leg", wire.frame(wire.GUARD_LEG, 0x1234, 6,
                             wire.guard_leg(7, wire.MAIN, 1, (1200.5, -350.25, 450.0), 32.5, 380.0))),
    ("guard_fence", wire.frame(wire.GUARD_FENCE, 0x1234, 7,
                               wire.guard_fence(7, 0, wire.KEEP_OUT, wire.HAS_FLOOR | wire.HAS_CEILING | wire.HAS_WINDOW,
                                                0, 4, 100.0, 900.0, 1794270600, 1794277800, (500.0, 250.0), 300.0))),
    ("guard_vertices", wire.frame(wire.GUARD_VERTICES, 0x1234, 8,
                                  wire.guard_vertices(7, 0, [(300.0, 100.0), (700.0, 100.0), (700.0, 400.0),
                                                             (300.0, 400.0)]))),
    ("guard_site", wire.frame(wire.GUARD_SITE, 0x1234, 9,
                              wire.guard_site(7, 0, wire.AIRFIELD, (-2500.0, 4000.0, -120.5), 18.5, 4717.0, 3.875))),
    ("guard_end", wire.frame(wire.GUARD_END, 0x1234, 10, wire.guard_end(7))),
    ("guard_status", wire.frame(wire.GUARD_STATUS, 0x00AB, 11, wire.guard_status(7, 2, 1, 1, 1, 6, 1))),
    # A monitor tripping (step 7.2): fuel to site 0 short of the reserve, diverting; and flying the route on its own.
    ("guard_trip", wire.frame(wire.GUARD_TRIP, 0x00AB, 12,
                              wire.guard_trip(2, wire.FUEL, wire.DIVERT, 0, 7, (850.5, -1200.25, 140.0), 3.5))),
    ("state_route", wire.frame(wire.STATE, 0x00AB, 13, struct.pack("<BBB3f3ffBII", wire.HOLD, wire.ROUTE, wire.RETURN,
                                                                  -400.0, 1250.5, 120.0, 0.0, 12.5, 0.0, 0.0, 41,
                                                                  9, 654321))),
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
