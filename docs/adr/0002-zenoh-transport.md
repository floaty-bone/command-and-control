# 0002. Zenoh for the mesh

- **Status:** Accepted
- **Date:** 2026-10-19

## Context

The transport must work peer to peer over constrained, lossy links, route through intermediate nodes, carry
priorities, run on small devices, and support mutual TLS.

## Decision

Use **Zenoh**. Key expressions mirror the data classes (`c2/<group>/eph/…`, `dur/…`, `cmd/…`), so routing and QoS are
set by prefix. Links are configured (`--listen`, `--connect`), not discovered, and every link is mutual TLS.

## Consequences

- Peer-to-peer, mesh and routed topologies come with the library; a node reaches another through a third.
- Zenoh-Pico gives a path to microcontrollers with the same protocol.
- We depend on Zenoh's TLS link: a data race in `zenoh-link-tls` 1.10.x crashed nodes, so a patched copy is vendored
  in `node/vendor/` until upstream fixes it.

## Alternatives considered

- **DDS:** discovery is chatty and multicast-dependent, which behaves badly over lossy radio.
- **MQTT, NATS:** assume a broker or hub, the single point of failure [0001](0001-local-first-peer-to-peer.md) avoids.
- **Lattice's DSB:** not available outside Anduril's SDK.
