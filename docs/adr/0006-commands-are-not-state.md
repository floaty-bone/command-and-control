# 0006. Commands are signed, expiring and never merged

- **Status:** Accepted
- **Date:** 2026-10-26

## Context

An order to a vehicle has consequences. Over an intermittent mesh it may arrive late, twice, or never; silence must
never be read as acceptance, and an order must never be forged by a captured node.

## Decision

Orders follow Lattice's task lifecycle, hardened for real links:

- Signed by the issuing node; the receiver checks the issuer's role allows the order before accepting it.
- Delivery is tracked apart from execution: *Pending* while the asset can't be heard, *Not delivered* at its
  deadline.
- Every order carries `deliverBefore` and `completeBefore`; one that arrives late is rejected, never executed.
- Status versions are monotonic; terminal states cannot change.
- The asset's own node plans and owns the order. Down to the flight controller, only setpoints travel.

## Consequences

- Orders survive partitions without being duplicated or silently lost (`sim:delivery`, `sim:partition`).
- Every operator sees the same audit trail (`sim:audit`).
- Clients cannot fire and forget: they follow the task's status.

## Alternatives considered

- **Orders as replicated state:** merging two conflicting orders has no safe answer.
