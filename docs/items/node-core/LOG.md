# Node core, phases 1–7: log

What was built for this item and how it was checked; fixes and findings under Notes, oldest first. The status at a
glance is in [PROGRESS.md](../../PROGRESS.md), the design in the plan beside this file.

## Node core, phase 7 — Hardware

The microcontroller under the node: C++ firmware for an STM32 running our MPC and contingency, flying BRAVO-2 from
setpoints the asset node sends, and returning home on its own when the node goes quiet. See
[HARDWARE_PLAN.md](HARDWARE_PLAN.md).

| Step | What | Status | Commit |
| ---- | ---- | ------ | ------ |
| 1 | The wire contract | ✅ | `737f24c` |
| 2 | Firmware on the PC | ✅ | `1e51377` |
| 3 | MPC on board | ✅ | `dc8c5f1` |
| 4 | The node talks to the MCU | ✅ | `bca17ae` |
| 5 | Tasks flown by the MPC | ✅ | `564acc5` |
| 6 | Contingency drill | ✅ | `e48d709` |
| 7 | On the STM32 (when the board arrives) | Compiled for the STM32H743VIT (quadcopter: 15 KB flash, 12.6 KB RAM, ~1.8 KB stack) and its suites pass under QEMU; the on-chip run waits for the board | |

## Node core, phase 6 — Gateway and bridges ✅

A fourth node with long history in Parquet, track trails, a Cursor-on-Target bridge for TAK clients and a Lattice
adapter. See [GATEWAY_PLAN.md](GATEWAY_PLAN.md).

| Step | What | Status | Commit |
| ---- | ---- | ------ | ------ |
| 1 | A gateway joins the mesh | ✅ | `aa66287` |
| 2 | History in Parquet | ✅ | `a57c456` |
| 3 | Trails on the map | ✅ | `1bef829` |
| 4 | Cursor-on-Target out | ✅ | `ad6b71f` |
| 5 | Cursor-on-Target in | ✅ | `9449b61` |
| 6 | The Lattice adapter | ✅ | `c4e4171` |

## Node core, phase 5 — Security ✅

Assume an asset will be captured: certificates, signed messages and commands, revocation, mTLS. See
[SECURITY_PLAN.md](SECURITY_PLAN.md).

| Step | What | Status | Commit |
| ---- | ---- | ------ | ------ |
| 1 | Node identities | ✅ | `624ded9` |
| 2 | Every message signed | ✅ | `81f3ad5` |
| 3 | Signed commands and roles | ✅ | `d414fff` |
| 4 | Forwarded records keep their owner's signature | ✅ | `d92066e` |
| 5 | Revocation | ✅ | `0b682dd` |
| 6 | mTLS on the links | ✅ | `b72eecb` |

## Node core, phase 4 — Data classes and replication ✅

Three nodes, each kind of data moving by its class's rule. See [REPLICATION_PLAN.md](REPLICATION_PLAN.md).

| Step | What | Status | Commit |
| ---- | ---- | ------ | ------ |
| 1 | Digests instead of a full resend | ✅ | `be5aa96` |
| 2 | A third node, through a relay | ✅ | `40517b1` |
| 3 | Zones anyone can edit | ✅ | `c30794c` |
| 4 | The bandwidth scheduler | ✅ | `0c1aaa7` |
| 5 | Need-to-know, as each node's area of interest | ✅ | `e9eb1a0` |
| 6 | Three-node partition | ✅ | `cbadfa2` |

## Node core, phase 3 — Two nodes ✅

An operator node and an asset node over Zenoh (`node/c2-node/src/mesh.rs`, `impair.rs`). See
[TWO_NODES_PLAN.md](TWO_NODES_PLAN.md).

| Step | What | Status | Commit |
| ---- | ---- | ------ | ------ |
| 1 | Two nodes see each other | ✅ | `7a45471` |
| 2 | The picture crosses the link | ✅ | `6f7837d` |
| 3 | Orders cross the link | ✅ | `3656203` |
| 4 | Durable data and catch-up | ✅ | `5a33c23` |
| 5 | Link impairment and priority sending | ✅ | `a31ce0d` |
| 6 | Partition and heal | ✅ | — |

## Node core, phase 2 — One node ✅

The Rust node core in `node/` (`cargo test` there). See [NODE_CORE_PLAN.md](NODE_CORE_PLAN.md).

| Step | What | Status | Commit |
| ---- | ---- | ------ | ------ |
| 1 | Crate, schema and the API envelope | ✅ | `8abe5a3` |
| 2 | Entity store | ✅ | `3b002fd` |
| 3 | Task manager | ✅ | `c3f1847` |
| 4 | The WebSocket API | ✅ | `78b7bd3` |
| 5 | Persistence | ✅ | `bb7540c` |
| 6 | The simulator as a workload | ✅ | `b5683f1` |
| 7 | The browser on the stream | ✅ | — |

## Node core, phase 1 — Schemas ✅

The data model as Protobuf in `proto/`, checked by Buf. `npm run lint` and `npm run breaking` in `proto/`;
`npm run generate` rewrites `frontend/src/gen/`; `npm run check:schema` in `frontend/` runs the round trip. See [SCHEMA_PLAN.md](SCHEMA_PLAN.md) and
[ARCHITECTURE.md §14](../../architecture/ARCHITECTURE.md#14-from-todays-app-to-this).

| Step | What | Status | Commit |
| ---- | ---- | ------ | ------ |
| 1 | Buf workspace and common types | ✅ | `a20e138` |
| 2 | Entities: assets and tracks | ✅ | `47eb167` |
| 3 | Zones and alerts | ✅ | `de7e751` |
| 4 | Tasks | ✅ | `5058831` |
| 5 | TypeScript generation | ✅ | `e192148` |
| 6 | Round trip and the breaking check | ✅ | `a7475a7` |

## Notes

- **Fixed: a node would die at start with nothing logged** (ops-1, in about one run in five, 1–3 s after asset-1
  joined; `npm run dev` then stopped every node). A data race in Zenoh's TLS link, `zenoh-link-tls` 1.10.1: it let
  the reader and the writer use the same rustls connection at once, under two different locks, and the memory
  corruption ended in a jump into data on Zenoh's `tx-0` thread. The crate is vendored in `node/vendor/zenoh-link-tls`
  with every poll of the stream under one lock (`PATCHED (c2)` in `unicast.rs`) and wired in by `[patch.crates-io]`.
  Upstream still has the race in 1.10.2 and on `main`; **keep the patch when upgrading Zenoh**, or drop it once
  upstream fixes it. After the fix: 25 runs of the four nodes and the sim without a fault, and `sim:smoke` passes.
- **Native crashes now say where.** `c2_node::crash` (Windows only) prints the faulting module and offset, the
  address touched, the thread, a backtrace and the code addresses left on the stack, which still name the callers
  when a jump into data leaves nothing to unwind. Resolve `c2-node.exe+0x…` against `target/debug/c2_node.pdb` from
  the same build.
- **A node that falls behind catches up (fix, 2026-11-05).** On the full dev stack, ops-1 was receiving positions,
  tracks and points about 400 s late, and the delay grew by about 0.6 s every second. Every node took everything from
  the mesh into one unbounded queue with a single reader (signature check and state lock per message), so once it
  fell behind it worked through minutes of stale positions in order. Every asset arrived older than the 60 s link
  timeout: the top bar flickered between "6 links down" and "1 link down", and tracks and points (6 ↔ 25) appeared
  and expired over and over, while the nodes grew to 1.5 GB each. Now entities (`eph/<id>`) have a lane of their own
  where a newer message replaces the one still waiting (`mesh::Latest`), so what waits is bounded by the number of
  entities. An entity that arrives already past its expiry is dropped, and an asset whose report is older than the
  link timeout is stored already offline. Checked on the dev stack: 3 minutes on ops-1 with no link flips, the newest
  reports under a second old, points and tracks changing one at a time, the top bar steady at "Live · 6 nodes", and
  about 190 MB per node.
