"""Draws a controller log (c2-node --mcu-log, ten rows a second) as charts: how long each step took against the
cycle, how many iterations, how far from converged, and the vehicle's four channels, with the stretches where the
controller didn't converge or the autopilot fell back shaded.

  python tools/plot.py ../node/logs/mcu-a2.csv              # writes mcu-a2.png beside it
  python tools/plot.py ../node/logs/mcu-a2.csv --minutes 5  # the last five minutes only
  python tools/plot.py ../node/logs/mcu-a2.csv --show       # in a window instead

Needs matplotlib.
"""

import argparse
import csv
import pathlib
import sys

CYCLE_US = 20_000  # The autopilot's 50 Hz loop.


def load(path: pathlib.Path, minutes: float | None):
    with path.open(newline="") as f:
        rows = list(csv.DictReader(f))
    if not rows:
        sys.exit(f"{path}: no reports yet")
    if minutes:
        end = int(rows[-1]["unix_ms"])
        rows = [r for r in rows if end - int(r["unix_ms"]) <= minutes * 60_000]
    return rows


def spans(t, flags):
    """The (start, end) times where flags is true, for shading."""
    out, start = [], None
    for x, on in zip(t, flags):
        if on and start is None:
            start = x
        if not on and start is not None:
            out.append((start, x))
            start = None
    if start is not None:
        out.append((start, t[-1]))
    return out


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("log", type=pathlib.Path)
    ap.add_argument("--minutes", type=float, help="only the last this many minutes")
    ap.add_argument("--show", action="store_true", help="open a window rather than write a PNG")
    args = ap.parse_args()

    import matplotlib

    if not args.show:
        matplotlib.use("Agg")
    import matplotlib.pyplot as plt

    rows = load(args.log, args.minutes)
    t0 = int(rows[0]["unix_ms"])
    t = [(int(r["unix_ms"]) - t0) / 1000.0 for r in rows]
    # Where the node heard nothing for over a second, the lines break rather than join across.
    gap = [i > 0 and t[i] - t[i - 1] > 1.0 for i in range(len(t))]

    def col(k, kind=float):
        return [float("nan") if g else kind(r[k]) for r, g in zip(rows, gap)]
    vehicles = sorted({r["vehicle"] for r in rows if r["vehicle"]})
    boards = sorted({r["board"] for r in rows if r["board"]})

    fig, axes = plt.subplots(4, 1, sharex=True, figsize=(11, 9), constrained_layout=True)
    title = f"{', '.join(vehicles) or 'unknown firmware'} on {', '.join(boards) or '?'}: {len(rows)} reports, {t[-1]:.0f} s"
    fig.suptitle(title)

    solve = col("solve_us_max", int)
    peak = max(x for x in solve if x == x)
    axes[0].plot(t, solve, lw=0.8)
    axes[0].set_ylabel("slowest step (µs)")
    if peak > CYCLE_US / 4:
        axes[0].axhline(CYCLE_US, ls="--", c="r", lw=0.8, label="the 20 ms cycle")
        axes[0].legend(loc="upper right")

    axes[1].plot(t, col("iterations", int), lw=0.8)
    axes[1].set_ylabel("iterations")

    residual = col("residual")
    axes[2].plot(t, residual, lw=0.8)
    if any(x > 0 for x in residual):
        axes[2].set_yscale("log")
    axes[2].set_ylabel("residual")

    for i in range(4):
        values = col(f"ch{i}")
        if any(v for v in values if v == v):
            axes[3].plot(t, values, lw=0.8, label=f"ch{i}")
    axes[3].set_ylabel("channels")
    axes[3].set_xlabel("seconds")
    if axes[3].lines:
        axes[3].legend(loc="upper right")

    for ax in axes:
        for a, b in spans(t, [r["converged"] == "0" for r in rows]):
            ax.axvspan(a, b, color="orange", alpha=0.25, lw=0)
        for a, b in spans(t, [r["fell_back"] == "1" for r in rows]):
            ax.axvspan(a, b, color="red", alpha=0.3, lw=0)
        ax.grid(alpha=0.3)
    axes[0].set_title("orange: not converged · red: fell back on the proportional controller", fontsize=9)

    if args.show:
        plt.show()
    else:
        out = args.log.with_suffix(".png")
        fig.savefig(out, dpi=110)
        print(f"wrote {out}")


if __name__ == "__main__":
    main()
