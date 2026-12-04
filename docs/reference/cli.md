# CLI reference

Generated from `c2-node --help` and `c2-agent --help`. When an option changes, update this page in the same commit.

- [c2-node](#c2-node)
  - [Identity and storage](#identity-and-storage) · [Mesh](#mesh) · [Gateway](#gateway) · [Data](#data) ·
    [Route planning](#route-planning) · [Flight controller](#flight-controller) · [Agent](#agent)
  - Subcommands: [pki](#c2-node-pki) · [data](#c2-node-data) · [history](#c2-node-history)
- [c2-agent](#c2-agent)
- [Environment variables](#environment-variables)

## c2-node

The node core: holds the picture, routes tasks, serves clients.

```
c2-node [OPTIONS]
c2-node <pki | data | history>
```

### Identity and storage

| Option | Default | Description |
| --- | --- | --- |
| `--node-id <id>` | `node-1` | This node's id, stamped on everything it writes. Unique in the mesh |
| `--pki <dir>` | `pki` | The node's key and certificate and the CA's public key |
| `--group <name>` | `demo` | The mesh group. Nodes only hear their own group |
| `--db <file>` | `c2-node.db` | SQLite database holding zones, corrections, tasks and alerts across restarts |
| `--port <port>` | `7070` | Client API (WebSocket `/api`, HTTP) for the browser, the agent and workloads. Binds all interfaces |

### Mesh

| Option | Default | Description |
| --- | --- | --- |
| `--listen <endpoint>` | | Zenoh endpoint to listen on, such as `tls/127.0.0.1:7447`. Repeatable. Append `#radio`, `#satcom` or `#cellular` for the link class (`#cable` by default) |
| `--connect <endpoint>` | | A peer's Zenoh endpoint. Repeatable. Same link-class suffix |
| `--scope-km <km>` | everything | Keep positions from other nodes only within this distance of this node's assets (or of `--scope-center`) |
| `--scope-center <lat,lon>` | | Centre of the area of interest. Needs `--scope-km` |
| `--piece-kb <KiB>` | `64` | Size of one piece of a large object sent between nodes |
| `--piece-over-kb <KiB>` | `256` | Objects larger than this travel in pieces |

### Gateway

These apply to nodes whose certificate has the gateway role.

| Option | Default | Description |
| --- | --- | --- |
| `--history <dir>` | | Keep the picture's history as Parquet in `<dir>/<node-id>` |
| `--cot-tcp <port>` | | Serve the picture to TAK clients as Cursor-on-Target over TCP (TAK's port is 8087) |
| `--cot-multicast` | off | Also send it to TAK's multicast group `239.2.3.1:6969` every 5 s |
| `--lattice-url <url>` | | Mirror the picture to and from a Lattice environment; bearer token in `LATTICE_TOKEN` |

### Data

| Option | Default | Description |
| --- | --- | --- |
| `--sources <dir>` | | Folder of data source files (`*.toml`) to fetch and publish. One node fetches each source at a time; others with the same file stand by |
| `--no-internet` | off | Refuse every outside fetch. The node runs on what it holds, what peers hold, and what a data file brought |
| `--terrain-store <dir>` | | Keep a Copernicus GLO-30 terrain store and make terrain for the mesh. Needs `--egm2008` |
| `--egm2008 <file>` | | GeographicLib's EGM2008 1′ grid (`egm2008-1.pgm`, see [geodesy/README.md](../../geodesy/README.md)) |
| `--store` | off | Hold every square of each critical edition in force, not only this node's reach |
| `--copies <n>` | `2` | Whole copies of critical data the mesh should hold; fewer raises a Caution alert |
| `--order-gate <warn\|refuse>` | `warn` | For an order whose asset doesn't hold its critical data along the route: warn (the operator may confirm) or refuse |
| `--no-standby` | off | Stop an operator node with `--sources` from standing by for perishable sources when no store is heard |

### Route planning

| Option | Default | Description |
| --- | --- | --- |
| `--planner <process\|inline>` | `process` | Run route searches in a supervised planner process, or in the node's own |
| `--planner-mb <MB>` | half the machine's memory | The planner process's memory limit; `0` for none |
| `--vehicles <dir>` | built-in placeholders | Vehicle performance models (`<vehicle>.toml`), each over its placeholder |

### Flight controller

| Option | Description |
| --- | --- |
| `--mcu <tcp:host:port \| serial:port:baud>` | The flight controller under this node (`mcu-sitl` serves `127.0.0.1:5760`). Needs `--mcu-asset` and `--mcu-home` |
| `--mcu-asset <id>` | The asset it flies; the node lays its position, battery and autopilot state over that asset |
| `--mcu-home <lat,lon,alt>` | The origin of its frame; altitude above the WGS-84 ellipsoid |
| `--mcu-vehicle <name>` | The vehicle the firmware must be built for (its folder in `firmware/vehicles`). Other firmware is sent only the heartbeat |
| `--mcu-log <file>` | Append the controller's reports as CSV, ten rows a second (`firmware/tools/plot.py` draws it) |

### Agent

| Option | Default | Description |
| --- | --- | --- |
| `--agent <model>` | no agent | Run `c2-agent` beside this node with this model: `claude:<model>`, `local:<model>`, `script:<file>`. Restarted if it stops |
| `--agent-cards <dir>` | `cards` beside the binary, or the checkout's | Qualification cards |
| `--agent-dir <dir>` | `agent/<db name>` | Where the agent keeps its jobs and transcript |

### c2-node pki

Makes what is missing in a key directory: the group's CA, then a key and certificate per node. Keeps existing keys
and renews certificates close to expiry.

| Option | Default | Description |
| --- | --- | --- |
| `--dir <dir>` | `pki` | Key directory |
| `--group <name>` | `demo` | Group |
| `--node <id:role[:rights]>` | | Issue for a node; role `asset`, `operator` or `gateway`; rights such as `data` or `data/terrain`. Repeatable |
| `--revoke <id>` | | Add a node to the CA's revocation list (`revoked.bin`). Repeatable |
| `--standby <dir>` | | Grant operators issued without rights the right to publish each perishable and event source in this folder |

```sh
c2-node pki --dir pki --node asset-1:asset --node ops-1:operator --node gw-1:gateway:data
```

### c2-node data

Data carried on a file: a node's versioned sources over an area.

```sh
c2-node data export --db <db> --area <south,west,north,east> --out <file>   # the node may be running
c2-node data import <file> --db <db> [--pki pki] [--group demo]             # the node must not be running
```

Import checks every signature and hash as if the file came over the network, and keeps all of it or none.

### c2-node history

```sh
c2-node history --dir <history-dir>/<node-id>
```

Lists what a gateway's history holds: rows and time span per table.

## c2-agent

The node's agent: carries out what an operator asks in plain words. Normally started by its node (`--agent`).

| Option | Default | Description |
| --- | --- | --- |
| `--node <url>` | `ws://127.0.0.1:7070/api` | The node's client API |
| `--model <spec>` | `claude:claude-opus-5-5` | `claude:<model>`, `local:<model>` (a model server on this machine), or `script:<file>` to replay recorded replies. Env: `C2_AGENT_MODEL` |
| `--role <operator\|asset>` | `operator` | Its node's role, which sets its tools and prompt |
| `--cards <dir>` | | Qualification cards. No card for the model: it only looks |
| `--jobs <dir>` | | Where to keep jobs, so a restart carries them on |
| `--transcript <file>` | | Transcript, one JSON line per step |
| `--qualify` | off | Full authority for qualification by `npm run sim:qualify`; never for operators |
| `--fingerprint` | | Print the fingerprint of the prompt and tools a card is made for, and exit |

## Environment variables

| Variable | Used by | Effect |
| --- | --- | --- |
| `ANTHROPIC_API_KEY` | `c2-agent` | Run the agent on Claude; without it the demo uses a local model on Ollama |
| `C2_AGENT_MODEL` | `c2-agent`, `npm run dev` | The agent's model |
| `C2_AGENT_EFFORT` | `npm run dev` | The Claude agent's effort (default `medium`) |
| `LATTICE_TOKEN`, `LATTICE_URL` | gateway, `npm run dev` | Lattice environment and its token |
| `C2_NODE_URL` | drills | Point `sim:ask` and others at another node |
| `C2_NODE_BIN`, `C2_MCU_BIN` | drills | Test another node or firmware build |
| `C2_MESH_LOGS`, `C2_MESH_LOG_DIR` | drills | Print, or write to files, every test node's log |
| `KEEP` | drills | Leave a drill's mesh running afterwards |
| `VITE_BASEMAP`, `VITE_MAPTILER_KEY` | console | Basemap source (`open` or `maptiler`) and its key (in `frontend/.env.local`) |
