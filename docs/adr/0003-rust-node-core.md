# 0003. Rust for the node core

- **Status:** Accepted
- **Date:** 2026-10-14

## Context

The node core parses everything that arrives from radios and peers, on hardware that may be captured, and must run
for days without leaking or crashing, on vehicles and laptops alike.

## Decision

Write the node core, the planner, the weather engine and the agent process in **Rust** (tokio, zenoh, rusqlite,
prost). The firmware stays C++20, freestanding, where the toolchain and vendor support are.

## Consequences

- Memory safety removes the bug class behind most remote exploits in C and C++ network parsers, in exactly the code
  that faces the radio.
- One language from the vehicle's node to the gateway; the edge build is the same crate with fewer features.
- Steeper learning curve and a smaller hiring pool than C++ or Go.

## Alternatives considered

- **C++:** natural for a ROS 2 team, but weakens the security posture where it matters most.
- **Go:** good for gateways, not for microcontrollers or mobile.
