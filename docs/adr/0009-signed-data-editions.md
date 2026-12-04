# 0009. Critical data as signed editions held in the mesh

- **Status:** Accepted
- **Date:** 2026-11-14

## Context

The planner and the map decide with terrain and weather. If a captured drone could forge the ground, routes would be
planned into it. If the data lived only on the internet or a gateway, a cut-off group would fly blind.

## Decision

Critical sources travel as **editions** signed by a node whose certificate carries the `data` right. One signature
covers the edition, which names each sheet and part by its hash. Every node verifies an edition on arrival and
wherever it is held, re-hashes held data, and fetches a bad copy again. Stores hold whole editions, the mesh keeps at
least two copies, the nearest holder is asked first, and an edition can be carried on a file with no network.

## Consequences

- With the internet cut, the held region plans and draws exactly as before (`sim:offline`).
- Bulk data moves only over cable-class links, with budgets for the rest.
- Making terrain needs a store node with GLO-30 and the EGM2008 geoid.

## Alternatives considered

- **Fetch on demand from the internet:** fails when it matters.
- **Trust data from any peer:** one captured node poisons the picture.
