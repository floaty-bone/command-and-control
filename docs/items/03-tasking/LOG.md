# Item 3 — Tasking: log

What was built for this item and how it was checked; fixes and findings under Notes, oldest first. The status at a
glance is in [PROGRESS.md](../../PROGRESS.md), the design in the plan beside this file.

| Step | What | Status | Commit |
| ---- | ---- | ------ | ------ |
| 1 | Task model, catalog, opening orders, nothing drifts | ✅ | `8f8b0a7` |
| 2 | The New Task menu (schema-driven) | ✅ | `3526019` |
| 3 | Orbit | ✅ | `74f03b2` |
| 4 | Investigate a track | ✅ | `9decf98` |
| 5 | Search a zone | ✅ | `cf32e06` |
| 6 | Stop, refusal, failure reasons; scorecard | ✅ | `c44cfb6` |

## Notes

- **Fixed (item 3 step 1): untasked assets drove off forever**, leaving keep-in Cautions that never cleared. Now
  vehicles stop and aircraft circle when they run out of orders.
