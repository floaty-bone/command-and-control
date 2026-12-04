# 0010. Route planning in a supervised process

- **Status:** Accepted
- **Date:** 2026-11-15

## Context

4D route searches through terrain and weather can need gigabytes for long routes. A search that ran out of memory
inside the node took down the whole situational picture with it.

## Decision

Every route search runs in a `c2-node planner` process the node starts and supervises: killed past its deadline,
held to a memory limit (half the machine's by default, `--planner-mb`), and restarted if it dies. `--planner inline`
keeps the old in-process mode for development.

## Consequences

- A planner crash or out-of-memory never takes the node down (`sim:planner`).
- Requests and results cross a process boundary, defined in `proto/c2/v1alpha/planner.proto`.
- A small cost per search to hand over its inputs.

## Alternatives considered

- **Tighter memory bounds in-process:** necessary anyway, but cannot guarantee isolation from bugs.
