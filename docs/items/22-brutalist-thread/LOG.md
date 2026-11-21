# Item 22 log: the brutalist thread

Plan: [BRUTALIST_THREAD_PLAN.md](./BRUTALIST_THREAD_PLAN.md).

| # | Step | Status | Commit |
| - | ---- | ------ | ------ |
| 1 | Data in the data voice | ✅ | aa73abd |
| 2 | The inspector, constructed | ✅ | 38abcd5 |
| 3 | Altitude and time scales as instruments | ✅ | aba84e0 |
| 4 | Readouts on rows | ✅ | 366f7a8 |
| 5 | Controls that step | ✅ | 654bf59 |
| 6 | The marks on the map | ↩ reverted | a07b193 |
| 7 | The shapes themselves | ↩ reverted | 1e23782 |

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

**Step 4 done 2026-11-21.** The battery (`Telemetry.tsx`) is a 23px case with five 3px square cells, lit in the
level's colour to the nearest fifth (one while anything is left) or dark; 25px with its margin as before, so a column
mixing batteries and fuel keeps one edge. `IconStar` joins `icons.tsx` (mitred points, 9px, outline or solid): the
rows' star and the high-value flag in the Tracks table (was a ★ character). The Data column's tick is `IconCheck`
(was a ✓ character). Checked in headless Chrome at 2×: Assets table (0%, 58%, 76%, 77%, 95%, a row's star on
hover), Tracks table.
Notes:
- The fuel gauge keeps its plain bar: five cells don't fit its 12px on whole pixels.

**Step 5 done 2026-11-21.** Every `transition` gone from the interface's CSS (buttons, fields, table rows and
chevrons, the rail, the top bar, section chevrons, stills, the busy cursor): hovers, selection and folding step. The
resize handle still waits 0.1 s before lighting so crossing it doesn't flash, then lights in one step. A key
(`.btn`) inverts while held down: text-coloured face, dark label. Hover is the quiet fill as before. Checkboxes
(`.check`, and the When and Limits popovers' native boxes, now drawn the same) are square boxes that, when on, fill
with a lit square inside a 2px gap. Checked in headless Chrome at 2×: a key held down (mouse never released), a ticked
box (a ticked clone beside the real one: the live picture re-renders the real one each second).
Notes:
- Scrollbars left as they are: already a square thumb that shows only on hover; a drawn track would add pixels
  that tell the operator nothing (principle 6).

**Step 6 done 2026-11-21.** `MarkerOverlay`'s mark shader: one flat 1.5px line in the mark's colour (was mixed 35%
toward white, with a whiter core, a glow, a tint inside and a soft shade), over a hard 1px edge in the ground's dark
tone at 55%. An asset's centre is a 3px square lamp in its colour, dark once it is not heard from (`linkLost`, from
MapView's existing `quiet`). A stale track's frame is 8 dashes round it at 70% (was 45% and blurred); NATO symbols
keep their own look. The threat flag is a solid square in the hostile colour; the high-value star has no dark disc
behind it. Brackets, tags, ellipses, rings and the field of view unchanged. Checked in headless Chrome at 2× on the
real GPU (`--use-angle=d3d11`; swiftshader drew no marks), over the operating area at 20 km, on terrain and on
satellite (snow and dark rock): before and after in `target/tmp/shots-s6/`.
Notes:
- MapView.tsx holds uncommitted planner work; only its `linkLost` line is in this commit.
- This replaces the lit-neon marks of the map-look memory, at the user's request (an overhaul of the asset and
  track marks); the user reviews it in use and reverts this commit if it doesn't suit.

**Step 7 done 2026-11-21** (added at the user's word: the whole shape, not a restyle). `data/disposition.ts`: the
frames are `rect`, `diamond`, `square`, `cross`. `MarkerOverlay`: box distance fields on the pixel grid (rect 13×9,
square 11, diamond to 7px, a stepped cross of 11×5 and 5×11), assets a solid 9px block hollow when the link is lost,
1px lines (antialias 0.35 px), centres snapped to whole pixels, stale frames in 2px checker dashes, flags 3px planes;
the centre-lamp code of step 6 gone. `MapView`: signals two nested squares (13 and 5px), points an open crosshair,
both on half-pixels. `FrameIcon` the same four frames at 12px with 1px mitred lines; `TrackDetail`'s header shows the
frame unless the map draws NATO symbols. Checked in headless Chrome at 2× on the real GPU at 20 km over the operating
area, on terrain and satellite (`target/tmp/shots-s6/shapes2-*`), and the track inspector's header and picker.
Notes:
- MapView.tsx holds uncommitted planner work; only the signal and point lines are in this commit.

**Steps 6 and 7 reverted 2026-11-21.** The user: "i don't like how they look right now can you revert to how they
did way before when they were neon, not matte." The map's marks, signals and points, the disposition frames, the
panel's `FrameIcon` and the track inspector's header are back as they were before a07b193 (the lit neon outlines of
the map-look memory). Steps 1 to 5 stay. Checked in headless Chrome at 2× on the real GPU over the operating area.
MapView.tsx's uncommitted planner work untouched (the two commits reversed as patches, working tree and index).

**Step 3 follow-up 2026-11-21** (the user: "make the slider for setting altitude and time thinner, it's too thick";
"make sure the animation remains smooth, don't load things until the user lets go of the click"). The altitude
column 30 → 22px, ticks 2 and 4px, the shown height a 1px line with a 3px square handle at its left end, the asset's
mark 2px. The time strip 20 → 16px, ticks 2/4/6px, the run's hours and radar's observed band 1px lines, the hour
shown a 1px line with a 3px square at its top. Dragging either scale moves only the scale (and the time label; the
altitude's height read beside its handle); `onChange`, which loads and redraws the weather, runs once on release.
Clicks and keys still apply at once. Checked in headless Chrome at 2×: dragged 4.5 → 9 km, the saved setting
stayed 4,500 mid-drag (readout "9,000 m") and became 9,000 on release; the time label followed a drag to +45 h.
