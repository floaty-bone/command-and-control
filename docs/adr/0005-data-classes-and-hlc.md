# 0005. Replication by data class, ordered by hybrid logical clocks

- **Status:** Accepted
- **Date:** 2026-10-19

## Context

Telemetry, track identities, co-edited zones and orders have different needs: a position is worthless a minute
later, an identity must never be lost, two operators editing a zone must not overwrite each other, and an order must
never be merged. Last-write-wins on wall-clock time lets a node with a fast clock win every tie, and clocks drift
without GPS.

## Decision

Data has a class, and the class decides how it moves:

| Class | Rule |
| --- | --- |
| Ephemeral (position, health) | Latest value wins, lossy is fine, never replayed |
| Durable (identities, task records, alerts) | Anti-entropy: digests exchanged on reconnect, what is missing sent, highest priority first |
| Collaborative (zones, plans) | Merged so no edit is lost; zones merge field by field today, a CRDT is designed |
| Command (orders) | Signed, acknowledged, expiring, never merged ([0006](0006-commands-are-not-state.md)) |

Each entity has exactly one writer, the node that produces it; others correct it with overrides. Updates are ordered
by **hybrid logical clocks** (physical time, a counter and the node ID), not wall clocks.

## Consequences

- Partitions heal to one picture without consensus (`sim:partition`).
- Bandwidth goes to what matters on a slow link: commands first, bulk last.
- Every message must carry its owner and its HLC stamp.

## Alternatives considered

- **One last-write-wins rule for everything** (Lattice's published model): simple, but loses co-edits and lets clock
  skew decide.
- **A CRDT for everything:** unnecessary for single-owner data, and wrong for commands.
