# The MCU link

The contract between a node and the microcontroller under it ([ARCHITECTURE.md §2.1](../architecture/ARCHITECTURE.md#21-the-mcu)):
what crosses the wire, byte for byte. The firmware side is `firmware/core/wire.{hpp,cpp}`, the node side
`node/c2-node/src/mcu/wire.rs`. Both are tested against the golden frames in `firmware/contract/vectors.txt`, so a
change here changes all three or a test fails. Built in [HARDWARE_PLAN.md](../items/node-core/HARDWARE_PLAN.md).

## Framing

The link is a byte stream: a UART on the board, a TCP socket in simulation. Each frame is

```
COBS( header | body | crc32 )  0x00
```

- **COBS** removes every zero byte, so `0x00` only ever means "end of frame". A receiver that loses or mangles a byte
  loses that one frame and picks up again at the next delimiter. Consecutive delimiters are an idle line, not frames.
- **The whole frame**, delimiter included, is at most **64 bytes**. A receiver drops anything longer up to the next
  delimiter.
- **CRC-32** is the Ethernet / zlib one (reflected polynomial `0x04C11DB7`, init and final xor `0xFFFFFFFF`; check
  value `0xCBF43926` for `"123456789"`), over header and body, little-endian.
- Every number is **little-endian**. Floats are IEEE 754 single precision and must be finite.

### Header (8 bytes)

| Offset | Field | Type | Meaning |
| --- | --- | --- | --- |
| 0 | `version` | u8 | `1`. Any other version is refused |
| 1 | `type` | u8 | The message, below |
| 2 | `session` | u16 | The sender's, new each time it starts |
| 4 | `seq` | u32 | Increases by at least one per frame within a session |

## Messages

Coordinates are local **east, north, up** in metres (velocities in m/s) from the vehicle's home. Headings are degrees
clockwise from north. A `vec3` is three f32s in that order: 12 bytes.

### Node to MCU

| Type | Message | Body | Bytes |
| --- | --- | --- | --- |
| `0x01` | **Heartbeat** | `node_ms` u32: the node's monotonic clock | 4 |
| `0x02` | **Setpoint** | `mode` u8, `position` vec3, `velocity` vec3, `heading_deg` f32, `speed_limit` f32 (m/s), `valid_for_ms` u16 | 35 |
| `0x03` | **ArmContingency** | `action` u8: the contingency to fly if the heartbeat stops (never none) | 1 |
| `0x04` | **Resume** | none: leave the active contingency and take setpoints again | 0 |

### MCU to node

| Type | Message | Body | Bytes |
| --- | --- | --- | --- |
| `0x81` | **State**, 25 Hz | `mode` u8, `contingency` u8 (active), `armed` u8, `position` vec3, `velocity` vec3, `heading_deg` f32, `battery_pct` u8, `last_seq` u32 (last node frame accepted), `uptime_ms` u32 | 40 |
| `0x82` | **Health**, 1 Hz | `faults` u32, then u16s: `bad_frame`, `bad_version`, `out_of_sequence`, `out_of_envelope`, `solve_us_max` (slowest controller step in the last second), `overruns` (loop cycles that missed their deadline) | 16 |
| `0x83` | **ControllerReport**, 10 Hz | Over the last 100 ms (five steps): `uptime_ms` u32, `solve_us_max` u16 (slowest step), `iterations` u16 (most in one step), `residual` f32 (largest a step stopped at), `flags` u8, `channels` 4 × f32 (the last step's; what each is depends on the vehicle's controller) | 29 |
| `0x84` | **Identity**, 1 Hz, with Health | `vehicle` 16 bytes (its folder in `firmware/vehicles`), `board` 16 bytes (its folder in `firmware/boards`): printable ASCII, padded with zeros | 32 |
| `0x85` | **GuardStatus**, 1 Hz with Health, and at once when an upload ends | `held` u32 (the upload guarded, 0 none), `legs` u8, `lost_legs` u8, `fences` u8, `sites` u8 (its counts), `refused` u32 (the last upload refused, 0 none), `why` u8 (the last upload's verdict) | 13 |
| `0x86` | **GuardTrip**, at once when a monitor trips, with Health each second while its recovery lasts, and once when it ends | `trip` u16 (its number this flight, from 1), `monitor` u8, `recovery` u8 (what it did; `0` when over), `index` u8 (the leg or fence it tripped on; for a divert, the site), `upload` u32 (the upload guarded), `position` vec3 (where it tripped), `by` f32 (metres below the floor, negative when over it but sinking too fast; metres from the fence's edge, negative across it; percent short of the reserve; metres off the route) | 25 |

The counters count since start-up and stop at 65535.

### The route and its guard data

Built in ROUTE_PLANNING_PLAN step 7.1: what the flight controller guards on its own (step 7.2) and flies when the
companion is silent. One **upload** is a GuardBegin, then its legs, fences, vertices and sites in any order, then a
GuardEnd, all with the same `id`. The MCU takes an upload whole or not at all: the one it holds stays until a
complete one replaces it, and a GuardBegin drops whatever was half-received. There is no terrain on the MCU; each leg
carries its minimum safe altitude instead. Heights are metres above home, as setpoints' are.

| Type | Message | Body | Bytes |
| --- | --- | --- | --- |
| `0x05` | **GuardBegin** | `id` u32 (new for every change, never 0), `unix_s` u32 (the node's wall clock at `node_ms`), `node_ms` u32 (the heartbeat's clock), counts u8 each: `legs`, `lost_legs`, `fences`, `vertices`, `sites`; `lost_kind` u8, `reserve_pct` f32 (fuel to keep at a landing site, percent of full) | 22 |
| `0x06` | **GuardLeg** | `id` u32, `route` u8, `index` u8, `end` vec3 (up is the altitude to fly), `airspeed` f32 (m/s), `min_safe` f32 (the lowest it may be on the way there) | 26 |
| `0x07` | **GuardFence** | `id` u32, `index` u8, `kind` u8, `flags` u8, `first` u8 and `vertices` u8 (its polygon in the vertex list; 0 vertices is a circle), `floor` f32, `ceiling` f32, `start` u32 and `end` u32 (Unix seconds), `center` e, n f32 and `radius` f32 (the circle, or a circle round the polygon) | 37 |
| `0x08` | **GuardVertices** | `id` u32, `first` u8, `count` u8 (1–5), 5 × (e, n) f32, the unused ones zero | 46 |
| `0x09` | **GuardSite** | `id` u32, `index` u8 (best first), `kind` u8, `position` vec3 (on its ground), `fuel_pct` f32 (to get there from where the vehicle was at the upload, at its mass then, through the wind), `distance_m` f32 (from there), `pct_per_km` f32 (so from elsewhere it needs `fuel_pct + pct_per_km × (km now − distance_m / 1000)`) | 30 |
| `0x0A` | **GuardEnd** | `id` u32 | 4 |

The legs of each route run from its first point: the route's from A, the lost-link route's from B. A fence is one
volume in one window: a zone in force in two windows is two fences. The MCU tells the time for the windows as
`unix_s + (node clock now − node_ms) / 1000`, the node clock from the heartbeats.

**What one upload holds at most** (`guard::` in `wire.hpp` and `wire.rs`): 48 legs, 24 lost-link legs, 16 fences,
128 vertices over all of them, 3 sites. The node fits its upload to these; the MCU refuses one past them.

| Field | Values |
| --- | --- |
| `route` | `0` the route, `1` the lost-link route |
| `lost_kind` | `0` none, `1` Lost link (to the best divert), `2` Back (home, when home is the best divert) |
| fence `kind` | `1` keep-in, `2` keep-out |
| fence `flags` bits | `0` has a floor (else from the ground), `1` has a ceiling (else unlimited), `2` has a window (else always) |
| site `kind` | `0` home, `1` airfield, `2` marked by an operator |
| `why` | `0` none (held), `1` incomplete (a part missing at the end), `2` too large, `3` inconsistent (an index past its count, a fence's vertices outside the list or fewer than three) |
| `monitor` | `1` terrain floor, `2` fence, `3` fuel to site, `4` conformance |
| `recovery` | `0` ended, `1` climb, `2` turn away, `3` divert, `4` hold |

### Values

| Field | Values |
| --- | --- |
| `mode` | `0` hold (stay where you are), `1` position (go to `position`), `2` velocity (fly `velocity`) |
| `contingency`, `action`, `armed` | `0` none, `1` loiter, `2` return (home, then loiter), `3` land, `4` route (the held route alone, then its lost-link route, then land: only ever `contingency`, never armed) |
| `faults` bits | `0` heartbeat lost, `1` battery low, `2` solver failed, `3` loop overrun, `4` outside envelope |
| `flags` bits | `0` converged (every step), `1` saturated (any step), `2` fell back (any step: the autopilot flew the proportional controller instead) |
| channels of the shared controllers | `0` distance to the target (m, 0 holding a velocity), `1` speed (m/s), `2` commanded acceleration (m/s²), `3` unused |

## What a receiver refuses

A frame is dropped, and counted, if it isn't valid COBS, is too short or too long, fails its CRC, has another
version, has an unknown type, has a body of the wrong length for its type, or carries an enum out of range, a
flag that isn't defined, a name that isn't printable ASCII padded with zeros, or a float that isn't finite.
Decoding never acts on part of a frame.

## What the MCU does with a good frame

Built in `firmware/core/autopilot.{hpp,cpp}` (HARDWARE_PLAN step 2).

- **Sequence.** A frame from the node's current session must carry a higher `seq` than the last one, or it is
  refused and counted as out of sequence. A frame with a new session is taken as the node having restarted.
- **Heartbeat.** Once the MCU has heard one heartbeat, 500 ms without another sets the *heartbeat lost* fault and
  starts the armed contingency. Before the first heartbeat, silence is just "no node yet": the vehicle holds where it
  is. Setpoints are only taken while the heartbeat is fresh.
- **Envelope.** A setpoint is refused, counted, and the previous one kept, unless: its speed limit is above zero and
  within the vehicle's maximum; its velocity is within that maximum; its position is within the altitude band and
  the range from home; its heading is in [0, 360); and `valid_for_ms` is above zero. The envelope is compiled into
  the firmware, one per vehicle (`firmware/vehicles/<name>/profile.hpp`): nothing on the link can widen it.
- **Expiry.** A position or velocity setpoint that isn't renewed within `valid_for_ms` turns into a hold where the
  vehicle is.
- **Contingency.** *Loiter* holds where the heartbeat was lost. *Return* flies home at the return altitude (60 m)
  or its current altitude, whichever is higher, and holds there. *Land* descends where it is at 1.5 m/s. A vehicle
  on the ground (below 1 m) always stays there, whatever is armed. Setpoints are ignored during a contingency, and
  the heartbeat coming back does not end it: only **Resume**, while the heartbeat is fresh, does, leaving the
  vehicle holding where it is.
- **Arming** can change at any time and takes effect on the next loss; it never changes a contingency already
  being flown. Return is armed at start-up.
- **Wrong direction.** Any of the MCU's own messages from the node counts as a bad frame.
- **Guard data** (`firmware/core/guard.{hpp,cpp}`) is taken at any time, in a contingency too, held as it came, and
  reported in GuardStatus.
- **Monitors** (`firmware/core/monitor.{hpp,cpp}`, ROUTE_PLANNING_PLAN step 7.2) guard what is held, airborne, out
  of contingency or flying the route alone: the terrain floor (5 m under the leg's minimum safe altitude, never
  above what the route flies there, sooner when sinking), the fences in force (now and 5 s ahead, no further than
  the leg's end on the route), fuel to site (once a second: no site left with its reserve) and conformance (150 m
  off the route for 10 s). A trip starts a recovery (climb to the floor + 30 m, turn 150 m back, divert to the best
  site and land, hold) and sends GuardTrip. Setpoints wait while it lasts. It ends when an upload with another route
  is held (the node re-planned), on Resume, or on the ground.
- **Losing the node with a route held** (two legs or more, airborne) flies contingency *route*: the rest of the
  route from the nearest leg, then the lost-link route, then *land* at its end; without a lost-link route, the
  armed contingency from the route's end. A recovery alone ends when done and the route goes on; a second trip
  alone diverts. With no route held the armed contingency is flown as above, and nothing is guarded under it.

## The node's side

Built in `node/c2-node/src/mcu/`, step 4.

- **Heartbeat** at 10 Hz, from the moment the link is up. A **new session** on every connection.
- **Lost** after 1 s without a State, or when the connection closes: the node redials every second.
- **Setpoints** come from a workload on the asset's node (`SendSetpoint` on the client API, in latitude, longitude
  and altitude). The node turns them into the home frame and checks them against the same envelope the firmware
  holds, refusing with a reason; it refuses them too without contact and during a contingency.
- **Arming and resuming** come from operators (`SetContingency`, `ResumeMission`), routed to the asset's node like
  any order. Resume is refused unless a contingency is being flown.
- **What goes up**: the asset's position, heading, speed and battery from State, and an `autopilot` component with
  an Autopilot health row: failed with no contact, a warning during a contingency ("Contingency") or on a
  solver, envelope or deadline fault, healthy otherwise.
- **Orders** for a flown asset are refused during a contingency, as setpoints are: "Contingency active: resume first".
- **The right firmware.** Given `--mcu-vehicle`, the node sends nothing but the heartbeat until Identity names that
  vehicle: no setpoints, arming or resume. Another vehicle's firmware fails the Autopilot row ("Firmware for
  helicopter") and is logged as an error; the heartbeat goes on, so the vehicle doesn't fly a contingency on top. A
  reconnection has to say again.
- **Monitoring.** Given `--mcu-log <file>`, every ControllerReport is appended to it as a CSV row
  (`firmware/tools/plot.py` draws it). The map shows only the Autopilot row.
- **Trips** (`mcu/trips.rs`): each GuardTrip is a Warning alert saying what was done ("Fuel to GMMX below reserve ·
  diverting"), its fences and sites named from the upload sent, cleared when the recovery ends; after a climb, turn
  away or hold the live order is planned again from where the vehicle is, and its new route ends the recovery.
  From the second trip in a flight, *Planner and monitor disagree*. The asset's `autopilot.guarding` says what is
  held: "route, fences, terrain, fuel to site", or part of it.
- **Guard data** (`mcu/guard.rs`). Once a second the node builds the upload from what it holds: the live order's
  route and its Lost link route (or Back, when home is the best divert), each thinned to the MCU's limits without
  lowering a floor; the keep-ins and keep-outs in force now or later within 5 km of either, nearest first, one fence
  per window, a limit above ground left out (the MCU has no terrain) and a keep-out too big for the vertices left
  sent as its hull, then its circle; and the divert table's three best passing sites, worked out again every minute.
  It sends it when it differs from the last one sent, or when the MCU says it holds another for 3 s (a restart, a
  refusal). No order: no legs and no fences, the sites still.

## The budget the board must meet

Per vehicle: `budget-<vehicle>` (`firmware/tools/budget.cpp`) prints its controller's size and time on this PC
and estimates it on candidate chips; the chip's own `solve_us_max` is the real number.

| | Budget | quadcopter on this PC |
| --- | --- | --- |
| Loop period | 20 ms (50 Hz), with the controller's step under 5 ms | — |
| Controller step, worst case | under 5 ms | the dummy, always 60 iterations: mean 66 µs, slowest 178 µs (the shared MPC: mean 5 µs, slowest 82 µs); about 3.4 ms estimated on a 170 MHz M4F |
| Firmware state, all static | under a quarter of the chip's RAM | 4.2 KB (the controller 3.7 KB) |
| Heap | none | none |

## Golden frames

The values behind each line of `firmware/contract/vectors.txt`. The bytes were made by an independent Python
implementation; both sides must encode these values to exactly those bytes and decode the bytes back to them.

| Name | Session | Seq | Message |
| --- | --- | --- | --- |
| `heartbeat` | `0x1234` | 1 | Heartbeat, `node_ms` 1000 |
| `setpoint` | `0x1234` | 2 | Setpoint, position mode, position (100.5, −20.25, 120), velocity 0, heading 90, speed limit 15, valid 500 ms |
| `arm_return` | `0x1234` | 3 | ArmContingency, return |
| `resume` | `0x1234` | 4 | Resume |
| `state` | `0x00AB` | 7 | State, position mode, no contingency, return armed, position (1.5, 2.5, 30), velocity (0.25, −0.5, 0), heading 45, battery 82 %, last seq 2, uptime 123456 ms |
| `health` | `0x00AB` | 8 | Health, faults `0b10010` (battery low, outside envelope), counters 1, 2, 3, 4, solve 850 µs, 0 overruns |
| `controller` | `0x00AB` | 9 | ControllerReport, uptime 123456 ms, solve 850 µs, 12 iterations, residual 0.03125, converged and saturated, channels (12.5, 8, 3.75, 0) |
| `identity` | `0x00AB` | 10 | Identity, vehicle `quadcopter`, board `nucleo-g474re` |
| `guard_begin` | `0x1234` | 5 | GuardBegin, upload 7, Unix 1794268800 at node clock 2000 ms, 2 legs, 1 lost-link leg, 1 fence, 4 vertices, 1 site, Lost link, reserve 5 % |
| `guard_leg` | `0x1234` | 6 | GuardLeg, upload 7, the route's leg 1, end (1200.5, −350.25, 450), airspeed 32.5, minimum safe 380 |
| `guard_fence` | `0x1234` | 7 | GuardFence, upload 7, fence 0, keep-out, floor, ceiling and window, vertices 0–3, floor 100, ceiling 900, 1794270600 to 1794277800, circle (500, 250) radius 300 |
| `guard_vertices` | `0x1234` | 8 | GuardVertices, upload 7, from 0, 4 of them: (300, 100), (700, 100), (700, 400), (300, 400) |
| `guard_site` | `0x1234` | 9 | GuardSite, upload 7, site 0, airfield, at (−2500, 4000, −120.5), 18.5 % at 4717 m, 3.875 %/km |
| `guard_end` | `0x1234` | 10 | GuardEnd, upload 7 |
| `guard_status` | `0x00AB` | 11 | GuardStatus, holds 7 (2 legs, 1 lost-link leg, 1 fence, 1 site), upload 6 refused as incomplete |
| `guard_trip` | `0x00AB` | 12 | GuardTrip, trip 2, fuel to site, diverting to site 0, upload 7, at (850.5, −1200.25, 140), 3.5 % short |
| `state_route` | `0x00AB` | 13 | State, hold, flying the route alone, return armed, position (−400, 1250.5, 120), velocity (0, 12.5, 0), heading 0, battery 41 %, last seq 9, uptime 654321 ms |

## Building and testing

Firmware, on this PC: `firmware\build.cmd` (MSVC, CMake and Ninja from Visual Studio's Build Tools) builds and runs
its tests. Node: `cargo test -p c2-node --lib mcu` and `cargo test -p c2-node --test mcu` in `node/`. After changing
the contract: `python firmware/tools/vectors.py`, then this page and both test suites.
