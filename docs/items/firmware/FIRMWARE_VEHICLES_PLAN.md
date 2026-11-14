# Firmware per vehicle

Follows [HARDWARE_PLAN.md](../node-core/HARDWARE_PLAN.md) steps 1–6 (step 7, the board, is unchanged and still waits for it).
There will be three vehicles for now, each with its own controller, and maybe each on a different STM32, picked by
cost. The controller is the part that will be tuned and watched most closely, vehicle by vehicle.

**Goal:** the firmware is organised so that the shared logic (link, contingency, envelope, loop) exists once, each
vehicle is one folder holding only what makes it different (model, tuning, limits, which controller), and each board
is one folder holding only the chip. Any vehicle builds for any board that can carry it. For now every vehicle flies
a **dummy MPC**: a safe simple controller doing the real solver's amount of work, so integration, timing and memory
are realistic on each chip before the real controllers are written. What every controller does each cycle is
reported to the node and logged, for monitoring.

---

## Decisions

| Topic | Choice | Why |
| --- | --- | --- |
| Layout | `core/` (wire, the autopilot loop, envelope, contingency), `controllers/` (shared algorithms: `mpc`, `dummy`, `pid`), `vehicles/<name>/` (`profile.hpp` + `vehicle.cpp`), `boards/<name>/` (`pc`, `nucleo-g474re`, `qemu-m4f`, and `bare-metal/` shared by the chips) | Each change has one obvious home: the vehicle's numbers, a shared algorithm, or a chip |
| Shared solver | One MPC in `controllers/mpc`, sized at build time by each vehicle's horizon. Vehicles never copy it | A solver fix reaches every vehicle and is tested once |
| The controller slot | `core/controller.hpp`: `step(target, measured)` → acceleration, and `stats()` (iterations, residual, converged, saturated, four vehicle-defined channels). The core times it, falls back to the proportional controller if it gives nothing usable, and flags it failing after half a second unconverged | The core never knows which vehicle it runs; every controller is monitored the same way |
| What a vehicle provides | `core/vehicle.hpp`, the counterpart of `board.hpp`: its name, its envelope, its controller, its simulated model. Fixed at build time; static storage, no heap | Same rule as the rest of the firmware |
| The loop | `core/vehicle` (the loop) is renamed `core/autopilot`, since "vehicle" now means the airframe | One word, one meaning |
| Dummy MPC | `controllers/dummy`: commands the proportional controller's output, and runs a fake solve of the real shape (horizon × states × inputs × iterations, three axes, always the full iteration count) on its own arrays. Its size is the vehicle's tuning | The worst-case cost on each chip is known now; the flight is safe and simple |
| The three vehicles | `vehicle-a` (BRAVO-2's multirotor: today's envelope and model), `vehicle-b`, `vehicle-c`: placeholders with their own tuning, renamed when their airframes are known | Names and types aren't decided yet |
| Picking a build | `-DC2_VEHICLE=vehicle-a -DC2_BOARD=nucleo-g474re`. The PC build builds every vehicle (`mcu-sitl-<vehicle>`, its flight tests) | One command tests all three |
| Monitoring | Two new MCU→node messages. `Controller` at 10 Hz: solve time, iterations, residual, flags, four channels. `Identity` at 1 Hz: vehicle, board, firmware version. The node logs every `Controller` frame to `logs/mcu-<asset>.csv` and refuses to fly firmware built for another vehicle | Detail goes to logs to plot; the map's Autopilot row stays one line |
| Budget | `budget-<vehicle>` (PC): the controller's RAM, its operations per step, its time on this PC, and an estimate for each board from its clock. The real number comes from the chip's `solve_us` | Compare horizons before flashing anything |

**Workflow:** one commit per step, marked ✅ here with an *As built* note, and `docs/PROGRESS.md` updated. After
each step: the PC build and its tests pass; from step 1, `npm run sim:smoke` and the contingency drill still pass.

---

## Steps

### Step 1 — The layout ✅

- Move the files: `core/` keeps wire, types, vec and the loop (renamed `autopilot`); `controllers/mpc` and
  `controllers/pid` take the MPC and the proportional controller; `core/plant` becomes `sim/plant`, its constants
  a model each vehicle gives; `sitl/` becomes `boards/pc`, `stm32/` becomes `boards/` (`bare-metal/` for the shared
  start-up, loop and `board.hpp`).
- `core/vehicle.hpp`, and `vehicles/vehicle-a` flying today's MPC, unchanged.
- CMake: `C2_VEHICLE` and `C2_BOARD`; `build.cmd` and `build-stm32.cmd` take them.

*Visible:* the new tree; BRAVO-2 flies exactly as before. Tests: the three suites pass; smoke and drill pass.

*As built:* `core/` (wire, `autopilot`, `controller`, types, vec, and `vehicle.hpp`), `controllers/mpc`,
`controllers/pid` (the proportional controller, split out of `core/controller`), `sim/plant` (now flying a `Model`:
top acceleration, drag, battery drain, noise, defined in `core/types.hpp`), `boards/pc` (was `sitl/`),
`boards/bare-metal` (start-up, the loop, `board.hpp`, the toolchain file), `boards/nucleo-g474re` and
`boards/qemu-m4f` (was `qemu-mps2-an386`). `vehicles/vehicle-a/profile.hpp` holds its envelope and model;
`vehicle.cpp` hands them to the firmware through `core/vehicle.hpp` (`name()`, `envelope()`, `model()`). CMake builds
the shared code as `c2_firmware`, each vehicle as `c2_<vehicle>`, and on the PC `mcu-sitl-<vehicle>` for every folder
in `vehicles/`; `build-stm32.cmd [vehicle] [board]` builds into `build\<vehicle>-<board>`. The loop's test is now
`autopilot_test`; `ensure-mcu.mjs` starts `mcu-sitl-vehicle-a`. Checked: the three suites pass; smoke (BRAVO-2
arrived, at up to 15.2 m/s) and the drill pass. The ARM build files are updated but, as before, not yet compiled.

### Step 2 — The controller slot and the dummy MPC ✅

- `core/controller.hpp` as above; the fallback and the failing check move into the core.
- `controllers/mpc` templated on the horizon; `controllers/dummy`.
- `vehicles/vehicle-a`, `-b`, `-c`, each flying the dummy with its own tuning.
- Flight tests run for every vehicle: go to a point, hold, every contingency, inside the envelope throughout.

*Visible:* `mcu-sitl-vehicle-a/b/c`; BRAVO-2 flies on vehicle-a's dummy. Tests: all vehicles' flights; the real
MPC's own tests still pass.

*As built:* `core/controller.hpp` is the slot: `step()` and `stats()` (`ControllerStats`: iterations, residual,
converged, saturated, four channels). The autopilot is handed the vehicle's controller, times it, clamps what it
commands to the envelope, falls back on `proportional()` if it isn't finite (`fell_back()`), and raises
`kSolverFailed` after 25 cycles unconverged. `controllers/mpc` is `Mpc<Horizon>` with `MpcTuning` (knot spacing,
iterations, tolerance, weights, ρ), its model's drag taken from the vehicle's `Model`; `controllers/pid` adds
`Proportional`, the same controller in the slot; `controllers/dummy` is `DummyMpc<Horizon, States, Inputs>`. Each
`profile.hpp` now sizes its controller (`kHorizon`, `kStep_s`, `kStates`, `kInputs`, `kIterations`) and
`vehicle.cpp` builds it. The three: vehicle-a (BRAVO-2: 20 knots × 0.25 s, 2 states, 1 input, 60 iterations),
vehicle-b (placeholder, slower, a cheaper chip: 10 × 0.5 s, 40 iterations), vehicle-c (placeholder, faster, a bigger
problem: 30 × 0.2 s, 4 states, 2 inputs, 60 iterations). `tests/flight_test.cpp` is built per vehicle
(`flight-vehicle-a/b/c` in ctest, and the vehicle being built under QEMU): out to a point at ¾ of top speed, hold,
return on link loss, land, never outside the envelope or failing. The loop's own test flies `Proportional`. The PC
build is now optimised (RelWithDebInfo), so its times mean something. Checked: 6/6 suites; the real MPC's numbers
unchanged (overshoot 0.01 m, proportional 17.8 m); slowest dummy step on this PC 353 µs (a), 125 µs (b), 719 µs (c);
smoke and the drill pass with BRAVO-2 on the dummy. Flying the proportional controller, BRAVO-2 now overshoots home
by up to ~17 m before settling, as the MPC didn't; that comes back with its real controller.

### Step 3 — Monitoring ✅

- `Controller` and `Identity` in the contract, the golden vectors (Python), C++ and Rust.
- The node logs `Controller` frames to `logs/mcu-<asset>.csv`, and with `--mcu-vehicle` refuses other firmware
  (Autopilot: "Wrong firmware").
- `tools/plot.py`: the log as charts, solve time and convergence over the flight.

*Visible:* a CSV filling while BRAVO-2 flies; the wrong vehicle's firmware refused on the map. Tests: vectors on both
sides; the node's integration tests for logging and the identity check.

*As built:* `ControllerReport` (`0x83`, 29 bytes, 10 Hz: the slowest step, most iterations and largest residual over
five steps, converged / saturated / fell-back flags, the last step's four channels) and `Identity` (`0x84`, 32 bytes,
1 Hz with Health: vehicle and board, 16-byte zero-padded names). Identity carries no firmware version: the
contract's version is in every header, and a build number would mean nothing yet. Both are in `tools/wire.py`,
`vectors.py` (two new golden frames), `core/wire`, `node/…/mcu/wire.rs` and MCU_CONTRACT.md. The autopilot is
handed its identity (`pc` for SITL, the board's folder name on a chip) and builds each report from the controller's
stats. The node: `--mcu-vehicle vehicle-a` holds back everything but the heartbeat until Identity names that vehicle,
fails the Autopilot row with "Firmware for vehicle-b" otherwise, and asks again after every reconnection;
`--mcu-log <file>` appends a CSV row per report (`mcu/log.rs`). `ensure-node.mjs` passes both for asset-1 (log in
`node/logs/`, git-ignored). `tools/plot.py` draws a log: slowest step against the cycle, iterations, residual,
channels, not-converged and fell-back stretches shaded, gaps left as gaps. Checked: firmware 6/6 suites (the loop's
test counts 20 reports and 2 identities in 2 s); node 115 tests, three of them new (logging, wrong firmware,
nothing sent before Identity); smoke and drill pass with the log on; the drill's log plotted (the return home shows
as the distance to the target falling from 580 m to 0); vehicle-b's firmware swapped in under BRAVO-2 showed
"Wrong firmware: vehicle-b" in its panel in headless Chrome. That wrapped in the panel, so it now reads "Firmware for
vehicle-b"; the new text is checked in step 5. During that browser run vehicle-b's firmware lost the heartbeat for a
few seconds and flew Return. It did not happen again in three more browser runs with vehicle-a and the log on; it
looks like headless Chrome's software rendering starving the debug-build node on this PC, and it is one to watch.

### Step 4 — The budget ✅

- Each controller counts its operations per step; `budget-<vehicle>` prints RAM, operations, PC time and the
  estimate per board.

*Visible:* the three vehicles' budgets side by side. Tests: a longer horizon costs proportionally more.

*As built:* `admm_ops(knots, states, inputs, iterations)` in `controllers/mpc` counts a step's floating-point
operations at most (both the MPC and the dummy report theirs); each vehicle's `controller_cost()` gives its
controller's size and operations. `tools/budget.cpp` is built as `budget-<vehicle>`: the controller's RAM and the
firmware state with it, its operations per step, its time on this PC over 3000 steps of flight, and an estimate on
five candidate chips (G431, G474, F411, F405, H743) at a guessed 3 cycles per operation on an M4F and 1.5 on an M7,
marked as fitting if the step is under 5 ms and the state under a quarter of the RAM. `tests/dummy_test.cpp`: the
dummy commands exactly what the proportional controller does; operations double with the horizon or the
iterations; memory doubles with the horizon; a 40-knot step takes 1.94× a 20-knot one on this PC. The budgets now:

| | Controller | Operations a step | This PC, mean / slowest | M4F at 170 MHz, estimated |
| --- | --- | --- | --- | --- |
| vehicle-a (20 × 2 × 1, 60 it.) | 3.7 KB | 191,700 | 66 / 178 µs | 3.4 ms: fits a G431, G474, F405; not an F411 (5.8 ms) |
| vehicle-b (10 × 2 × 1, 40 it.) | 1.9 KB | 61,800 | 22 / 94 µs | 1.1 ms: fits all five |
| vehicle-c (30 × 4 × 2, 60 it.) | 10.9 KB | 936,360 | 191 / 503 µs | 16.5 ms: too slow for every M4F; an H743 at 2.9 ms |

The estimates are only as good as the cycles-per-operation guess; the first number from the board replaces it.

### Step 5 — Docs and the full check ✅

- `firmware/README.md`: the layout, what goes where, how to add a vehicle or a board, how to tune and monitor.
- MCU_CONTRACT, HARDWARE_PLAN, ARCHITECTURE and PROGRESS updated.
- The demo end to end: smoke, drill, the map checked in a browser.

*Visible:* the README. Tests: everything above, once more.

*As built:* `firmware/README.md`: what goes where, building, the suites, tuning a vehicle (with the budget's
output), watching the controller, adding a vehicle. `boards/README.md` points to it and to the board's identity and
solve time. HARDWARE_PLAN says up front where its paths moved; MCU_CONTRACT's budget is per vehicle now;
ARCHITECTURE §13 and PROGRESS's run instructions name `mcu-sitl-vehicle-a`, `budget-<vehicle>` and `plot.py`.
Checked: firmware 7/7 suites, node 115 tests; `npm run dev` with asset-1 reporting "flight controller firmware
vehicle-a pc"; smoke (BRAVO-2 arrived at up to 14.7 m/s) and the drill pass; in headless Chrome BRAVO-2's Autopilot
row reads "Healthy", and with vehicle-b's firmware swapped in, "Firmware for vehicle-b" on one line, BRAVO-2
"Air · Failed", no heartbeat lost. Still not compiled for ARM: `build-stm32.cmd` needs the downloaded toolchain
allowed to run (HARDWARE_PLAN step 7).

### Afterwards — the real vehicles ✅

The three are now known, cheapest first: a quadcopter (BRAVO-2), an electric single-rotor helicopter, and a turbofan
delta wing that takes off and lands vertically. The board for all three is the STM32H743VIT (480 MHz Cortex-M7).

*As built:* the folders are renamed `quadcopter`, `helicopter` and `delta-vtol` (everywhere: CMake, the scripts, the
node's tests, the golden `identity` frame, the docs above this section keep the old names). Each profile gains
`kProblems`: 3 for a vehicle controlled axis by axis, 1 for a coupled model of the whole vehicle; the dummy and
`admm_ops` take it. Each dummy is sized as a typical MPC for its kind of vehicle: quadcopter unchanged (3 × 20
knots × 2 states × 1 input, 60 iterations: 0.6 ms on the H743 estimated); helicopter one coupled model of 13 states
and 4 inputs over 20 knots, 40 iterations (3.0 ms); delta-vtol 14 states and 5 inputs over 20 knots, 40 iterations
(3.6 ms), sized down to fit, since 30 knots and 50 iterations would be about 7 ms. Only the quadcopter fits an M4F.
The helicopter's and delta wing's envelopes and models are still placeholders. Checked: firmware 7/7 suites (`dummy`
now checks a coupled model's cost), node tests, smoke and drill.

*The H743 board:* `boards/stm32h743vit`, for the board being designed, kept simple: 480 MHz from the internal
oscillator (PLL1 /4 ×60 /2, voltage scale 0, so no crystal is needed and a revision V chip is), the LDO supply,
caches on, the firmware's RAM in the 128 KB DTCM, the link on USART1 (PA9/PA10), the same tick, watchdog and UART
code as the Nucleo. ST's H7 CMSIS headers in `vendor/cmsis/device-h7`, and Arm's `core_cm7.h` and `cachel1_armv7.h`
from the same CMSIS 5.9.0 release as the M4's. It is now the default for `build-stm32.cmd` and listed in the budget.
Not yet compiled: the first ARM build is the user's `build-stm32.cmd` run.

---

## Out of scope

- The real controllers for each vehicle: written and tuned later, one per vehicle, in its folder.
- Different dynamics per vehicle type (fixed-wing, ground): `sim/plant` stays the multirotor model with each
  vehicle's numbers until a vehicle needs its own.
- The board: [HARDWARE_PLAN.md](../node-core/HARDWARE_PLAN.md) step 7, as before. Compiling for ARM still needs the downloaded
  toolchain allowed to run.
