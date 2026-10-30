"""Stack use on the board, from the .su files GCC writes with -fstack-usage: the biggest frames, and the deepest
path through one control cycle (loop → vehicle step → controller → MPC → one axis's solve, then the link's encode).

  python tools/stack.py build/quadcopter-stm32h743vit
"""

import pathlib
import re
import sys

# The control cycle's deepest call chain, outermost first. Each link is one or more substrings of the names GCC
# writes, template arguments left out: the shared MPC's and the dummy's.
CHAIN = [
    ("firmware_main",),
    ("Autopilot::step",),
    ("Mpc::step",),
    ("AxisMpc::solve", "Mpc::Axis::solve"),
]
# Called from Autopilot::step beside the controller, not under it: the deeper of the two counts.
BESIDE = [("Autopilot::send",), ("encode",), ("cobs_encode",)]


def without_templates(name: str) -> str:
    while True:
        shorter = re.sub(r"<[^<>]*>", "", name)
        if shorter == name:
            return name
        name = shorter


def frames(build: pathlib.Path):
    for su in build.rglob("*.su"):
        for line in su.read_text(errors="replace").splitlines():
            parts = line.split("\t")
            if len(parts) >= 3 and parts[1].isdigit():
                # file:line:column:function, where the file may start with a drive and the function holds "::".
                where = re.search(r":\d+:\d+:(.*)$", parts[0])
                name = where.group(1) if where else parts[0]
                yield name, int(parts[1]), parts[2]


def deepest(table, links):
    return sum(max((b for n, b, _ in table if any(w in without_templates(n) for w in link)), default=0)
               for link in links)


if __name__ == "__main__":
    build = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else "build/quadcopter-stm32h743vit")
    table = list(frames(build))
    if not table:
        sys.exit(f"no .su files under {build}: build with -fstack-usage first")
    print("largest stack frames:")
    for name, size, kind in sorted(table, key=lambda t: -t[1])[:10]:
        print(f"  {size:6d} B  {kind:<8}  {name}")
    control = deepest(table, CHAIN)
    beside = deepest(table, CHAIN[:2] + BESIDE)
    print(f"deepest control cycle, estimated: {max(control, beside)} B "
          f"(through the MPC {control} B, through sending {beside} B), plus interrupts")
