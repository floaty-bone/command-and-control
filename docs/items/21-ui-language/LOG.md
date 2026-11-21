# Item 21 log: one design language

Plan: [UI_LANGUAGE_PLAN.md](./UI_LANGUAGE_PLAN.md).

| # | Step | Status | Commit |
| - | ---- | ------ | ------ |
| 1 | Type: Geist and Geist Mono | ✅ | 2f72f58 |
| 2 | Square geometry | ✅ | 348ea72 |
| 3 | Icons | ✅ | 09cfdb5 |
| 4 | Type roles | ✅ | acf8d2f |
| 5 | Solid frames | ✅ | (this commit) |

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

**Step 3 done 2026-11-21.** One icon set, `frontend/src/components/icons.tsx` (plus, close, chevron, sort, triangle,
search, trash, clock, stop, play, check, layers, settings, gauge, copy, route, sounding), each drawn at the size it is
shown so its 1px lines sit on single pixel rows; 18 components use it in place of their own inline SVGs (round caps,
1.1–1.4px strokes and rounded rects gone). The map settings gear became the rail's sliders; the asset's agent mark the
rail's prompt and cursor; the Layers checkbox square. The rail's icons are shown at 15px, the size they are drawn.
The rail's open tab stays an inverted key (aa9df32), the user's choice. Untouched: NATO frames, zone and task glyphs,
instruments, charts, the favourite star. Checked in headless Chrome at 2×: rail, panel header, search, table
chevrons, inspector, map controls. `tsc` clean in these files (two errors elsewhere, unchanged).
Notes:
- The Layers menu and the map's context menu did not open under headless Chrome's synthetic clicks, so their
  checkbox, chevrons and check mark were not seen; they are the same components as the ones checked.

**Step 4 done 2026-11-21.** One block at the end of `index.css`: `.section-label`, `.table__head`, `.table__group` and
`.prop-section__title` in Geist Mono, 10px, regular, capitals, 0.04em; numeric cells, group and panel counts, rail
badges and the top bar's counts in Geist Mono. `:root` in front of each so they win over the components' rules.
Table headers sit in their own span so a long one ends in an ellipsis. Checked in headless Chrome at 2×: Tracks and
Assets tables, inspector sections.
Notes:
- **Dot-matrix icons tried and dropped** (prototype at 1× and 3×): 1px dots too faint, 2px pixels read as game
  graphics, 2px dots on a 5×5 grid too coarse for alerts and settings. The icons stay lines plus one solid part.

**Step 5 done 2026-11-21.** `FrameIcon` fills the frame in its disposition's colour (the picker's chosen frame, the
disposition menus); a choice not taken stays a grey outline. The map's marks are drawn by MarkerOverlay and are
unchanged (the lit outlines of map-look). Checked in headless Chrome at 2×: the track inspector's picker.
