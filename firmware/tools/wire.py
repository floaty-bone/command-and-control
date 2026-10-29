"""The MCU link in Python: a third implementation of docs/reference/MCU_CONTRACT.md, independent of the C++ and
Rust ones. It made the golden frames (vectors.py) and drives mcu-sitl by hand (fly.py). Standard library only."""

import struct
import zlib

VERSION = 1
HEARTBEAT, SETPOINT, ARM, RESUME, STATE, HEALTH = 0x01, 0x02, 0x03, 0x04, 0x81, 0x82
CONTROLLER, IDENTITY = 0x83, 0x84
CONVERGED, SATURATED, FELL_BACK = 1, 2, 4
HOLD, POSITION, VELOCITY = 0, 1, 2
NONE, LOITER, RETURN, LAND = 0, 1, 2, 3
MODES = {HOLD: "hold", POSITION: "position", VELOCITY: "velocity"}
CONTINGENCIES = {NONE: "none", LOITER: "loiter", RETURN: "return", LAND: "land"}


def cobs(raw: bytes) -> bytes:
    out, block = bytearray(), bytearray()
    for x in raw:
        if x == 0:
            out += bytes([len(block) + 1]) + block
            block = bytearray()
        else:
            block.append(x)
            if len(block) == 254:
                out += bytes([255]) + block
                block = bytearray()
    return bytes(out + bytes([len(block) + 1]) + block)


def uncobs(data: bytes) -> bytes:
    out, i = bytearray(), 0
    while i < len(data):
        code = data[i]
        if code == 0 or i + code > len(data):
            raise ValueError("cobs")
        out += data[i + 1 : i + code]
        i += code
        if code != 255 and i < len(data):
            out.append(0)
    return bytes(out)


def frame(kind: int, session: int, seq: int, body: bytes = b"") -> bytes:
    raw = struct.pack("<BBHI", VERSION, kind, session, seq) + body
    return cobs(raw + struct.pack("<I", zlib.crc32(raw))) + b"\x00"


def heartbeat(node_ms: int) -> bytes:
    return struct.pack("<I", node_ms)


def setpoint(mode, position=(0, 0, 0), velocity=(0, 0, 0), heading=0.0, speed=10.0, valid_ms=1000) -> bytes:
    return struct.pack("<B3f3fffH", mode, *position, *velocity, heading, speed, valid_ms)


def controller(uptime_ms, solve_us_max, iterations, residual, flags, channels) -> bytes:
    return struct.pack("<IHHfB4f", uptime_ms, solve_us_max, iterations, residual, flags, *channels)


def identity(vehicle: str, board: str) -> bytes:
    return vehicle.encode("ascii").ljust(16, b"\x00") + board.encode("ascii").ljust(16, b"\x00")


def decode(data: bytes):
    """One frame's bytes, without the delimiter, as (kind, session, seq, fields), or None if it's bad."""
    try:
        raw = uncobs(data)
    except ValueError:
        return None
    if len(raw) < 12 or struct.unpack("<I", raw[-4:])[0] != zlib.crc32(raw[:-4]):
        return None
    version, kind, session, seq = struct.unpack("<BBHI", raw[:8])
    body = raw[8:-4]
    if version != VERSION:
        return None
    if kind == STATE and len(body) == 40:
        f = struct.unpack("<BBB3f3ffBII", body)
        fields = dict(mode=f[0], contingency=f[1], armed=f[2], position=f[3:6], velocity=f[6:9], heading=f[9],
                      battery=f[10], last_seq=f[11], uptime_ms=f[12])
    elif kind == HEALTH and len(body) == 16:
        f = struct.unpack("<IHHHHHH", body)
        fields = dict(faults=f[0], bad_frame=f[1], bad_version=f[2], out_of_sequence=f[3], out_of_envelope=f[4],
                      solve_us_max=f[5], overruns=f[6])
    elif kind == CONTROLLER and len(body) == 29:
        f = struct.unpack("<IHHfB4f", body)
        fields = dict(uptime_ms=f[0], solve_us_max=f[1], iterations=f[2], residual=f[3], flags=f[4],
                      channels=f[5:9])
    elif kind == IDENTITY and len(body) == 32:
        fields = dict(vehicle=body[:16].rstrip(b"\x00").decode("ascii"),
                      board=body[16:].rstrip(b"\x00").decode("ascii"))
    else:
        return None
    return kind, session, seq, fields
