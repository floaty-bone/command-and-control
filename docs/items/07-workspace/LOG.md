# Item 7 — Workspace: log

What was built for this item and how it was checked; fixes and findings under Notes, oldest first. The status at a
glance is in [PROGRESS.md](../../PROGRESS.md), the design in the plan beside this file.

The app reads and works like a desktop professional tool rather than a phone app: tables, panel tabs, a status
bar, the keyboard. See [WORKSPACE_PLAN.md](WORKSPACE_PLAN.md).

| Step | What | Status | Commit |
| ---- | ---- | ------ | ------ |
| 1 | Tables for Tasks and Alerts | ✅ | `01b7f05`, `de15c6f` |
| 2 | Tables everywhere, and sorting | ✅ | `077c534`, `79f133c` |
| 3 | Panel tabs | ✖ dropped: the icon rail stays | |
| 4 | The status bar | | |
| 5 | The keyboard | | |
| 6 | The inspector as a property grid | ✅ | `b7fc758` |

**Detailed telemetry** ([TELEMETRY_PLAN.md](TELEMETRY_PLAN.md)) ✅. Entities carry a `Telemetry` component:
attitude and a list of gauges (`Reading`: value, scale, caution and warning limits), which the simulator works out
from each asset's state. The Telemetry tab reads it as a glass cockpit does: a primary flight display (attitude,
speed and altitude tapes, vertical speed, heading), then the engine's or motors' primary gauges as EICAS dials,
then its camera, the charts and the rest, and last every reading by system, amber or red past its limits;
only the deep detail (electrical, air data) is folded, with any limit crossed counted in its header. The flight
display keeps an instrument's proportions at any width. A pop-out tool opens it as a window of its own
(`?view=telemetry&asset=<id>`) for a second screen. The simulator now steps by real elapsed time, so its clock no
longer falls behind the node's over a long run.

**Vehicle types** ([VEHICLES_PLAN.md](VEHICLES_PLAN.md)) ✅. Everything particular to a kind of vehicle is
one file in `frontend/src/vehicles/` (name, domain, power and endurance, cruise, sensor, orders, telemetry), built
from shared telemetry blocks, so adding a vehicle is writing one file ([vehicles/README.md](../../../frontend/src/vehicles/README.md)).
The fleet: ALPHA-1 the turbojet delta wing, BRAVO-2 the quadcopter, GOLF-7 an electric helicopter, and the ground
robots. Each reports only the systems it has; the type travels as `ontology.specific_type`.

**The asset panel for an automated system.** The operator doesn't watch telemetry, so an asset's panel shows only
what a decision needs: its orders first, its current order, its camera, and, only when the machine has a problem,
one line per problem fused from its link, health and any reading past a limit (`data/attention.ts`). Its telemetry
is behind a gauge icon in the header, where the pop-out to its own window is too. After Lattice's and Palantir's documented
patterns, it also lists its context (the zones it is in, its target, the tracks within 1 km, as links), holds an
engage for the operator's confirmation in a review strip whichever way it was ordered, and keeps a folded log of
its recent activity (its orders' handshake, alerts raised and cleared).

**Restyle after Ableton Live and Cubase** (`290346c`). `CLAUDE.md` now names Ableton Live (every pixel
intentional) and Cubase (depth without clutter) as the references for feel, never their music-specific parts.
Across the frontend: flat surfaces in hairline frames; 3 px corners on controls and 4 px on what floats; buttons
framed, filling only on hover, with no blue or red blocks (primary is a brighter grey, destructive red text in a
red frame); square indicator lights for every status dot; section and group headers as flat bands; joined
cells for the top bar's status, the map controls and every segmented control; compact dropdowns and menus
with neutral highlights; a crisp 1 px icon rail; heights rounded to whole pixels so text stays sharp. Asset
telemetry draws as marks (`Telemetry.tsx`): a heading arrow, and what is left as a battery cell or, for an aircraft
on jet fuel, a pump icon and its level. What it runs on is on the wire as `PowerState.type` (`PowerType`, unset meaning
battery), and labels, health rows, alerts and refusals say Battery or Fuel to match. An asset's panel has two tabs,
Overview and Telemetry. Overview adds link bars to Last heard and small trends to altitude and speed; Telemetry
charts altitude, speed and power over the last ten minutes, with a heading dial, climb, endurance, use rate,
how often it reports, its autopilot and its sensor's range. The history is recorded in the browser from the
live picture (`lib/useTelemetry.ts`), so it starts when the page opens: the gateway keeps positions only.

## Notes

- **Slimmer chrome.** The top bar is 36 px (was 44) and the icon rail 36 px wide with 28 px buttons
  and 18 px glyphs; the rail's width is now `--rail-w`, which the left panel and its resize handle
  read instead of repeating 44 px. The logo artwork was replaced, so the grayscale/brightness filter
  that used to silver it is gone; it is nudged into place by eye, since the source has transparent
  margin. Every control that does something shows the hand cursor (`button`, `[role=button]`,
  `select`, `summary`), and disabled ones don't.
- **Right-click menus and compact side panels.** Every row in the Assets, Tracks, Zones, Alerts and Tasks
  tabs, and every marker or zone on the map, opens a context menu (`ContextMenu.tsx`, built per target in
  `lib/menus.ts`): an asset's catalog and Stop, a track's classification and the nearest capable assets to
  investigate or engage it, a zone's rename, kind and delete, an alert's acknowledge and show, a task's stop.
  Menu picks act on the row's own id, not the selection; rename and delete hand an `intent` to the zone
  panel, which focuses the name or opens its confirmation. The browser's own menu is suppressed outside text
  fields. The side panels follow the rail's scale: 30 px headers, 30 px rows at 12 / 10.5 px text, 6 px dots,
  tighter inspector rows. The zone Kind control is a custom dropdown (`Select.tsx`) rather than four buttons.
- **Hover card and a short track menu.** Pointing at an asset or track on the map shows a small card at the
  pointer (`HoverCard.tsx`): name, kind or platform and activity or disposition, then speed and battery or
  last seen. No click, no panel; it fades in after 180 ms, follows the pointer without re-rendering, and is
  hidden while the camera moves, a zone is drawn, a menu is open or a button is pressed. MapView reports
  only changes of the marker under the pointer (`onHover`), a loop over the projected markers, not a terrain
  pick. A track's right-click menu is now three rows however many assets can reach it: Classify (current
  value shown), Investigate and Engage, each opening a nearest-first flyout (`submenu` items in
  `ContextMenu.tsx`); a lone capable asset makes the row itself the order.
- **Quieter telemetry and a team named where it appears (2026-11-03).** The flight display is drawn as the engine
  dials are: no black field, frame or boxed readouts, the sky and ground two muted shades of the panel's grey,
  hairline symbols and 11 px regular type; each tape's value is read at a small pointer with the ticks near it left
  out, the ladder is labelled on one side, and pitch and roll are quiet figures in the corners when there is room.
  It sits in an "Attitude" section that folds like the others. The dials lose their boxes too: name over figure and
  unit, 1 px strokes. A new team is selected with its name field open in its own row (or in the right panel's
  header when the list doesn't show it), rather than in the zone panel. The Assets header keeps its label and count
  whole and lets its tools shrink, and the agent panel's model picker ellipsises its name.
