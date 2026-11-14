# Vehicle types

Every asset is a vehicle of some type, and everything particular to that type lives in one place: what it is
called, the domain it moves in, what it runs on and for how long, how fast it cruises, what sensor it carries,
which orders it takes, and what its telemetry reports. Until now the frontend knew only air, sea and ground, with
each of those facts in a table of its own across five files, and one telemetry model for every vehicle (so an
electric quadcopter would have reported an EGT). Adding a vehicle should be writing one file.

The types mirror the firmware's vehicles (`firmware/vehicles/<name>/`), which hold the same vehicles' envelopes,
models and controllers:

| Type | Firmware | Power | Asset |
| --- | --- | --- | --- |
| `delta-vtol` | `delta-vtol` | Jet fuel (a turbojet delta wing that takes off and lands vertically) | ALPHA-1 |
| `quadcopter` | `quadcopter` | Battery | BRAVO-2 |
| `helicopter` | `helicopter` | Battery (an electric single-rotor helicopter) | GOLF-7 |
| `ground-robot` | (none) | Battery | CHARLIE-3 to FOXTROT-6 |

## Design

`frontend/src/vehicles/`: `types.ts` says what a vehicle type is; one file per type; `readings.ts` the building
blocks their telemetry is made of (a turbine, electric motors, a rotor, a battery pack, navigation, the datalink, air
data); `index.ts` registers them. An asset names its type (`Asset.type`), carried on the wire as the entity's
`ontology.specific_type`. Its domain (`kind`) stays on the asset, since it is what a node, the map and an asset from
outside (a TAK user) all have.

## Steps

| Step | What | Status | Commit |
| ---- | ---- | ------ | ------ |
| 1 | Vehicle types: one file each, the fleet built from them, the type on the wire, the per-domain tables gone | ✅ | `3a8e37b` |
| 2 | Telemetry per type: each reports only what it has | ✅ | `3a8e37b` |
| 3 | Docs: adding a vehicle ([vehicles/README.md](../../../frontend/src/vehicles/README.md)), and progress | ✅ | |
