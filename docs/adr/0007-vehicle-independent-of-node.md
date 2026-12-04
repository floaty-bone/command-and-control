# 0007. The flight controller never depends on the node

- **Status:** Accepted
- **Date:** 2026-10-29

## Context

The node on a vehicle runs a lot of software: the mesh, the planner, an agent. Any of it can crash, hang or be
compromised. A node failure must never become a vehicle loss.

## Decision

The flight controller is a separate microcontroller running our C++20 firmware (no exceptions, RTTI or heap). It
accepts only validated setpoints and a 10 Hz heartbeat from its node, checks every setpoint against the vehicle's
envelope and fences, and runs its armed contingency (loiter, return, land) on its own when the heartbeat stops.

## Consequences

- A crashed or compromised node cannot fly the vehicle outside its envelope.
- The contract between node and MCU is small and explicit ([MCU_CONTRACT.md](../reference/MCU_CONTRACT.md)).
- The firmware is tested on the PC (software in the loop) and under QEMU, and the drill `sim:contingency` kills the
  node mid-mission.

## Alternatives considered

- **Flight control inside the node process:** fewer parts, but one crash away from losing the vehicle.
