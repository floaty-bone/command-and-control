# Firmware per vehicle: log

What was built for this item and how it was checked; fixes and findings under Notes, oldest first. The status at a
glance is in [PROGRESS.md](../../PROGRESS.md), the design in the plan beside this file.

## Firmware per vehicle

The firmware split into shared logic, one folder per vehicle and one per board, with a dummy MPC of the real cost in every vehicle and the controllers reported and logged. See [FIRMWARE_VEHICLES_PLAN.md](FIRMWARE_VEHICLES_PLAN.md).

| Step | What | Status | Commit |
| ---- | ---- | ------ | ------ |
| 1 | The layout | ✅ | `5766fd1` |
| 2 | The controller slot and the dummy MPC | ✅ | `b361c40` |
| 3 | Monitoring | ✅ | `3c5c34f` |
| 4 | The budget | ✅ | `31a2515` |
| 5 | Docs and the full check | ✅ | `14bf86c` |
| — | The real vehicles: renamed, sized per kind | ✅ | `82379fa` |
| — | The STM32H743VIT board folder: compiled, 4/4 suites under QEMU | ✅ | `8694cb2` |
