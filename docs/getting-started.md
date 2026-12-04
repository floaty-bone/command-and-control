# Getting started

From a fresh clone to the full demo (six nodes, a flight controller, live video, the simulator and the console) on
one machine.

## Prerequisites

| Needed | Version | Why |
| --- | --- | --- |
| [Rust](https://rustup.rs) | stable, edition 2024 | Builds the nodes. `cargo` must be on the `PATH` |
| [Node.js](https://nodejs.org) | 22 or newer | The console, the simulator and the launchers |
| Visual Studio Build Tools (Windows), or CMake and a C++20 compiler | | *Optional.* The flight controller. Without it, BRAVO-2's autopilot shows *No contact* and everything else runs |
| `ffmpeg` on the `PATH` | | *Optional.* The placeholder video feeds |
| [Ollama](https://ollama.com), or an `ANTHROPIC_API_KEY` | | *Optional.* The agent |

Plan for about 8 GB of free memory for the full demo, and a few GB of disk for the first build.

## Run the demo

```sh
git clone https://github.com/floaty-bone/command-and-control.git
cd command-and-control/frontend
npm install
npm run dev
```

The first run builds the node (several minutes), makes a private CA and a certificate for each node in `node/pki/`,
downloads MediaMTX into `media/bin/`, then starts everything together. Later starts take seconds.

Open **http://localhost:5173**.

## A tour of the console

```
┌──────────────────────────────── top bar: Simulated · Alerts · Tasks · Live / 6 nodes ───────────────────────────┐
│ rail │ panel: Assets, Tracks,     │              the map (3D globe, terrain)               │ inspector:          │
│      │ Zones, Alerts, Tasks,      │                                                        │ whatever is         │
│      │ Agent                      │                                                        │ selected            │
└──────┴────────────────────────────┴────────────────────────────────────────────────────────┴─────────────────────┘
```

- **The rail** on the left switches the panel: Assets, Tracks (with signals and points), Zones, Alerts, Tasks, Agent.
- **The map** shows assets in blue with altitude stems, tracks as diamonds, zones (keep-out red, watch yellow),
  sensor footprints and routes. *Terrain* and *Satellite* switch the basemap; the layers button adds airports,
  flight weather and weather fields.
- **The inspector** on the right shows whatever is selected: video, retasking, the current order, diverts,
  performance, identity, activity.
- **The top bar** counts alerts and tasks; **Live / 6 nodes** opens the mesh: every node, how it is reached, and
  controls to cut or degrade each link.

## Things to try

1. **Give an order.** Select GOLF-7 in Assets and pick an order under *Retask* in the inspector (Move to, Orbit,
   Search, Investigate, Hold, Return to base); follow it in Tasks.
2. **Talk to the agent.** Press **Ctrl+K** and ask *"What needs my attention right now?"*.
3. **Draw a keep-out.** In Zones, press **+** and draw on the map; orders are planned around it.
4. **Cut a link.** Open **Live / 6 nodes**, cut asset-1, give it an order: it waits as *Pending* and is delivered when
   you restore the link.
5. **Be the second operator.** Open http://localhost:5173/?node=7072 in another window: ops-2 sees the same picture
   through ops-1.

## Running parts separately

Every part can be started on its own, in any order; each reconnects. The commands for each node, the flight
controller and the drills are in [RUNNING.md](RUNNING.md), and every node option is in the
[CLI reference](reference/cli.md).

## Troubleshooting

| Symptom | Cause and fix |
| --- | --- |
| The first `npm run dev` takes a long time | The node and its dependencies are building (optimised, see `node/Cargo.toml`). It is cached afterwards |
| Nodes stop, or the machine slows down | Six nodes, three agents and a local model are heavy. Close other apps, or run without the agent's local model by setting `ANTHROPIC_API_KEY` |
| `LNK1108: cannot write file` (Windows) | The system drive is full: the linker writes temporary files there. Free space, or set `TMP`/`TEMP` to another drive |
| BRAVO-2's autopilot shows *No contact* | The flight controller wasn't built: install Visual Studio's Build Tools, or CMake and a compiler |
| No video in the inspector | `ffmpeg` is not on the `PATH`, so the placeholder feeds don't start |
| Start over with fresh keys | Stop the demo and delete `node/pki/`; delete `node/*.db` to clear each node's state |
