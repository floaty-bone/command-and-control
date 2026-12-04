# node

The Rust workspace: the node every computer in the system runs, its route planner, its weather engine and its agent.

| Crate | Kind | What it is |
| --- | --- | --- |
| [`c2-node`](c2-node) | binary + library | The node: entity store, tasks, replication over Zenoh, mutual TLS and signing, the client API (WebSocket and HTTP), fusion, alerts, rules, data sources and editions, the flight-controller link, the gateway's bridges and history |
| [`c2-route`](c2-route) | library | Route planning: vehicle performance models, 4D constraints, terrain masking, reach and diverts, the route check, a time-dependent multi-label A* search, MINCO refinement. Plain data, no I/O |
| [`c2-wx`](c2-wx) | library | Weather tiles: the compact 4D grid a node holds for its reach, and how to sample it. Plain arithmetic, no I/O |
| [`c2-agent`](c2-agent) | binary | The agent a node runs beside it: Claude, a local model, or a script, with tools over the node's API and authority from its qualification card |

## Build and run

```sh
cargo build -j 2                       # all crates; the node with its default (gateway) features
cargo run -j 2 -- --help               # every option; see docs/reference/cli.md
cargo test --workspace                 # unit and integration tests
cargo clippy --workspace --all-targets
```

Dependencies are optimised even in dev builds (see `Cargo.toml`): the planner and tile decoding are unusable at
`opt-level 0`. The first build takes a while; later ones are incremental.

## Role builds

One binary, several roles. The role a node plays comes from its certificate; features decide what is compiled in.

| Build | Features | Has |
| --- | --- | --- |
| Gateway (default) | `gateway` = `fetch` + `bridges` | Everything: outside data, TAK and Lattice bridges, Parquet history |
| Operator | `operator` = `fetch` | Outside data, no bridges or history |
| Store | `store` = `fetch` | Outside data for holding critical editions |
| Edge (vehicles) | `edge` | No fetchers, bridges or history; about a third smaller |

```sh
cargo build --no-default-features --features edge
```

## Examples

Tools and stand-ins, run with `cargo run --example <name>`:

| Example | Does |
| --- | --- |
| `rogue` | Sends forged and oversized messages at a node to show them rejected |
| `tak_listen` | Prints what a TAK client receives from the gateway |
| `tak_client` | Plays a TAK client: walks a circle and marks a track hostile |
| `lattice_mock` | A stand-in Lattice environment on `127.0.0.1:8100` (token `demo`) |
| `terrain_check`, `maptile_check` | Check the terrain store and the map tiles made from it |
| `glo30_at`, `glo30_square`, `glo30_plan` | Read GLO-30 heights, squares and planner terrain directly |

## Layout

```
node/
├── c2-node/
│   ├── src/            the node (main.rs: CLI and start-up; node.rs: state and requests; mesh.rs: replication)
│   ├── tests/          integration tests: meshes of real nodes in-process
│   ├── examples/       the tools above
│   └── build.rs        compiles proto/ into Rust types (prost + protox, no protoc needed)
├── c2-route/           route planning
├── c2-wx/              weather tiles
├── c2-agent/           the agent, its prompts and qualification cards
├── sources/            outside data sources, one TOML each (--sources)
├── vehicles/           vehicle performance models (--vehicles)
└── vendor/             zenoh-link-tls, patched for a data race (see Cargo.toml)
```

Runtime files (databases, `pki/`, `history/`, `logs/`, `agent/`, `terrain-store/`) are created here by the demo and
are git-ignored.
