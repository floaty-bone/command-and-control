# 0001. Local-first, peer to peer, no central server

- **Status:** Accepted
- **Date:** 2026-10-14

## Context

Uncrewed vehicles and operators work at the edge: links are radio, satcom or nothing, and the internet can be cut.
A system that routes the picture through a server or broker stops working exactly when it is needed, and the server
is a single point of failure and a single target.

## Decision

Every node holds the picture it needs and keeps working alone. Nodes share data directly with each other; data moves
node to node, never through a server. There is no broker and no master. Links make the picture better but are never
required. When a group that was split reconnects, its halves merge.

## Consequences

- Every feature must answer "what happens when this node is alone?" (see [offline.md](../offline.md)).
- Conflicts must be resolved without consensus, which drives [0005](0005-data-classes-and-hlc.md) and
  [0006](0006-commands-are-not-state.md).
- Outside data is fetched by whichever node can (a store first, operator laptops on standby), not by a central
  service ([0009](0009-signed-data-editions.md)).
- Testing needs real multi-node meshes, hence the `sim:*` drills.

## Alternatives considered

- **Hub and spoke (cloud or ground station).** Simplest to build and reason about; fails when the hub is cut off.
- **Leader election.** Gives a single writer, but a partitioned minority stops making progress.
