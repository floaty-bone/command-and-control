# Interoperability

The gateway role connects the mesh to systems outside it. Each bridge respects ownership: data that comes in from
outside is published by the gateway as a workload, and edits from outside arrive as operator overrides, never as
writes over another node's entities.

## TAK (Cursor-on-Target)

The gateway serves the picture to ATAK, WinTAK and iTAK as Cursor-on-Target.

| Option | Effect |
| --- | --- |
| `--cot-tcp 8087` | Serve CoT over TCP on port 8087 (TAK's default). Point a TAK client's server connection at the gateway |
| `--cot-multicast` | Also send the picture to TAK's multicast group `239.2.3.1:6969` every 5 s |

TAK clients report back on the same connection: their own position becomes an entity, and a disposition they set
(marking a track hostile) arrives as an operator override.

Without a TAK device to hand, from `node/`:

```sh
cargo run --example tak_listen   # prints what a TAK client receives
cargo run --example tak_client   # plays one: VIPER walks a circle and marks a track hostile
```

## Lattice

Our data model follows Lattice's (entities with components, tasks with Lattice's lifecycle), so the gateway can
mirror the picture to and from a Lattice environment over its REST API (`PUT /api/v1/entities`, and the
`entities/events` long poll), with disposition overrides going both ways.

```sh
LATTICE_TOKEN=<token> c2-node ... --lattice-url https://<env>.developer.anduril.com
```

For `npm run dev`, set `LATTICE_URL` and `LATTICE_TOKEN`. With no environment, a stand-in serves on
`127.0.0.1:8100` (token `demo`) with three entities of its own and prints what it holds from us every 5 s:

```sh
cargo run --example lattice_mock
```

Where and why the design departs from Lattice is in [ARCHITECTURE.md §12](architecture/ARCHITECTURE.md#12-where-we-diverge-from-lattice).

## History (Parquet and DuckDB)

A gateway started with `--history <dir>` keeps the picture's history as Parquet in `<dir>/<node-id>`.

```sh
cargo run -- history --dir history/gw-1      # rows and time span per table
```

DuckDB queries the files in place:

```sql
select entity_id, count(*) from 'history/gw-1/positions-*.parquet' group by 1;
```

## Live video

Camera assets stream through MediaMTX (WebRTC/WHEP on `:8889`). The demo feeds are ffmpeg placeholders; plugging in a
real camera is described in [media/README.md](../media/README.md).

## Outside data sources

Weather, aviation reports, airfields and other feeds are plugged in by configuration: one TOML file per source in
[node/sources/](../node/sources/), passed with `--sources <dir>`. Tiers, signing and ageing are in
[DATA_SOURCES.md](architecture/DATA_SOURCES.md).

## Your own workloads

Anything that publishes entities or executes tasks is a **workload**: a client of the node's WebSocket API under the
`WORKLOAD` role, written in any language that speaks Protobuf. The simulator (`frontend/sim/main.ts`) is the reference
workload. The schemas are in [proto/](../proto/README.md).
