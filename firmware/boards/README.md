# The firmware on an STM32

The same firmware as `mcu-sitl` (`core/`, the controllers and one vehicle; see [../README.md](../README.md)), on the
board: the 50 Hz loop on the chip's tick, the link
to the node on its UART, an independent watchdog. Until there is an airframe it runs in **bench mode**: the simulated
vehicle runs on the chip too, so the node, the map and the contingency drill work exactly as with `mcu-sitl`.
See [HARDWARE_PLAN.md](../../docs/items/node-core/HARDWARE_PLAN.md) step 7.

## Tools

The GNU Arm toolchain and QEMU go in `firmware/.tools` (git-ignored), nothing installed system-wide:

```
powershell -ExecutionPolicy Bypass -File firmware\tools\get-tools.ps1
```

CMake and Ninja come from Visual Studio's Build Tools, as for the PC build.

## Build and test

```
firmware\build-stm32.cmd                      # quadcopter on the STM32H743VIT
firmware\build-stm32.cmd <vehicle> <board>    # another vehicle (vehicles/) or board (boards/)
```

It builds `build\<vehicle>-<board>\c2-fc.elf`, `.bin` and `.hex`, prints flash and RAM used and the estimated stack,
then builds the test suites (wire, autopilot, MPC, and the vehicle's flight) for a Cortex-M4F and runs them under
QEMU's `mps2-an386` (`boards/qemu-m4f`), so the code is checked on the instruction set and FPU the board has.

## The boards

| Board | Chip | Clock | The link | Notes |
| --- | --- | --- | --- | --- |
| `stm32h743vit` | STM32H743VIT, on our own board | 480 MHz from the internal oscillator, no crystal needed | USART1: PA9 TX, PA10 RX, 921600 baud | The board for all three vehicles. Firmware RAM in the 128 KB DTCM, caches on. 480 MHz needs a revision V chip. The pins and clock are in `board.cpp`, to change when the schematic settles |
| `nucleo-g474re` | STM32G474RE on ST's NUCLEO-G474RE | 170 MHz | USART2 through the ST-LINK's USB COM port | A cheap M4F to compare against; fits the quadcopter only |

## On the board

1. Flash `build\<vehicle>-<board>\c2-fc.bin` with an ST-LINK and STM32CubeProgrammer (a Nucleo also shows up as a
   drive to copy it onto).
2. Connect the link's UART to the PC through a USB-serial adapter (TX to RX, RX to TX, ground to ground; 3.3 V).
3. In `frontend/scripts/ensure-node.mjs`, give asset-1 `serial:COMx:921600` instead of `tcp:127.0.0.1:5760`, with
   the adapter's COM port, and don't start `mcu-sitl-quadcopter`.
4. `npm run dev`, then `npm run sim:contingency`: the drill, with the board as BRAVO-2's flight controller.

`Health` reports the controller's slowest step each second (`solve_us_max`), and the controller log has it ten
times a second: that is the number to put against `budget-<vehicle>`'s estimate. The board reports its folder's
name in Identity.

## Another board

The STM32 depends on the asset, so a board is a folder in `boards/`:

| File | What |
| --- | --- |
| `cpu.cmake` | The CPU flags: `-mcpu=cortex-m4 -mfpu=fpv4-sp-d16` for an F4 or G4, `-mcpu=cortex-m7 -mfpu=fpv5-d16` for an F7 or H7. Hard float either way |
| `board.cpp` | `bare-metal/board.hpp` for it: clocks, the millisecond tick, the UART the link is on, the watchdog |
| `vectors.cpp` | Its vector table: reset, the tick, the UART's interrupt |
| `link.ld` | Its flash and RAM |
| `board.cmake` | The `c2-fc` target, from `bare-metal/` and the vehicle's library, with its CMSIS device header from `vendor/cmsis` |

Copy `nucleo-g474re`, change those, and add the chip's CMSIS device headers under `vendor/cmsis` (ST publishes
them per family, Apache-2.0, as `cmsis_device_<family>`).
