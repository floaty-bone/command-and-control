# Item 21 log: one design language

Plan: [UI_LANGUAGE_PLAN.md](./UI_LANGUAGE_PLAN.md).

| # | Step | Status | Commit |
| - | ---- | ------ | ------ |
| 1 | Type: Geist and Geist Mono | ✅ | 2f72f58 |
| 2 | Square geometry | ✅ | (this commit) |
| 3 | Icons | | |

**Step 1 done 2026-11-21.** Interface text in Geist Variable, codes and readouts in Geist Mono Variable, both from
`@fontsource-variable` (bundled, no network); Inter and JetBrains Mono removed. The map's place labels
(`MapView` `MAP_FONT`), marker tags and draft labels take the same faces. Weights, sizes and spacing unchanged.
Checked in headless Chrome at 1600×950: Assets table, inspector, top bar and map labels.
Notes:
- Compared against Inter and TeX Gyre Heros (the store's Helvetica clone) at 11px: Heros sets unevenly at that size
  and has only regular and bold; Geist is the same Swiss lineage, drawn for screens.
- `MapView.tsx` held uncommitted planner work; only its font line is in this commit.

**Step 2 done 2026-11-21.** `--r-sm`, `--r-md`, `--r-lg` are 0, and the hard-coded 1px corners (LEDs, bars, swatches)
with them. The small state dots went square as the table's status dots already were: the agent's waiting and job
dots, the threat flag, the performance chart's best point, the map settings slider's thumb. Round on purpose: the
Layers menu's radio (square would read as a checkbox) and the busy spinner. Checked in headless Chrome: map controls,
inspector buttons, video tag.
