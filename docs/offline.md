# Operating without the internet

The system is designed to keep working when links drop, when the mesh splits, and when the internet is cut entirely.
This page is how to run it that way; the design is in [DATA_SOURCES.md](architecture/DATA_SOURCES.md) and
[MESH_DATA_PLAN](items/18-mesh-data/MESH_DATA_PLAN.md).

## What keeps working

| Situation | Behaviour |
| --- | --- |
| A link drops | Each node keeps its picture and keeps working. Orders to an unreachable asset wait as *Pending* until it is heard, or end *Not delivered* at their deadline |
| The mesh splits | Each side carries on. On heal, nodes exchange digests and settle on one picture; orders and audit agree |
| An asset's node dies | The flight controller flies its armed contingency (loiter, return) on its own |
| The gateway is gone | Operator laptops stand by for perishable sources and fetch them while no store is heard |
| The internet is cut | Nodes run on what they hold, what peers hold, and what a data file brought |

## Cutting the internet on purpose

`--no-internet` on any node refuses every outside fetch. Use it to rehearse a denied environment or to guarantee that
a node only uses data already verified in the mesh.

## Carrying data on a file

Critical data (terrain and other versioned sources) can be exported from any node's database and loaded into another
with no network at all:

```sh
# from node/: an area, as south,west,north,east
cargo run -j 2 -- data export --db asset-1.db --area 30.9,-8.2,31.3,-7.6 --out atlas.c2data
cargo run -j 2 -- data import atlas.c2data --db <node>.db --pki pki
```

Import checks every signature and hash as if the data had arrived over the mesh, and keeps all of it or none. The
receiving node must not be running during import.

## Data held in the mesh

| Option | Effect |
| --- | --- |
| `--terrain-store <dir>` | Hold Copernicus GLO-30 for held regions and make the terrain every other node fetches (needs `--egm2008`) |
| `--store` | Hold every square of each critical edition in force, not only this node's reach: a copy for the mesh |
| `--copies <n>` | How many whole copies the mesh should hold (default 2); fewer raises a Caution alert |
| `--order-gate warn\|refuse` | Whether an order may be given to an asset that doesn't hold its critical data along the route |
| `--no-standby` | Keep an operator node from standing by for perishable sources |

## Degraded links

Each connection has a class, set on its endpoint: `--connect tls/10.0.0.2:7447#radio` (also `#satcom`,
`#cellular`; `#cable` by default).

| Class | Budget below commands |
| --- | --- |
| cable | Unlimited; the only class that moves bulk data (terrain squares) |
| cellular | 20 KB/s |
| radio | 2 KB/s |
| satcom | 200 B/s |

Commands are never queued behind data. Large objects travel in resumable 64 KiB pieces at the lowest priority.

In the console, the **Live / N nodes** popover lists every node with how it is reached and over what class, and each
link can be cut or degraded with the *Good / Lossy / Radio / Cut* presets to rehearse all of the above.
