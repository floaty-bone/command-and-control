# Node core: hardware

Phase 7 of [ARCHITECTURE.md §14](../ARCHITECTURE.md#14-from-todays-app-to-this). Builds on the gateway and bridges
from [GATEWAY_PLAN.md](./GATEWAY_PLAN.md). This is §2.1: the microcontroller under the node, running our own MPC and
contingency, and the narrow setpoint and heartbeat link between them.

**Goal:** one of the demo's UAVs is flown by firmware instead of the simulator. The firmware runs an MPC that tracks
setpoints from the asset node, reports its state and health back up, and flies its contingency on its own when the
node goes quiet. Killing the asset node mid-mission makes the vehicle return home; the map shows where it went once
the node is back. All of it runs on this PC first (the firmware built for Windows, with a simulated vehicle), then
unchanged on an STM32 board once it arrives.

---

## Decisions

| Topic | Choice | Why |
| --- | --- | --- |
| Microcontroller | STM32. The board is picked when it arrives; the plan assumes a Cortex-M4F or better (F4, G4, H7), single-precision FPU | The MPC is float maths at 50 Hz; without an FPU it doesn't fit |
| Language | C++20, freestanding subset: no exceptions, no RTTI, no heap after start-up, no `std::` containers that allocate. `std::array`, `std::span`, `std::optional` are fine | Replaces "C" in §13. Types and `constexpr` catch mistakes C lets through, at no runtime cost |
| Layout | `firmware/core` is portable: the wire contract, the validator, the heartbeat watchdog, contingency and the controller. `firmware/sitl` runs it on Windows against a simulated vehicle. `firmware/stm32` is the board glue, added last | The code that matters is tested on the PC every build; the board only adds a UART, a timer and a watchdog |
| Building | CMake + Ninja. MSVC for the PC build (already installed with VS Build Tools), `arm-none-eabi-g++` for the board. Tests are plain `ctest` executables, no framework | No new tools until the board arrives |
| Wire format | Fixed little-endian layout, versioned. Each frame: `version u8, type u8, session u16, seq u32`, the body, then CRC-32; COBS-encoded with a `0x00` delimiter. Every frame is under 64 bytes | Protobuf (nanopb) and MAVLink are both much more than a dozen fixed messages need. It is the common CRC-32 (Ethernet, zlib); the CRC unit on G4 and H7 parts computes it in hardware, an F4 uses a 1 KB table. COBS resynchronises after any lost byte |
| One contract, two sides | Written down in `docs/reference/MCU_CONTRACT.md`, with golden byte vectors in `firmware/contract/vectors.txt` that the C++ and Rust tests both read | A field moved on one side and not the other fails a test, not a flight |
| Coordinates | Local east-north-up metres from home. The node converts to and from latitude and longitude, given the vehicle's home | The MCU does no geodesy |
| Validation, MCU side | Wrong version, bad CRC, a seq that doesn't increase, or a field outside the vehicle's envelope (speed, altitude, distance from home): dropped and counted, the last good setpoint kept. A new session from the node (it restarted) resets the seq | §2.1. A fault upstream can't push the vehicle outside its envelope |
| Validation, node side | The core checks every setpoint intent against the same envelope before sending it, and refuses it with a reason | §2.3: workloads publish intents, the core validates. The MCU checking again is defence in depth, not the only check |
| Heartbeat | The node sends one every 100 ms. 500 ms of silence (per vehicle, set in the firmware) and the MCU flies its armed contingency | §2.1 |
| Contingency | Loiter, return or land, armed by the node (default return). Once in contingency the MCU stays there when the heartbeat comes back, until the operator sends Resume | A link that flaps must not make the vehicle flap between the mission and going home |
| Setpoint expiry | Each setpoint carries `valid_for_ms`. Expired without a new one, the MCU holds its position | A planner that stalls while the heartbeat continues is still caught |
| MPC | TinyMPC (MIT, C++ on Eigen), built for MCUs. The vehicle is modelled as a multirotor's translational dynamics, a double integrator in 3D, with limits on acceleration and speed. 50 Hz, a 20-step horizon | Linear, small and well understood. The attitude loop belongs to the airframe and waits until there is one |
| Simulated vehicle | The same double integrator plus drag and a little noise, with a battery that drains with acceleration. In SITL it runs in the same process; on the bench board, on the chip | One plant model everywhere, so SITL and the board can be compared |
| The link | A byte stream. In SITL a TCP socket on `127.0.0.1:5760` stands in for the UART; on the board a USB serial port. `c2-node --mcu tcp:127.0.0.1:5760` or `--mcu serial:COM5:921600` | The node code can't tell the difference |
| Which asset | One demo UAV (BRAVO-2, `a2`) is flown by the firmware. The simulator stops moving it and instead plans its setpoints from its task | §2.3: the planner is a workload. Everything else in the demo is unchanged |

**Workflow:** one commit per step, with the step marked ✅ here and an *As built* note, and `docs/PROGRESS.md`
updated. Steps 1–6 need no hardware. Step 7 waits for the board.

---

## Steps

### Step 1 — The wire contract ✅

- `firmware/` as a CMake project with `core` as a library. `core/wire.hpp`: the messages as plain structs, `encode`
  and `decode` with COBS and CRC-32, and a frame reader that is fed bytes one at a time.
- Node to MCU: `Heartbeat`, `Setpoint` (mode, position, velocity, yaw, speed limit, `valid_for_ms`),
  `ArmContingency`, `Resume`. MCU to node: `State` (mode, active contingency, position, velocity, yaw, battery,
  last accepted seq) at 25 Hz, `Health` (fault flags, reject counters, MPC solve time) at 1 Hz.
- `node/c2-node/src/mcu/wire.rs`: the same, in Rust.
- `docs/reference/MCU_CONTRACT.md` and `firmware/contract/vectors.txt`.

*Visible:* the contract document, and both test suites passing on the same bytes. Tests: every message round-trips
on each side and matches its golden vector; a flipped bit, a short frame, a wrong version and garbage between frames
are each rejected without losing the next good frame.

*As built:* `firmware/` is a CMake project; `firmwareuild.cmd` finds Visual Studio's Build Tools, builds with MSVC
and Ninja (`/W4 /WX`), and runs `ctest`. `core/wire.{hpp,cpp}`: the messages as structs, a `std::variant` of them, a
`Frame` with session and seq, `encode` into a fixed 64-byte buffer and `decode` returning the frame or an `Error`
(COBS, length, CRC, version, type, field), and a `Reader` fed one byte at a time. No heap, no exceptions, a
`constexpr` CRC table. `node/c2-node/src/mcu/wire.rs` is the same in Rust. The golden frames in
`firmware/contract/vectors.txt` were made by a third, independent implementation in Python, so neither side checks
itself; both encode the values in `docs/reference/MCU_CONTRACT.md` to those bytes and decode them back. Tests on
both sides: the CRC check value; every golden frame both ways; every single flipped bit of a frame is rejected and
the frame after it still reads; garbage and a 200-byte flood cost only themselves; a frame cut short; and well-formed
frames the contract refuses (version 2, an unknown type, a short body, arming "none", contingency 4, a NaN). Two
small departures from the step's list: arming takes no timeout, since the plan fixes it in the firmware per vehicle;
and `Health` carries `overruns` too, for step 7's timing.

### Step 2 — Firmware on the PC ✅

- `core/vehicle.hpp`: the loop, as one `step(now)` called at 50 Hz. It takes frames in, validates them, keeps the
  setpoint, watches the heartbeat, runs contingency, and sends `State` and `Health` out.
- A plain PD position controller for now, so the loop can be tested before the MPC.
- `firmware/sitl`: `mcu-sitl.exe` runs the loop in real time against the simulated vehicle, serving the link on
  `127.0.0.1:5760`, and prints one status line a second.

*Visible:* `mcu-sitl` running, holding at home, and logging contingency when nothing talks to it. Tests: a good
setpoint is followed; an out-of-envelope one is refused and counted; 500 ms without a heartbeat flies the armed
contingency; the heartbeat coming back doesn't end it, Resume does; an expired setpoint holds position.

*As built:* `core/vehicle.{hpp,cpp}` is the loop: `receive(byte, now)` and `step(now, measured)` returning the
acceleration to command, writing `State` (25 Hz, every other cycle, rather than 20 Hz) and `Health` (1 Hz) to a
`Link`. `core/controller` is the cascaded proportional controller; `core/plant` the simulated vehicle (double
integrator, drag, a battery draining with effort, seeded noise); `core/types.hpp` the `Envelope`, compiled in.
`sitl/main.cpp` builds `mcu-sitl.exe`: real time at 50 Hz, one node at a time on `127.0.0.1:5760` (a new connection
replaces the old), a status line a second. `tools/fly.py` plays the node by hand, on `tools/wire.py`, which also
now generates the golden frames (`tools/vectors.py`, same bytes). The behaviour is written down in MCU_CONTRACT.md.
Two rules the plan didn't spell out: the watchdog only arms after the first heartbeat, so a vehicle powered up
before its node isn't sent home; and a vehicle on the ground stays there whatever is armed, so a lost link never
takes off. Setpoints are only taken while the heartbeat is fresh. Tests, `tests/vehicle_test.cpp`, nine of them on
the simulated vehicle: the plan's five, plus loiter and land, the ground rule, silence before the first heartbeat,
and the link's rules (replay, new session, garbage, the node sending State, telemetry rates). Lengthening the
timeout to 5 s fails six checks, so they bite. Live: `fly.py drill` against `mcu-sitl` flew out to (150, 100, 40),
went to return 0.5 s after the node fell silent, kept returning when it came back, resumed, and landed at home.
*Seen:* coming home at 19.5 m/s the proportional controller brakes late and overshoots home by about 17 m before
settling. That is what step 3's MPC is for; its test there checks that it doesn't.

### Step 3 — MPC on board

- TinyMPC and Eigen vendored in `firmware/vendor`. `core/mpc.hpp` replaces the PD controller: double integrator,
  50 Hz, 20 steps, acceleration and speed limits from the envelope.
- Solve time is measured each cycle and reported in `Health`. Memory and stack sizes go in the contract document as
  the budget the board must meet.

*Visible:* `mcu-sitl` flying a box pattern from a test script, with solve times in its status line. Tests: a step
to a point 100 m off settles without overshooting the speed limit or ever exceeding the acceleration limit; a setpoint
outside the envelope never pulls the vehicle past it.

### Step 4 — The node talks to the MCU

- `src/mcu/link.rs`: `--mcu tcp:…` connects (and reconnects), sends the heartbeat at 10 Hz with a session that is new
  on every start, and checks and forwards setpoint intents.
- `--mcu-asset a2 --mcu-home lat,lon,alt`: the node publishes that asset's position, speed and heading from
  `State`, its battery as `powerState`, and an **Autopilot** component in its health (OK, degraded on rejected
  frames or slow solves, and the active contingency named in its message).
- A `SendSetpoint` call on the client API, which only the asset's own node accepts and only from a local workload.
- `npm run dev` starts `mcu-sitl` alongside the nodes.

*Visible:* BRAVO-2 on the map, holding over home, its position and battery coming from the firmware. The asset panel
shows the Autopilot component. Test: a setpoint outside the envelope is refused by the node with a reason and never
reaches the MCU; the link dropping and coming back reconnects by itself.

### Step 5 — Tasks flown by the MPC

- The simulator stops moving BRAVO-2. For its task it computes what it already computes for the others, where to go
  next, and sends that as a setpoint at 5 Hz instead of moving the asset itself.
- Go-to, orbit, search and investigate all work this way; stop sends a hold.

*Visible:* order BRAVO-2 to investigate a track from the browser and it flies there, turning and slowing as the MPC
allows, visibly smoother than the simulated assets. Test: an extension of `sim:smoke` that orders BRAVO-2 and checks
it arrives.

### Step 6 — Contingency drill

- `npm run sim:contingency`: orders BRAVO-2 away, kills asset-1 halfway, waits, restarts it, and checks the vehicle
  went home and is loitering there with the contingency still active.
- In the browser: while the node is down BRAVO-2 shows as offline at its last report; when it is back, the Autopilot
  row reads "Contingency: return" and the asset's right-click menu and panel offer **Resume**. Arm loiter, return or
  land from the same menu.

*Visible:* the drill, run in the browser by hand and by the script. Test: the script, and that tasks refuse to start
while a contingency is active, with "Contingency active: resume first".

### Step 7 — On the STM32 (when the board arrives)

- `firmware/stm32`: the toolchain file for `arm-none-eabi-g++`, ST's CMSIS and LL drivers for the board, the 50 Hz
  loop on a timer, the link on USART with DMA through the board's USB serial, the CRC unit, and the independent
  watchdog.
- Bench mode: the simulated vehicle runs on the chip, the same code as SITL.
- `c2-node --mcu serial:COMx:921600`.

*Visible:* the step 6 drill passing with the board in place of `mcu-sitl`. Measured on the chip: the MPC's solve
time, flash, RAM and stack against step 3's budget.

---

## Out of scope

A real airframe and its attitude loop, sensors (GNSS, IMU) and estimation, the radio link (the node already has the
mesh), and running the MPC for ground vehicles or vessels. Each needs hardware we don't have yet.
