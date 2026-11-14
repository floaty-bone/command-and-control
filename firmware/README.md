# Firmware

The flight controller under an asset's node: C++20 for an STM32, with no exceptions, no RTTI and no heap. It takes
setpoints from the node, flies them through the vehicle's controller inside the vehicle's envelope, reports State,
Health, its controller and its identity back up, and flies its contingency on its own when the node goes quiet. The
link is specified in [MCU_CONTRACT.md](../docs/reference/MCU_CONTRACT.md). How it came to be like this:
[HARDWARE_PLAN.md](../docs/items/node-core/HARDWARE_PLAN.md), then [FIRMWARE_VEHICLES_PLAN.md](../docs/items/firmware/FIRMWARE_VEHICLES_PLAN.md).

## What goes where

Every change has one home: the vehicle's numbers, a shared algorithm, or a chip.

| Folder | What | Changes when |
| --- | --- | --- |
| `vehicles/<name>/` | One vehicle: `profile.hpp` (its envelope, its model, its controller's size and tuning) and `vehicle.cpp` (which controller it flies) | You tune that vehicle |
| `controllers/` | The shared controllers: `mpc` (TinyMPC's algorithm, sized by each vehicle), `dummy` (the stand-in every vehicle flies for now), `pid` (the proportional controller, and the fallback) | An algorithm changes, for every vehicle at once |
| `core/` | The same on every vehicle and chip: the link (`wire`), the loop (`autopilot`: heartbeat, setpoints, envelope, contingency, timing, reports), the controller slot (`controller.hpp`) and what a vehicle provides (`vehicle.hpp`) | Rarely |
| `boards/<name>/` | One chip or board: clocks, tick, UART, watchdog, vector table, linker script. `pc` is this PC (`mcu-sitl`), `qemu-m4f` an emulated Cortex-M4F for tests, `bare-metal` the start-up and loop every chip shares | A chip is added |
| `sim/` | The simulated airframe, flying each vehicle's model: in SITL, on the bench board, in the tests | |
| `contract/` | The golden frames both sides are tested against | The contract changes |
| `tests/`, `tools/` | The suites below; `fly.py` (drive `mcu-sitl` by hand), `plot.py` (draw a controller log), `budget.cpp`, `vectors.py`, `stack.py` | |

The three vehicles, cheapest first. Each controller is sized as a typical MPC for that kind of vehicle; the
helicopter's and delta wing's envelopes and models are placeholders until their airframes' numbers are known.

| Vehicle | What | Its MPC | Estimated step on the H743 |
| --- | --- | --- | --- |
| `quadcopter` | BRAVO-2, a quadcopter | Position and velocity, each axis apart (3 × 2 states, 1 input), with the attitude loop under it | 0.6 ms |
| `helicopter` | An electric single-rotor helicopter | One coupled model: 13 states, 4 inputs (collective, two cyclics, tail) | 3.0 ms |
| `delta-vtol` | A turbofan delta wing that takes off and lands vertically | One coupled model across hover, transition and wing-borne flight: 14 states (with the turbofan's spool), 5 inputs | 3.6 ms |

All three fit the STM32H743 within the 5 ms budget; only the quadcopter fits an M4F such as the G474. The delta wing
is sized down to fit (20 knots, 40 iterations); at 30 knots and 50 it would be about 7 ms. If its real MPC needs
more, it runs slower than the 50 Hz loop, or on a companion computer with the MCU keeping the inner loops.

## Building

```
firmware\build.cmd                              every vehicle for this PC, and all the tests
firmware\build-stm32.cmd [vehicle] [board]      one vehicle for a chip (quadcopter, stm32h743vit by default)
```

`build.cmd` needs Visual Studio's Build Tools. It makes, in `build\host`, `mcu-sitl-<vehicle>.exe` for each vehicle
(`npm run dev` starts quadcopter's for BRAVO-2) and `budget-<vehicle>.exe`, and runs:

| Suite | What |
| --- | --- |
| `wire` | Every message against its golden frame, and every way a frame can be bad |
| `autopilot` | The loop: setpoints, envelope, heartbeat, each contingency, expiry, the reports |
| `mpc` | The shared MPC on its own |
| `dummy` | The dummy flies as the proportional controller, and costs more with its size |
| `flight-<vehicle>` | Each vehicle on its own envelope, model and controller: out to a point, hold, return on link loss, land |

`build-stm32.cmd` needs the GNU Arm toolchain and QEMU in `firmware\.tools` ([boards/README.md](boards/README.md)
says how to fetch them, flash the board, and add a chip). It builds `c2-fc.elf`, `.bin` and `.hex` in
`build\<vehicle>-<board>`, then the tests for a Cortex-M4F under QEMU.

## Tuning a vehicle

Everything is in its `profile.hpp`:

```cpp
inline constexpr int kHorizon = 20;     // Knots, kStep_s apart: 5 s ahead.
inline constexpr float kStep_s = 0.25f;
inline constexpr int kProblems = 3;     // One per axis; 1 for a coupled model of the whole vehicle.
inline constexpr int kStates = 2;       // Per problem.
inline constexpr int kInputs = 1;       // Per problem.
inline constexpr int kIterations = 60;
```

A longer horizon looks further ahead and costs more: time grows with the horizon and the iterations (and roughly
with the square of the states), memory with the horizon and the states. The arrays are sized at build time, so a horizon that doesn't fit fails the build, not
the flight. Before flashing, `build\host\budget-quadcopter.exe` prints what it costs:

```
quadcopter
  controller   3680 bytes of RAM; the firmware's state with it 4156 bytes
  each step    191700 floating-point operations at most
  on this PC   mean 70 us, slowest 266 us (3000 steps)

  on a chip, estimated (measure it there: the step must stay under 5 ms of the 20 ms cycle)
  STM32G431 (G4, small)       M4F   170 MHz    32 KB   3.38 ms     17 %  fits
  STM32F411 (F4, low cost)    M4F   100 MHz   128 KB   5.75 ms     29 %  too slow
  …
  STM32H743 (H7)              M7    480 MHz  1024 KB   0.60 ms      3 %  fits
```

The estimate assumes about 3 cycles per operation on an M4F; the board's own number replaces it. For a cheaper chip,
a shorter horizon over the same look-ahead (fewer knots, a longer `kStep_s`) is the first thing to try.

To fly the shared MPC instead of the dummy, change the two lines `vehicle.cpp` points out.

## Watching the controller

Every 100 ms the firmware sends a **ControllerReport**: the slowest step, the most iterations, the largest residual,
whether every step converged, whether any saturated or fell back on the proportional controller, and four channels
the controller fills (the shared ones: distance to the target, speed, commanded acceleration). The node appends each
one to a CSV (`--mcu-log`; the demo writes `node/logs/mcu-a2.csv`), and:

```
python firmware/tools/plot.py node/logs/mcu-a2.csv [--minutes 5] [--show]
```

draws it. The map stays simple: the Autopilot row turns amber when the controller hasn't converged for half a
second, and red with no contact or the wrong firmware.

The firmware also says which vehicle and board it is built for (**Identity**). Started with `--mcu-vehicle
quadcopter`, the node sends nothing but the heartbeat to firmware built for another vehicle.

## Adding a vehicle

1. Copy `vehicles/quadcopter` to `vehicles/<name>` and change `kName` and the numbers in `profile.hpp`.
2. `build.cmd`: it builds `mcu-sitl-<name>`, `budget-<name>` and the `flight-<name>` suite with no other change.
3. Give the node that flies it `--mcu-vehicle <name>`.

A vehicle whose dynamics aren't a multirotor's (the delta wing in forward flight, say) needs its own model in `sim/`
and its own controller in `controllers/`, chosen in its `vehicle.cpp`; the core doesn't change. For now every
vehicle's simulation flies the multirotor model with its own numbers.
