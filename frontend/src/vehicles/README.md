# Vehicles

Everything particular to a kind of vehicle lives here, one file per type. The rest of the app asks
`vehicleOf(asset)` and never knows which vehicles exist.

| File | What |
| --- | --- |
| `types.ts` | What a vehicle type is (`VehicleType`), and the ids there are (`VehicleTypeId`) |
| `deltaVtol.ts`, `quadcopter.ts`, `helicopter.ts`, `groundRobot.ts` | One type each |
| `readings.ts` | The systems a type's telemetry is made of: `turbojet`, `electricMotors`, `electricRotor`, `batteryPack`, `navigation`, `datalink`, `airData`, and how a wing, a rotorcraft or a ground vehicle holds its attitude |
| `index.ts` | The registry (`VEHICLES`), `vehicleOf`, and `simulateTelemetry` |
| `fleet.ts` | The demo fleet, built from the types with `vehicle(type, {...})` |

| Type | Domain | Power | Firmware | In the fleet |
| --- | --- | --- | --- | --- |
| `delta-vtol` | Air | Jet fuel | `firmware/vehicles/delta-vtol` | ALPHA-1 |
| `quadcopter` | Air | Battery, 6 cells | `firmware/vehicles/quadcopter` | BRAVO-2 (flown through its firmware) |
| `helicopter` | Air | Battery, 12 cells | `firmware/vehicles/helicopter` | GOLF-7 |
| `ground-robot` | Ground | Battery, 12 cells | none | CHARLIE-3 to FOXTROT-6 |

## Adding a vehicle

1. Add its id to `VehicleTypeId` in `types.ts`.
2. Write its file, exporting a `VehicleType`: its name and domain (`kind`: air, ground or sea, which decides how it
   moves and is drawn), what it runs on and for how long, its cruise speed, its sensor, the orders it takes, and its
   `telemetry`, put together from the blocks in `readings.ts` it actually has. A system no block covers yet (a
   diesel engine, a hydraulic arm, a tether) is a new block there, so the next vehicle with one reuses it.
3. Register it in `VEHICLES` in `index.ts`.
4. Put one in the fleet, in `fleet.ts`, if the demo should have it.

Nothing else changes: the panels, the map, tasking, health, alerts and the wire all read the type. Its type travels
as the entity's `ontology.specific_type`, so a node or window that doesn't know it shows it by its domain alone. If a
flight controller flies it, its firmware is a folder of its own under `firmware/vehicles/`
([firmware/README.md](../../../firmware/README.md)).
