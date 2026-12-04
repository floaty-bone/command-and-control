# proto

The data model as Protobuf: one source of truth for every type that crosses a process or a network boundary. The
design behind it is in [ADR 0008](../docs/adr/0008-protobuf-schemas.md).

| File | Defines |
| --- | --- |
| `common.proto` | Positions, times, hybrid logical clock stamps, shared enums |
| `entity.proto` | Entities and their components: assets, tracks, signals, points, teams, rules |
| `zone.proto` | Zones: shapes, kinds, limits in height and time |
| `task.proto` | Tasks and their lifecycle, delivery state, plans |
| `alert.proto` | Alerts and acknowledgements |
| `source.proto` | Outside data sources, editions, sheets |
| `security.proto` | Signed certificates and the signed revocation list |
| `peer.proto` | What nodes say to each other over the mesh, including the digests and wants of anti-entropy |
| `planner.proto` | Requests and results between a node and its planner process |
| `api.proto` | The client API: requests, responses and the event stream over WebSocket |

The package is `c2.v1alpha`: additive changes only while it is alpha, and every breaking change called out.

## Tooling

```sh
npm install
npm run lint        # buf lint, and buf format check
npm run format      # buf format -w
npm run breaking    # what would break against master
npm run generate    # TypeScript for the console, into ../frontend/src/gen
```

- **Rust** types are generated at build time by `node/c2-node/build.rs` (prost and protox), so nothing is committed.
- **TypeScript** types are generated with protobuf-es and committed in `frontend/src/gen/`; CI fails if they are out of
  date. Run `npm run generate` and commit the result with the schema change.
- `testdata/` holds encoded messages used by the round-trip checks.
