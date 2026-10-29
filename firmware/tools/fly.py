"""Plays the node against mcu-sitl, until the real node can (HARDWARE_PLAN.md step 4).

  python fly.py goto E N U     heartbeat, and fly to a point (metres east, north, up from home)
  python fly.py box            take off and fly a 100 m box at 40 m, then land at home
  python fly.py drill          take off, fly out, go silent for 5 s, come back, resume, fly home

It prints the MCU's State once a second. Ctrl+C stops it, which the MCU sees as the heartbeat stopping.
"""

import random
import socket
import sys
import time

import wire


class Node:
    def __init__(self, port=5760):
        self.sock = socket.create_connection(("127.0.0.1", port))
        self.sock.setblocking(False)
        self.session = random.randint(1, 0xFFFF)
        self.seq = 0
        self.start = time.monotonic()
        self.buf = b""
        self.state = None
        self.health = None
        self.silent = False
        self.next_print = 0.0

    def send(self, kind, body=b""):
        self.seq += 1
        self.sock.sendall(wire.frame(kind, self.session, self.seq, body))

    def run(self, seconds, setpoint=None):
        """Heartbeat at 10 Hz (unless silent) and the setpoint, if any, at 5 Hz, for this long."""
        end = time.monotonic() + seconds
        tick = 0
        while time.monotonic() < end:
            if not self.silent:
                self.send(wire.HEARTBEAT, wire.heartbeat(int((time.monotonic() - self.start) * 1000)))
                if setpoint and tick % 2 == 0:
                    self.send(wire.SETPOINT, setpoint)
            self.read()
            tick += 1
            time.sleep(0.1)

    def read(self):
        try:
            self.buf += self.sock.recv(4096)
        except BlockingIOError:
            pass
        *frames, self.buf = self.buf.split(b"\x00")
        for data in frames:
            decoded = wire.decode(data) if data else None
            if decoded and decoded[0] == wire.STATE:
                self.state = decoded[3]
            elif decoded and decoded[0] == wire.HEALTH:
                self.health = decoded[3]
        now = time.monotonic()
        if self.state and now >= self.next_print:
            self.next_print = now + 1.0
            s = self.state
            e, n, u = s["position"]
            speed = sum(v * v for v in s["velocity"]) ** 0.5
            contingency = "" if s["contingency"] == wire.NONE else f"  CONTINGENCY {wire.CONTINGENCIES[s['contingency']]}"
            faults = self.health["faults"] if self.health else 0
            print(f"{now - self.start:6.1f} s  {wire.MODES[s['mode']]:<8}  e {e:7.1f}  n {n:7.1f}  u {u:6.1f}"
                  f"  {speed:5.1f} m/s  bat {s['battery']:3d}%  faults {faults:#04x}"
                  f"{'  (node silent)' if self.silent else ''}{contingency}", flush=True)


def drill(node):
    print("-- take off and fly out")
    node.run(25, wire.setpoint(wire.POSITION, (150, 100, 40), speed=12))
    print("-- the node goes silent")
    node.silent = True
    node.run(5)
    print("-- the node is back: the vehicle keeps returning")
    node.silent = False
    node.run(15)
    print("-- resume, and land at home")
    node.send(wire.RESUME)
    node.run(25, wire.setpoint(wire.POSITION, (0, 0, 0), speed=8))


def box(node):
    for corner in [(0, 0, 40), (100, 0, 40), (100, 100, 40), (0, 100, 40), (0, 0, 40), (0, 0, 0)]:
        print(f"-- to {corner}")
        node.run(16, wire.setpoint(wire.POSITION, corner, speed=12))


if __name__ == "__main__":
    if len(sys.argv) >= 2 and sys.argv[1] == "drill":
        drill(Node())
    elif len(sys.argv) >= 2 and sys.argv[1] == "box":
        box(Node())
    elif len(sys.argv) == 5 and sys.argv[1] == "goto":
        point = tuple(float(x) for x in sys.argv[2:5])
        Node().run(float("inf"), wire.setpoint(wire.POSITION, point, speed=10))
    else:
        print(__doc__)
