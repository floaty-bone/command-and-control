# Node core: hardware

Phase 7 of [ARCHITECTURE.md §14](../../architecture/ARCHITECTURE.md#14-from-todays-app-to-this). Builds on the gateway and bridges
from [GATEWAY_PLAN.md](./GATEWAY_PLAN.md). This is §2.1: the microcontroller under the node, running our own MPC and
contingency, and the narrow setpoint and heartbeat link between them.

> The firmware has since been reorganised per vehicle ([FIRMWARE_VEHICLES_PLAN.md](../firmware/FIRMWARE_VEHICLES_PLAN.md),
> [firmware/README.md](../../../firmware/README.md)): `firmware/sitl` is now `boards/pc`, `firmware/stm32` is `boards/`,
> the loop `core/vehicle` is `core/autopilot`, the MPC is in `controllers/mpc`, and each vehicle's envelope and
> controller are in `vehicles/<name>`. The notes below keep the names as they were built.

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
| MPC | TinyMPC's algorithm (ADMM over a cached infinite-horizon LQR), written for this problem at a fixed size rather than vendored: TinyMPC sizes its Eigen matrices at run time, which allocates. The vehicle is a multirotor's translational dynamics, three independent double integrators with drag, each its own small MPC with limits on position (the envelope), speed and acceleration. 50 Hz, 20 knots 0.25 s apart (5 s ahead) | No heap, no Eigen, the same work every cycle; three 2-state problems are a few hundred lines. The attitude loop belongs to the airframe and waits until there is one |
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

*As built:* `firmware/` is a CMake project; `firmware\build.cmd` finds Visual Studio's Build Tools, builds with MSVC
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

### Step 3 — MPC on board ✅

- TinyMPC and Eigen vendored in `firmware/vendor`. `core/mpc.hpp` replaces the PD controller: double integrator,
  50 Hz, 20 steps, acceleration and speed limits from the envelope.
- Solve time is measured each cycle and reported in `Health`. Memory and stack sizes go in the contract document as
  the budget the board must meet.

*Visible:* `mcu-sitl` flying a box pattern from a test script, with solve times in its status line. Tests: a step
to a point 100 m off settles without overshooting the speed limit or ever exceeding the acceleration limit; a setpoint
outside the envelope never pulls the vehicle past it.

*As built:* not vendored. `core/mpc.{hpp,cpp}` is TinyMPC's method written out for this problem: `make_cache` solves
the discrete Riccati equation once per set of weights (one for flying to a point, one for holding a velocity),
and `AxisMpc::solve` runs ADMM, a backward pass over the cached gains, a forward pass, projection onto the limits
and the dual update, warm-started from the previous cycle, at most 60 iterations. `Mpc` runs one per axis and shares
the 3D speed and acceleration limits between them along the way the vehicle is going (each keeps at least 30%, to
correct across the line). A target beyond what the horizon can reach is brought in to the furthest reachable point,
which plans the same first knots and lets ADMM settle. `Controller` runs the MPC and keeps the proportional
controller as a fallback for a non-finite result; 25 cycles in a row without converging raise the *solver failed*
fault. Two things found on the way: TinyMPC's terminal term, copied as-is, pulled the vehicle 2 m short of every
target (the terminal weight must be P − ρI, since P already holds ρ); and with no weight on velocity the plan was
lightly damped and overshot by 1.5 m, so the weights are position 1, velocity 2, acceleration 0.3, ρ 4. Tests,
`tests/mpc_test.cpp`: a 100 m step at 15 m/s (top speed 15.02, overshoot 0.00 m); home from 300 m at 20 m/s, where
the MPC overshoots by 0.01 m and the proportional controller of step 2 by 17.8 m; a diagonal climb within its speed
limit; velocity held; a climb under a 100 m ceiling, which stops at 96.5 m, a few metres short and never above. The
commanded acceleration never exceeds the envelope. Budget for the board: the MPC is 3.7 KB of state, the whole
vehicle 4.0 KB, no heap. On this PC, optimised, a step takes 5 µs on average and 82 µs at most (60 iterations on
three axes); a Cortex-M4F is roughly 30–50 times slower, so 2.5–4 ms at worst out of the 20 ms cycle. Step 7
measures it. Live: `fly.py box` flew a 100 m box at 40 m on `mcu-sitl`, 12 m/s on the legs, each corner held
without overshoot, then landed at home; the status line shows the slowest step of the last second.

### Step 4 — The node talks to the MCU ✅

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

*As built:* `node/c2-node/src/mcu/`: `link.rs` dials `--mcu tcp:…` (serial waits for step 7), sends the heartbeat at
10 Hz with a new session per connection, forwards commands, takes in State and Health, counts the flight controller
lost after 1 s without a State, and redials every second. `mod.rs` holds what the node knows (`Mcu`, in the node's
state): the home frame (flat-earth, well under a metre out over 5 km), the envelope with the firmware's figures,
and the **overlay**. Ownership was the design question: the store lets one owner write an entity, and the
simulator owns BRAVO-2 (name, sensors, catalog, tasks). So the planner stays the owner, and the node lays what only
the flight controller knows over every publish of it: position, heading and speed, battery, an `autopilot`
component (connected, mode, active and armed contingency; new in `entity.proto`) and an Autopilot row in
`health.components`, with the roll-up recomputed. It republishes the asset with fresh figures at most 5 times a
second, and at once when the mode or contingency changes. Three requests are new in `api.proto`: `SendSetpoint`
(workloads; refused with a reason outside the envelope, without contact, or in a contingency), `SetContingency`
and `ResumeMission` (operators; routed to the asset's node like an order). The browser takes the autopilot and the
node's row for it (`Asset.autopilot`, `componentsOf`) rather than working it out again. `npm run dev` runs
`scripts/ensure-mcu.mjs`, which builds the firmware and starts `mcu-sitl --start-alt 300`; asset-1 gets `--mcu`,
`--mcu-asset a2` and `--mcu-home 31.0536,-7.9018,5000`. Home is a notional point 300 m under where the demo has
BRAVO-2, since the firmware has no terrain: its "ground" is home's altitude. Tests: `mcu/mod.rs` (frame, envelope
reasons, no contact, the overlay) and `tests/mcu.rs`, a stand-in flight controller on a socket: the asset carries
its reports and keeps its owner, 10 Hz heartbeat, a setpoint outside the envelope refused and never sent, roles,
only Resume in a contingency, and losing it then redialling. The whole node suite passes. Found live and fixed:
`mcu-sitl` swapped in any new connection, so a port check took the link from the node; it now refuses a second
connection while one is live. And on a busy PC (the headless browser rendering the map in software) it missed its
20 ms deadline and BRAVO-2 showed "Missing its loop deadline": the PC build now asks Windows for 1 ms timers and
counts only a 100 ms stall as an overrun, leaving the strict deadline to the board; the overrun fault now means "in
the last second" rather than ever. In the browser, headless: BRAVO-2 at home, 5300 m, 61% from the firmware,
Autopilot healthy; with `mcu-sitl` stopped, "Air · Failed" and "Autopilot: No contact". *Not yet:* the simulator
still moves its own BRAVO-2, which the overlay hides; step 5 makes it plan instead.

### Step 5 — Tasks flown by the MPC ✅

- The simulator stops moving BRAVO-2. For its task it computes what it already computes for the others, where to go
  next, and sends that as a setpoint at 5 Hz instead of moving the asset itself.
- Go-to, orbit, search and investigate all work this way; stop sends a hold.

*Visible:* order BRAVO-2 to investigate a track from the browser and it flies there, turning and slowing as the MPC
allows, visibly smoother than the simulated assets. Test: an extension of `sim:smoke` that orders BRAVO-2 and checks
it arrives.

*As built:* `frontend/sim/flown.ts`. The simulator subscribes to assets too, and any whose entity carries an
`autopilot` is flown: it runs the tasks as for any other asset, which gives a heading and a speed, then puts the
asset back where the node reports it (position, altitude, battery), so distances, task progress and the sensor
sweep all work from the vehicle's real position. Five times a second it sends a position setpoint 5 s ahead along
that heading (at most 15 m/s, inside the 20 m/s envelope), at the asset's cruise altitude, standing 1.5 s; heading
straight for a point (move to, return to base, a search leg), the setpoint stops at the point so the MPC brakes onto
it. A vehicle told to stop gets a hold. No setpoints during a contingency or without contact; a refusal is logged
once. `sim:smoke` step 8 orders BRAVO-2 500 m north-east and checks the order completes near the point, under 16
m/s. Live: it passed (arrived 188 m out, the simulator's 200 m arrival radius, at up to 15.1 m/s); `mcu-sitl`'s log
shows BRAVO-2 flying smooth arcs at 15 m/s and 300 m, solves of 1–2 ms in the debug build, nothing rejected. In the
browser, 29 kn, all healthy. *Fixed on the way:* under the full demo's load (four nodes, the web server, the
headless browser rendering in software) `mcu-sitl` still stalled past 100 ms at times; it now raises its own
priority, as a flight controller has its own chip, which cleared it in three checks under the same load. Speeds
are a small multirotor's now: 29 kn where the simulated BRAVO-2 cruised at 100.

### Step 6 — Contingency drill ✅

- `npm run sim:contingency`: orders BRAVO-2 away, kills asset-1 halfway, waits, restarts it, and checks the vehicle
  went home and is loitering there with the contingency still active.
- In the browser: while the node is down BRAVO-2 shows as offline at its last report; when it is back, the Autopilot
  row reads "Contingency: return" and the asset's right-click menu and panel offer **Resume**. Arm loiter, return or
  land from the same menu.

*Visible:* the drill, run in the browser by hand and by the script. Test: the script, and that tasks refuse to start
while a contingency is active, with "Contingency active: resume first".

*As built:* `npm run sim:contingency` (`frontend/sim/contingency.ts`) watches from ops-1, which stays up: it arms
Return, sends BRAVO-2 1.5 km north-east, kills asset-1's process once BRAVO-2 is 600 m out, waits for asset-1 to be
back and hearing BRAVO-2, and checks the vehicle is flying Return, reaches home (within 30 m) and holds there with
the contingency still active, that an order is refused with "Contingency active: resume first", and that Resume
ends it. The restart comes from the node launcher, which is now each node's **watchdog** (§2.2): a node that stops
is started again after 10 s, reloading from its database, where before one stopping took the whole demo down.
The node refuses orders for a flown asset in a contingency, as it already did setpoints. In the browser, during a
contingency, the activity reads "Returning home" (or "Loitering", "Landing"), the Autopilot row "Contingency" as a
warning, a new "If link lost" row names what is armed, and the panel's one action becomes **Resume**; the
right-click menu offers "Link was lost", Resume, and "If link lost ▸ Loiter / Return home / Land", the last also
in the normal menu. The task under way stays as it was, so Resume picks the mission up where it left off. Live:
the drill passed twice (asset-1 back after 16 s both times; BRAVO-2 home 0 m off). Headless browser, after killing
asset-1: the panel and menu as above; Resume clicked, back to "En route" and Autopilot healthy; Loiter picked from
the submenu, and "If link lost" read Loiter once the flight controller confirmed it.

### Step 7 — On the STM32 (when the board arrives) — compiled and tested under QEMU, not yet run on the chip

- `firmware/stm32`: the toolchain file for `arm-none-eabi-g++`, ST's CMSIS and LL drivers for the board, the 50 Hz
  loop on a timer, the link on USART with DMA through the board's USB serial, the CRC unit, and the independent
  watchdog.
- Bench mode: the simulated vehicle runs on the chip, the same code as SITL.
- `c2-node --mcu serial:COMx:921600`.

*Visible:* the step 6 drill passing with the board in place of `mcu-sitl`. Measured on the chip: the MPC's solve
time, flash, RAM and stack against step 3's budget.

*So far, without the board:* the board is a build setting, since the STM32 depends on the asset: a folder in
`firmware/stm32/boards/` with its CPU flags, `board.cpp` (clocks, tick, UART, watchdog behind `stm32/board.hpp`),
vector table and linker script. The first is the **NUCLEO-G474RE** (Cortex-M4F, 170 MHz from the internal
oscillator, the link on USART2 through the ST-LINK's virtual COM port at 921600 baud, received under interrupt into
a ring buffer, the independent watchdog at 100 ms, the cycle counter for microseconds), with registers set
directly through ST's CMSIS header, vendored with ARM's CMSIS core in `firmware/vendor/cmsis` (Apache-2.0); every
macro used was checked against the header. `stm32/main.cpp` is the loop, in bench mode: the simulated vehicle runs
on the chip, as in SITL. A second "board", `qemu-mps2-an386`, builds the three test suites for a Cortex-M4F with
semihosting, for ctest to run under QEMU. `build-stm32.cmd` builds both, prints flash and RAM, and estimates stack
from `-fstack-usage` (`tools/stack.py`); `tools/get-tools.ps1` fetches the xPack GNU Arm toolchain and QEMU into the
git-ignored `firmware/.tools`. The node takes `--mcu serial:COMx:921600` (`tokio-serial`). See
`firmware/stm32/README.md`. *Not done:* none of the ARM code has been compiled yet: running the downloaded
compiler and emulator needs the user's go-ahead in this environment. The PC build and every PC test are unchanged
and pass.

*Compiled (the user ran `build-stm32.cmd`):* the board is now the **STM32H743VIT** on our own board
(`boards/stm32h743vit`: 480 MHz from the internal oscillator, USART1 on PA9/PA10; see
[FIRMWARE_VEHICLES_PLAN.md](../firmware/FIRMWARE_VEHICLES_PLAN.md)), the default for all three vehicles. The quadcopter's
firmware compiled and linked with GCC 14.2 on the first build: **15.0 KB of flash (0.7 % of 2 MB), 12.6 KB of RAM
(9.8 % of the 128 KB DTCM)**, and about **1.8 KB of stack** for the deepest control cycle (8 KB is kept for it). The
QEMU suites needed two fixes (`__end__` for rdimon's start-up in the linker script; `stack.py` reading GCC's names
whole), then all four passed on the Cortex-M4F: wire, autopilot, MPC, and the quadcopter's flight. *Left for the
board:* flashing it, the drill over its UART, and the controller's real step time against the 0.6 ms estimate.

---

## Out of scope

A real airframe and its attitude loop, sensors (GNSS, IMU) and estimation, the radio link (the node already has the
mesh), and running the MPC for ground vehicles or vessels. Each needs hardware we don't have yet.
