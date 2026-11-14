# Item 4 — Asset health: log

What was built for this item and how it was checked; fixes and findings under Notes, oldest first. The status at a
glance is in [PROGRESS.md](../../PROGRESS.md), the design in the plan beside this file.

| Step | What | Status | Commit |
| ---- | ---- | ------ | ------ |
| 1 | Battery that drains, with runtime | ✅ | `2ab20b8` |
| 2 | Components and the health roll-up | ✅ | `12f3d15` |
| 3 | Health alerts | ✅ | `ba0fb4b` |
| 4 | Online and offline | ✅ | `da3603c` |
| 5 | Sensors and field of view | ✅ | `c2762e6` |
| 6 | Persistence, polish, scorecard | ✅ | `c2762e6` |

## Notes

- **Assets can go offline (item 4 step 4).** An asset carries `lastHeard` and a `link`, and is offline after 60 s of
  silence, as Lattice's connection status is. FOXTROT-6 goes quiet from 90 s to 210 s of the demo, while it is still
  driving. A silent asset is left entirely alone — no task step, no steering, no movement, and out of the sensor
  sweep — so its position, battery and order freeze at its last report and the tracks it held go stale and drop.
  Offline is its own health, taken ahead of every component, with Datalink reading "No contact"; the panel shows
  "Last heard" from the first quiet tick and stops quoting a battery runtime it can no longer project. The map draws
  it in the secondary grey rather than a disposition colour, orders are refused with "Link down", and the top bar's
  Live badge becomes "1 link down". See docs/items/04-asset-health/HEALTH_PLAN.md.
- **Sensors and field of view (item 4 steps 5–6).** Each asset has one sensor (`data/sensors.ts`): an EO/IR turret
  that sees the disc of ground under an aircraft, a forward camera that sees a 90° wedge ahead of a vehicle. Below
  25% battery it is Degraded (60% range), and Off once the link times out. Sensing uses the same shape the map
  draws, so a track is only ever held by a sensor that covers it. The selected asset's field of view is drawn on the
  ground under it, flattened by the camera's pitch, fainter when degraded, and gone once the asset is quiet. The
  asset panel lists the sensor with its state and range. The 25% line is one constant (`LOW_BATTERY`) shared by
  tasking, alerts and the sensor.
- **Health restarts with the demo.** Battery, links and sensors are simulation state, so a reload starts them
  over; only zones are saved.
