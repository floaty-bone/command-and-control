# Firmware per vehicle

Follows [HARDWARE_PLAN.md](./HARDWARE_PLAN.md) steps 1–6 (step 7, the board, is unchanged and still waits for it).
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

### Step 2 — The controller slot and the dummy MPC

- `core/controller.hpp` as above; the fallback and the failing check move into the core.
- `controllers/mpc` templated on the horizon; `controllers/dummy`.
- `vehicles/vehicle-a`, `-b`, `-c`, each flying the dummy with its own tuning.
- Flight tests run for every vehicle: go to a point, hold, every contingency, inside the envelope throughout.

*Visible:* `mcu-sitl-vehicle-a/b/c`; BRAVO-2 flies on vehicle-a's dummy. Tests: all vehicles' flights; the real
MPC's own tests still pass.

### Step 3 — Monitoring

- `Controller` and `Identity` in the contract, the golden vectors (Python), C++ and Rust.
- The node logs `Controller` frames to `logs/mcu-<asset>.csv`, and with `--mcu-vehicle` refuses other firmware
  (Autopilot: "Wrong firmware").
- `tools/plot.py`: the log as charts, solve time and convergence over the flight.

*Visible:* a CSV filling while BRAVO-2 flies; the wrong vehicle's firmware refused on the map. Tests: vectors on both
sides; the node's integration tests for logging and the identity check.

### Step 4 — The budget

- Each controller counts its operations per step; `budget-<vehicle>` prints RAM, operations, PC time and the
  estimate per board.

*Visible:* the three vehicles' budgets side by side. Tests: a longer horizon costs proportionally more.

### Step 5 — Docs and the full check

- `firmware/README.md`: the layout, what goes where, how to add a vehicle or a board, how to tune and monitor.
- MCU_CONTRACT, HARDWARE_PLAN, ARCHITECTURE and PROGRESS updated.
- The demo end to end: smoke, drill, the map checked in a browser.

*Visible:* the README. Tests: everything above, once more.

---

## Out of scope

- The real controllers for each vehicle: written and tuned later, one per vehicle, in its folder.
- Different dynamics per vehicle type (fixed-wing, ground): `sim/plant` stays the multirotor model with each
  vehicle's numbers until a vehicle needs its own.
- The board: [HARDWARE_PLAN.md](./HARDWARE_PLAN.md) step 7, as before. Compiling for ARM still needs the downloaded
  toolchain allowed to run.
