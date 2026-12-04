# Architecture decision records

Short records of the decisions that shape the system: the context, what was decided, and what it costs. They are
the *why* behind [ARCHITECTURE.md](../architecture/ARCHITECTURE.md); the step-by-step design of each part is in its
plan under [items/](../items/).

A new record is added when a decision would be expensive to reverse. Records are never rewritten: a decision that
changes gets a new record that supersedes the old one.

| # | Decision | Status | Date |
| --- | --- | --- | --- |
| [0001](0001-local-first-peer-to-peer.md) | Local-first, peer to peer, no central server | Accepted | 2026-10-14 |
| [0002](0002-zenoh-transport.md) | Zenoh for the mesh | Accepted | 2026-10-19 |
| [0003](0003-rust-node-core.md) | Rust for the node core | Accepted | 2026-10-14 |
| [0004](0004-one-binary-roles-by-certificate.md) | One binary, roles from certificates | Accepted | 2026-10-26 |
| [0005](0005-data-classes-and-hlc.md) | Replication by data class, ordered by hybrid logical clocks | Accepted | 2026-10-19 |
| [0006](0006-commands-are-not-state.md) | Commands are signed, expiring and never merged | Accepted | 2026-10-26 |
| [0007](0007-vehicle-independent-of-node.md) | The flight controller never depends on the node | Accepted | 2026-10-29 |
| [0008](0008-protobuf-schemas.md) | Protobuf schemas, streamed to the browser over WebSocket | Accepted | 2026-10-14 |
| [0009](0009-signed-data-editions.md) | Critical data as signed editions held in the mesh | Accepted | 2026-11-14 |
| [0010](0010-planner-in-own-process.md) | Route planning in a supervised process | Accepted | 2026-11-15 |

Template: [0000-template.md](0000-template.md).
