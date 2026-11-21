# Item 22 log: the brutalist thread

Plan: [BRUTALIST_THREAD_PLAN.md](./BRUTALIST_THREAD_PLAN.md).

| # | Step | Status | Commit |
| - | ---- | ------ | ------ |
| 1 | Data in the data voice | ✅ | aa73abd |
| 2 | The inspector, constructed | ✅ | 38abcd5 |
| 3 | Altitude and time scales as instruments | ✅ | (this commit) |
| 4 | Readouts on rows | | |
| 5 | Controls that step | | |
| 6 | The marks on the map | | |

**Step 1 done 2026-11-21.** A `.code` role in `index.css` (Geist Mono, beside the figures). Set on: asset callsigns,
track, signal and point ids in the tables (team names stay in the sans), the Tasks table's Asset column, the
inspector's name for an asset, track, signal or point (`InspectorHead code`, also while renaming), the hover card's
title, and `Prop mono` for Position, Target, Tracked by and Near. The map's tag was already in the mono. Checked in
headless Chrome: Assets and Tracks tables, an asset's inspector. `tsc` clean.

**Step 2 done 2026-11-21.** The end of `Inspector.css`: the header's description in mono capitals at 10px (one line
of data after the name), sections under a 2px rule, rows ruled with a new `--rule-faint` hairline (white at 4.5%)
between rows and between the label and value columns, the sections' 3px body padding gone so the rules meet the
bands. Heights unchanged. Checked in headless Chrome at 2×: a track's and an asset's inspector (classification
picker, checkboxes, the retask grid and order rows sit in it cleanly).
Notes:
- "Tracked by" was set in the mono even when it says Lost; now only while it lists callsigns.

**Step 3 done 2026-11-21.** `WeatherStrip`: the altitude scale is 30px wide with KM at its top, a tick every
1,000 m and a longer one every 2,000 m carrying its kilometres as a mono figure (0 to 12). The height shown is a
2px line across the whole column in the bright text colour (was a 3px accent bar with a fill under it; the fill is
gone). The selected asset's height is a 3px lit square on the tick edge. The time scale has hour figures in the mono
every 6 h (12 h when the run is over 96 h), day names in mono capitals at midnight, the hour shown a full-height 2px
bright line, and now a 1px line in the accent (the live thing on the scale). Drag, click and keys unchanged. Checked
in headless Chrome at 2× with wind at 4,500 m and an asset selected.
Notes:
- Vite served a half-written WeatherStrip.tsx after several quick writes (CSS new, time-scale JS old); touching the
  file reloaded it.
