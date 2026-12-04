# 0008. Protobuf schemas, streamed to the browser over WebSocket

- **Status:** Accepted
- **Date:** 2026-10-14

## Context

Rust nodes, a TypeScript console, workloads in any language and outside systems must agree on one data model, which
evolves weekly. A live picture polled over REST is always up to one poll interval stale.

## Decision

The data model is **Protobuf** in [proto/](../../proto/README.md), versioned (`c2.v1alpha`) and linted with Buf. Rust
types are generated at build time (prost and protox, no `protoc` needed); TypeScript is generated with protobuf-es and
committed. The console and the agent stream from their node over **WebSocket with Protobuf frames**: a snapshot, then
changes.

## Consequences

- One source of truth for every wire type; CI checks the generated TypeScript is up to date.
- `npm run breaking` shows breaking changes before they ship.
- The browser gets changes as they happen, with no poll lag.

## Alternatives considered

- **JSON over REST:** easy to inspect, but untyped across languages and polled.
- **gRPC to the browser:** needs a proxy (gRPC-Web); kept for native clients.
