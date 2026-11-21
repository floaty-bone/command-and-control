# Item 21 log: one design language

Plan: [UI_LANGUAGE_PLAN.md](./UI_LANGUAGE_PLAN.md).

| # | Step | Status | Commit |
| - | ---- | ------ | ------ |
| 1 | Type: Geist and Geist Mono | ✅ | (this commit) |
| 2 | Square geometry | | |
| 3 | Icons | | |

**Step 1 done 2026-11-21.** Interface text in Geist Variable, codes and readouts in Geist Mono Variable, both from
`@fontsource-variable` (bundled, no network); Inter and JetBrains Mono removed. The map's place labels
(`MapView` `MAP_FONT`), marker tags and draft labels take the same faces. Weights, sizes and spacing unchanged.
Checked in headless Chrome at 1600×950: Assets table, inspector, top bar and map labels.
Notes:
- Compared against Inter and TeX Gyre Heros (the store's Helvetica clone) at 11px: Heros sets unevenly at that size
  and has only regular and bold; Geist is the same Swiss lineage, drawn for screens.
- `MapView.tsx` held uncommitted planner work; only its font line is in this commit.
