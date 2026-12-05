# Summary

[Documentation](README.md)
[Getting started](getting-started.md)

# Operator guide

- [Using the console](operator-guide/README.md)
  - [The picture](operator-guide/picture.md)
  - [Giving orders](operator-guide/orders.md)
  - [Zones and rules](operator-guide/zones.md)
  - [Alerts and tasks](operator-guide/alerts-and-tasks.md)
  - [The agent](operator-guide/agent.md)
  - [The mesh and lost links](operator-guide/mesh.md)
  - [Keyboard shortcuts](operator-guide/shortcuts.md)

# Running the system

- [Running](RUNNING.md)
- [Operating without the internet](offline.md)
- [Interoperability](interoperability.md)

# Reference

- [CLI reference](reference/cli.md)
- [Flight-controller contract](reference/MCU_CONTRACT.md)
- [Weather and terrain on board](reference/WEATHER_ONBOARD.md)
- [Glossary](glossary.md)

# Design

- [Architecture overview](architecture/README.md)
  - [Target architecture](architecture/ARCHITECTURE.md)
  - [Data sources](architecture/DATA_SOURCES.md)
- [Decision records](adr/README.md)
  - [0001 Local-first, peer to peer](adr/0001-local-first-peer-to-peer.md)
  - [0002 Zenoh for the mesh](adr/0002-zenoh-transport.md)
  - [0003 Rust for the node core](adr/0003-rust-node-core.md)
  - [0004 One binary, roles from certificates](adr/0004-one-binary-roles-by-certificate.md)
  - [0005 Data classes and HLC](adr/0005-data-classes-and-hlc.md)
  - [0006 Commands are not state](adr/0006-commands-are-not-state.md)
  - [0007 Vehicle independent of the node](adr/0007-vehicle-independent-of-node.md)
  - [0008 Protobuf schemas](adr/0008-protobuf-schemas.md)
  - [0009 Signed data editions](adr/0009-signed-data-editions.md)
  - [0010 Planner in its own process](adr/0010-planner-in-own-process.md)
- [Security model](security.md)
- [UI guidelines](ui-guidelines.md)

# Project

- [Testing](testing.md)
- [Progress](PROGRESS.md)
- [Lattice benchmark](reference/LATTICE_BENCHMARK.md)
- [Known issues](ISSUES.md)
- [Ideas for later](FUTURE.md)
