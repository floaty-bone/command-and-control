# Schemas: the data model as Protobuf

Phase 1 of [ARCHITECTURE.md §14](../../architecture/ARCHITECTURE.md#14-from-todays-app-to-this). The entities, components,
tasks and alerts the app already has, written once as Protobuf, so the Rust node core, the browser and any later
client all speak the same typed language.

**Goal:** one schema that describes everything the app shows today, checked by tooling on every change, with
generated TypeScript types that the current simulation can be converted to and from without losing anything.

Nothing visible changes in the app. What ships is the contract that phase 2 (the node core) builds on.

---

## Decisions

| Topic | Choice | Why |
| --- | --- | --- |
| Where | `proto/` at the repo root, with its own `package.json` for the tooling | The schema belongs to no single client. The frontend and the node core both read it |
| Package | One package, `c2.v1alpha`, in a few files (`common`, `entity`, `task`, `alert`) | One import for every client. `v1alpha` because Lattice's advice holds: start alpha, cut `v1` when it settles |
| Tooling | `@bufbuild/buf` from npm: lint (STANDARD), format, breaking-change check | No system install. Buf's breaking check is what lets the schema change without silently breaking a node in the field |
| TypeScript | `protoc-gen-es` (protobuf-es v2) into `frontend/src/gen/` | Plain TypeScript types and a small runtime, made for browsers |
| Rust | Not generated here. Phase 2's crate compiles `proto/` from its `build.rs` with prost and `protox` | The idiomatic Rust path, and `protox` needs no `protoc` binary |
| Entity shape | Lattice's: one `Entity` with optional components, no subclasses | ARCHITECTURE.md §4.1 |
| Units | SI on the wire: metres, metres per second, degrees, seconds | Knots are a display choice. The frontend converts at the edge |
| Time | `Hlc` (physical ms, logical counter, node id) for ordering stamps; `google.protobuf.Timestamp` for wall-clock facts like expiry | ARCHITECTURE.md §4.3 |
| Enums | Value 0 is always `*_UNSPECIFIED` | Buf lint, and Lattice's convention: an unset field never reads as a real value |

## What maps to what

| App today (`frontend/src/data`) | Schema |
| --- | --- |
| `Asset` | `Entity` with `ontology` (template ASSET), `aliases` (callsign), `mil_view`, `location`, `health`, `power`, `sensors`, `task_catalog` |
| `Track` | `Entity` with `ontology` (template TRACK, platform), `aliases`, `mil_view`, `location`, `tracked`, and an `overrides` record for a classification |
| `Zone` | `Entity` with `ontology` (template GEO), `aliases`, `geo_shape`, `geo_details` |
| `Component`, `Health` | `Health.components[]`, `Health.status` |
| `Sensor` | `Sensors.sensors[]` with a `FieldOfView` |
| `Task`, `TaskSpec`, `TaskStatus` | `Task` with a `TaskSpec` oneof and the full Lattice status lifecycle |
| `Alert` | `Alert` |
| Simulation only (`Contact`, `anchor`, `issued`, route bookkeeping) | Not in the schema: ground truth and planner state never leave the simulator |

---

## Steps

### Step 1 — Buf workspace and common types ✅

- `proto/` with `buf.yaml` (STANDARD lint, FILE-level breaking rules), `buf.gen.yaml`, and a `package.json` with
  `lint`, `format`, `breaking` and `generate` scripts.
- `c2/v1alpha/common.proto`: `Hlc`, `Position`, `LatLon`, `Provenance`.

*Done when:* `npm run lint` in `proto/` passes on the common types.

*As built:* Buf 1.73 from npm. `npm run lint` runs lint and the format check together. No remote dependencies:
the well-known types (`Timestamp`) are built into Buf.

### Step 2 — Entities: assets and tracks ✅

- `entity.proto`: `Entity` and the components an asset and a track use: `Ontology`, `Aliases`, `MilView`,
  `Location`, `Health` (connection, roll-up, components), `PowerState`, `Sensors`, `Tracked`, `Overrides`,
  `TaskCatalog`.

*Done when:* every field on `Asset` and `Track` that an operator can see has a home, and lint passes.

*As built:* `entity.proto`: `Entity` with a header (id, liveness, expiry, provenance) and components numbered from 10. An asset's kind travels as `mil_view.environment` (air, surface, land); a track's platform as `ontology.platform_type`. A sensor's field of view carries both its current and its full range, so a degraded sensor still says what it would reach. `lastHeard` is the provenance's `source_update_time`, not a field of its own. Simulation state (`status`, `anchor`) stays out.

### Step 3 — Zones and alerts ✅

- `GeoShape` (polygon, circle) and `GeoDetails` (zone kind) on `Entity`.
- `alert.proto`: `Alert` with level, subject, zone, rule, raised and cleared times, and acknowledgement.

*Done when:* `Zone` and `Alert` map field for field, and lint passes.

*As built:* `GeoShape` (an open polygon ring or a circle) and `GeoDetails` (zone kind) on `Entity`; a zone is a `TEMPLATE_GEO` entity with `no_expiry`. `alert.proto`: `Alert`, with an empty `zone_id` for health alerts and an unset `cleared_time` while active.

### Step 4 — Tasks ✅

- `task.proto`: `Task` with `TaskSpec` as a oneof of today's orders (move to, hold, orbit, investigate, engage,
  search, return to base), the full status lifecycle (created → sent → machine receipt → ack → wilco → executing →
  done), `TaskError`, cancel and complete requests, status version, and the delivery fields ARCHITECTURE.md §6
  adds (`deliver_before`, `complete_before`, delivery state).

*Done when:* `Task` maps field for field, with room for the delivery work in phase 5, and lint passes.

*As built:* `task.proto`: `Task` with a `TaskSpec` oneof of the seven orders, Lattice's full status lifecycle, `TaskError`, `status_version`, `TaskProgress` (remaining metres, fraction) and the delivery fields (`deliver_before`, `complete_before`, `DeliveryState`) for phase 5. Our failed, rejected and cancelled become `DONE_NOT_OK` with an error code, and complete becomes `DONE_OK`. Track and zone names ride along with their ids so an order still reads after its target is gone. `TaskCatalog` (a list of `TaskType`) is entity component 21. A search's route is planner state and stays out.

### Step 5 — TypeScript generation ✅

- `buf generate` writes `frontend/src/gen/c2/v1alpha/*_pb.js` (with `.d.ts`); `@bufbuild/protobuf` joins the frontend's runtime
  dependencies. Generated code is committed so the frontend builds without the schema tooling.

*Done when:* the generated code type-checks inside the frontend.

*As built:* `npm run generate` in `proto/` writes `frontend/src/gen/c2/v1alpha/*_pb.js` with `.d.ts` declarations, not `.ts`: protobuf-es generates TypeScript `enum`s, which the frontend's `erasableSyntaxOnly` setting rejects in implementation files but allows in declarations. `@bufbuild/protobuf` 2.16 is a frontend dependency.

### Step 6 — Round trip and the breaking check ✅

- `frontend/src/proto/convert.ts`: the app's types to schema messages and back.
- A headless check: run the simulation for ten minutes, convert every asset, track, zone, task and alert to its
  message, encode it to bytes, decode, convert back, and compare with the original.
- `npm run breaking` in `proto/` compares against the last commit, so a field renumbered or removed is caught.

*Done when:* the round trip loses nothing the operator sees, and the breaking check fails on a deliberately broken
change and passes on the real schema.

*As built:* `frontend/src/proto/convert.ts` converts each app type to its message and back; knots become metres per second and simulation seconds become wall time from `SIM_EPOCH_MS`. `npm run check:schema` in `frontend/` (`src/proto/roundtrip.check.ts`) runs ten simulated minutes with all seven order types, a classification, an acknowledgement and a link dropout, and round-trips 631 objects (83 kB) through bytes with no differences, plus all nine task statuses. `npm run breaking` in `proto/` compares the working tree against the last commit on master.

*Verified:* rounding the battery in the converter failed the round trip ("ALPHA-1.battery: 81.44 != 81"); renumbering `Location.speed_mps` failed the breaking check with exit code 100. Both pass on the real schema.

---

## Out of scope

The stream API, filter tree and node services (phase 2); replication, HLC generation and CRDT documents (phases
3–4); signatures and certificates (phase 5).
