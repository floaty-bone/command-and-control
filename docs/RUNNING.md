# Running it

One command, from `frontend/`: `npm run dev` starts six nodes, the simulator and the web app together
(`concurrently`): `asset-1` (port 7071, where the simulator publishes the small vehicles), `ops-1` (port 7070, the
browser's), `ops-2` (port 7072, a second operator linked only to ops-1), `gw-1` (port 7073, the group's gateway,
linked to ops-1), and `asset-2` (7074, GOLF-7) and `asset-3` (7075, ALPHA-1), a node per vehicle that carries a
model, each linked to asset-1 and running its own agent; joined by Zenoh on localhost ports 7447 to 7452. It starts MediaMTX on port 8889 for the cameras' live video
(downloaded into `media/bin` on first run; the pictures are ffmpeg placeholders, see `media/mediamtx.yml`). It also builds and starts `mcu-sitl-quadcopter`, BRAVO-2's
flight controller firmware on this PC, on `127.0.0.1:5760`: asset-1 flies BRAVO-2 through it (`--mcu`), checks it
is quadcopter's firmware and logs its controller to `node/logs/mcu-a2.csv`. Building it needs
Visual Studio's Build Tools (or CMake and a compiler elsewhere); without them the rest runs and BRAVO-2's autopilot
shows "No contact".
Open the app with `?node=7072` to be the second operator. It needs `cargo` on the PATH. Each node's database is `node/<node-id>.db`,
and its key and certificate are in `node/pki/`, made on first run by `c2-node pki` (git-ignored; delete the folder for a new CA).

Each separately, in its own terminal; start order doesn't matter, each reconnects:

| Where | Command | What |
| ----- | ------- | ---- |
| `node/` | `cargo run -j 2 -- pki --dir pki --node asset-1:asset --node ops-1:operator --node gw-1:gateway:data` | Keys and certificates, once (`:data`: gw-1 may publish and sign every source; `:data/terrain` would limit it to one) |
| `node/` | `cargo run -j 2 -- --node-id asset-1 --pki pki --port 7071 --db asset-1.db --listen tls/127.0.0.1:7447` | The asset node, which the simulator talks to |
| `node/` | `cargo run -j 2 -- --node-id ops-1 --pki pki --port 7070 --db ops-1.db --listen tls/127.0.0.1:7448 --connect tls/127.0.0.1:7447` | The operator node, which the browser talks to |
| `node/` | `cargo run -j 2 -- --node-id gw-1 --pki pki --port 7073 --db gw-1.db --listen tls/127.0.0.1:7450 --connect tls/127.0.0.1:7448 --history history --cot-tcp 8087` | The gateway (optional), keeping history in `history/gw-1` and serving TAK clients on 8087 |
| `frontend/` | `npm run sim` | The simulation, as a workload |
| `frontend/` | `npm run dev:web` | The web app |
| `frontend/` | `npm run sim:contingency` | The contingency drill, with `npm run dev` running: kills asset-1 mid-mission and checks BRAVO-2 went home by itself |
| `firmware/` | `build.cmd`, then `build\host\mcu-sitl-quadcopter.exe --start-alt 300` | The flight controller's firmware on this PC, flying BRAVO-2 for asset-1, which dials it with `--mcu tcp:127.0.0.1:5760 --mcu-asset a2 --mcu-home 31.0536,-7.9018,5053.4 --mcu-vehicle quadcopter --mcu-log logs/mcu-a2.csv`. With no node, `python tools/fly.py drill` drives it. See [firmware/README.md](../firmware/README.md) |
| `firmware/` | `build\host\budget-quadcopter.exe` | What a vehicle's controller costs: RAM, operations a step, time on this PC, an estimate on candidate STM32s |
| `firmware/` | `python tools/plot.py ../node/logs/mcu-a2.csv` | BRAVO-2's controller log as charts |

A connection's kind of link follows its endpoint: `--connect tls/10.0.0.2:7447#radio` (or `#satcom`, `#cellular`;
`#cable`, the default, when not said), and the same for `--listen`. A node is on its best live connection's class:
only between two nodes on a cable do large objects (terrain squares) move, and on the others everything below
commands keeps to a budget (radio 2 KB/s, satcom 200 B/s, cellular 20 KB/s). The link popover's presets set it for
tests (Radio), and `SetLinkImpairment.impairment.link_class` per node. In the `sim:*` test meshes,
`C2_MESH_LOGS=1` prints every node's log, and `C2_MESH_LOG_DIR=<dir>` writes each to `<dir>/<node>.log`.

The gateway's history is Parquet in `node/history/gw-1`: `cargo run -- history --dir history/gw-1` sums it up, and
DuckDB queries it in place, such as `select entity_id, count(*) from 'history/gw-1/positions-*.parquet' group by 1`.

The gateway serves the picture to TAK clients as Cursor-on-Target on TCP 8087: point ATAK, WinTAK or iTAK at
`127.0.0.1:8087` (or the machine's address), or run `cargo run --example tak_listen` in `node/` to print what they
would get. `--cot-multicast` also sends it to TAK's default multicast group every 5 s. TAK clients report back on
the same connection: `cargo run --example tak_client` plays one, VIPER, walking a circle and marking a track hostile.

The gateway mirrors the picture to a Lattice environment with `--lattice-url <url>` and its token in `LATTICE_TOKEN`
(for `npm run dev`, set `LATTICE_URL` and `LATTICE_TOKEN`). With no environment to hand, `cargo run --example
lattice_mock` in `node/` serves a stand-in on `127.0.0.1:8100` (token `demo`) with three entities of its own, and
prints what it holds from us every 5 s.

ops-1 also runs an agent: `npm run dev` starts ops-1 with `--agent <model>`, and the node starts `c2-agent` beside it,
starts it again if it stops and stops it with itself (NODE_AGENT_PLAN step 1). The model is Claude when `ANTHROPIC_API_KEY` is set (`C2_AGENT_EFFORT` its
effort, default medium), otherwise with the local model, Qwen3.5 4B on Ollama, starting Ollama's server if needed
(`C2_AGENT_MODEL` picks any model: `claude:<model>`, `local:<model>`, `script:<file>`). Ctrl+K opens its panel;
`npm run sim:ask -- "What needs my attention?"` asks it from the terminal. Its transcript and jobs
go to `node/agent/ops-1/`, and its log lines into ops-1's, as `agent:`. `npm run sim:agent` checks it with a scripted model and no key, against an operator
node whose agent seat is free (a test mesh's, or the demo's started without a key).
`npm run sim:audit` gives an order from ops-2, stops it from ops-1, and checks both operators hold the same history.
`npm run sim:delivery` gives FOXTROT-6 orders while it is silent: one due in 8 s ends Not delivered, a Move to waits
as Pending and is delivered as soon as it is heard again (run it in the demo's first 90 s).
`npm run sim:rule` puts a watch zone ahead of the hostile UAV with an air-only rule and checks an asset is sent to
investigate it once, by the rule (`KEEP=1` leaves the zone and rule to look at).
`npm run sim:team` makes a team of BRAVO-2 and GOLF-7, has it search AO in two strips and orbit spaced apart, and
checks each (`C2_NODE_URL` points it at another operator node).
`npm run sim:partition -- --three` cuts ops-2 off, edits the same zone from both operators, reconnects, and checks all
three nodes agree (`C2_OPS2_URL` points it at ops-2).
`npm run sim:partition` cuts the mesh link for 60 s (`-- --seconds N`), edits on the operator side, gives an order
that is held as pending, heals, and checks the order arrives and both nodes agree. `C2_ASSET_URL` points it at the asset node.
`npm run sim:smoke` (add `-- --long` for the 4-minute offline check) tests a running node and simulator from outside.
`cargo run --example rogue -- --connect tcp/127.0.0.1:7450` (in `node/`) sends forged and oversized messages. Against
the demo's TLS links it can't open a session at all; give ops-1 an extra `--listen tcp/127.0.0.1:7450` to watch the
signature checks, and the popover count each one as rejected. It also orders asset-1 about in ops-1's name and prints the refusal.
`npm run revoke -- ops-2` (in `frontend/`) revokes a node for good: the CA's list goes to ops-1 and spreads. To undo
it, delete `node/pki` and the nodes' databases.
`C2_NODE_URL` points the simulator and smoke test at another node; `VITE_C2_NODE_URL` does the same for the browser.

**Critical data on a file, and the internet cut** ([CRITICAL_DATA_PLAN.md](items/19-critical-data/CRITICAL_DATA_PLAN.md)
step 5), in `node/`: `cargo run -j 2 -- data export --db asset-1.db --area 30.9,-8.2,31.3,-7.6 --out atlas.c2data`
writes the signed terrain a node holds over an area (it may be running); `cargo run -j 2 -- data import atlas.c2data
--db <node>.db --pki pki` checks every signature and hash and keeps it all, or refuses the whole file (the node must be
stopped). `--no-internet` on any node refuses every outside fetch. `npm run sim:offline` (in `frontend/`) checks both on
a mesh of its own. `npm run check:terrain` also checks its terrain came signed. `C2_SCRUB_S` and `C2_SCRUB_MBPS` set how
often and how fast held data is checked again; `C2_EDITION_EFFECTIVE_IN_S` delays a new terrain edition, for tests.

**Data held in the mesh** ([MESH_DATA_PLAN.md](items/18-mesh-data/MESH_DATA_PLAN.md)). The demo's operator laptops
stand by for the perishable sources (weather, radar, lightning, hazards): given `--sources`, each fetches those its
certificate may publish while gw-1 isn't heard (`c2-node pki --standby ../node/sources` gives operators those rights;
`--no-standby` takes one out). `--store` has any node hold every square of each critical edition; `--copies N` (2) is
how many whole copies are enough. The demo's asset nodes run a drone's build, with no fetchers and no bridges:
`cargo build -j 2 -p c2-node --no-default-features --features edge --target-dir target/edge` (ensure-node builds it;
`c2-node --version` says `(edge)`); the other role builds are `--features operator`, `store`, and `gateway`, the
default. Checks, in `frontend/`, each on a mesh of its own: `sim:ready`, `sim:holders`, `sim:copies`, `sim:cut`;
`C2_EDGE_BIN=../node/target/edge/debug/c2-node.exe` runs their asset nodes on the edge build. They keep their meshes
in `target/tmp`, never the system's temp folder.

**The planner in its own process** ([PLANNER_PROCESS_PLAN.md](items/20-planner-process/PLANNER_PROCESS_PLAN.md)). Every
node plans routes in a `c2-node planner` process it starts and restarts (its log lines read `planner:`);
`--planner inline` plans in the node's own process, `--planner-mb N` (half the machine's memory by default; 0 none) limits the planner's memory.
`npm run sim:planner` checks the same route both ways, a planner killed mid-plan and one out of memory.
