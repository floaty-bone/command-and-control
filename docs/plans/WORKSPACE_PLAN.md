# Workspace: a professional tool, not a phone app

Roadmap item 7. Not a Lattice benchmark row: it's how the app looks and behaves.

**Goal:** the app reads and works like a desktop professional tool, Photoshop or a flight-ops console. That means
dense, aligned information, panels that are clearly panels, and the keyboard working as well as the mouse. Today
every list is a column of two-line cards, each a bold name with a grey line under it. That pattern was made for
phones. On a desktop it wastes the width, nothing lines up across rows, and the eye can't scan a column.

What stays: the philosophy in `CLAUDE.md` (the main action obvious, nothing that isn't needed), the colours and
tokens in `index.css`, and the map (its colours are locked). This changes structure and density, not the palette.

It's split into six steps. Each ships something visible and leaves the app working.

---

## What "professional" means here

| Phone pattern now | Desktop pattern |
| ----------------- | --------------- |
| Two-line card per item: bold name, grey line under it | One line per item in aligned columns, regular weight, the primary column slightly brighter |
| Nothing says what a value is | A column header names each column, and clicking it sorts |
| Live and finished items mixed in one run, told apart only by a dot | Group headers ("Active 1", "Recent 20") that fold |
| Tabs as icons in a rail, a title over the panel | Tabs across the top of the panel, like a Photoshop panel group; the rail remains only while the panel is folded to icons |
| Status scattered: fps in a map corner, counts in the top bar | One status bar along the bottom: nodes, link, counts, the clock, the cursor's position, fps |
| The mouse only | Arrow keys move the selection, Enter centres the map, number keys switch tabs |
| Details as stacked cards | A property grid: label column and value column, sections that fold |

---

## Steps

### Step 1 — Tables for Tasks and Alerts ✅

- A shared `DataTable`: one-line rows of 24 px, columns of fixed or flexible width, a sticky header row, a column
  that can hold a status dot, and a row that can hold one action on hover or selection (Stop, Ack).
- Group headers that fold: *Active* and *Recent*, each with a count. Recent stays capped at the latest 20.
- Tasks: ID · Order · Asset · Status · Remaining. Alerts: Level · Subject · Rule · Age.
- Rows keep their right-click menus and click-to-select.

*Done when:* both panels show aligned columns with Active and Recent groups, and a row's action and menu still work.

*As built:* `DataTable.tsx`: columns as grid tracks shared by the header and every row, a sticky header, groups
that fold, a control in a cell taking its own click. Tasks: ID · Order · Asset · Status · Left (Stop on the
selected live row). Alerts: level dot · Subject · Alert · Age (Ack until acknowledged; a cleared alert's age is
since it cleared), with ages short enough for a column (`agoShort`: "5m"). The left panel opens at 360 px, and
a width saved under the old 240 px default comes back at the new 300 px minimum.

*Verified:* in headless Chrome, Tasks shows Active 1 and Recent 20 under ID/Order/Asset/Status/Left; selecting
DELTA-4's Hold shows Stop and the asset's details; right-clicking a row opens its menu; both groups fold. Alerts
shows Active 2 and Cleared 20, with Ack on the unacknowledged and level-coloured dots.

*Then restyled:* the look moved from Apple's to VS Code's and Adobe's (`CLAUDE.md`, UI Design Reference). Rows
are 11px regular like the header, 22 px tall; figures use tabular digits in the interface font, not monospace;
selection is a quiet neutral fill (`--bg-selected`) instead of the accent; Stop and Ack are 16 px, quiet grey.
Later steps carry this look to the rest of the app.

### Step 2 — Tables everywhere, and sorting ✅

- Assets, Tracks and Zones move to `DataTable`. Columns per kind, for example Assets: Callsign · Kind · Activity ·
  Battery · Link, and Tracks: Name · Disposition · Platform · Quality · Age.
- Click a header to sort, click again to reverse; each tab remembers its sort. The default is the order an operator
  needs (alerts by urgency, tracks by threat).
- Search keeps working and filters the table.

*Done when:* every list is a table and sorts by any column.

*As built:* Assets: health dot · Callsign · Kind · Health · Batt · Speed. Tracks: disposition dot · Track (with
its flags) · Platform (or "Same as …?" in the accent) · Disposition · Seen. Zones: glyph · Zone · Kind · Inside.
Tasks and Alerts sort too. A header click sorts ascending, again descending, a third time returns to the panel's
own order; disposition sorts most threatening first, ages newest first. Each table keeps its sort while another
tab is open (persisting it across reloads is step 6). The big New Zone button at the bottom is gone: a small +
in the Zones header starts a zone and stays pressed while one is drawn, and pressing it again abandons it, as a
toolbar tool does. `CLAUDE.md` now says why: design for the operator who uses it every day.

*Then the zone draft:* it floated over the map's top-left corner, a frosted card with big buttons, and the map
runs under the side panels, so it covered the zone list. It now takes the right panel, as the properties of the
zone being drawn: the panel the zone's details open in once it is finished, so Finish hands over in place. It is
in the panels' type (11px, a 30 px header with the shape beside the title, fields 20 px, no monospace), with
small Cancel and Finish at the right, their keys (Esc, Enter) in their tooltips. Starting a zone unfolds the
right panel if it was folded. Verified in headless Chrome: the draft is in the right panel and not over the map,
three clicks list three corners, Enter finishes and the panel becomes the new zone's details.

*Verified:* in headless Chrome, each tab shows its columns; tracks sort by name ascending and descending, keep
it after switching tabs, and return to newest-first on the third click; the Zones + starts drawing, shows
pressed, and cancels it on a second press, with no footer button left.

### Step 3 — Panel tabs

- The left panel gets tabs across its top (Assets, Tracks, Zones, Alerts, Tasks), each showing its count, and
  alert-coloured when it needs attention.
- The icon rail shows only while the panel is folded, as Photoshop's "collapse to icons"; clicking one unfolds
  the panel.
- The panel's own toolbar (search, New zone, Ack all) sits under the tabs, in one consistent strip.

*Done when:* the tabs switch panels, folding the panel leaves the icon strip, and both remember their state.

### Step 4 — The status bar

- A 22 px bar along the bottom: node and peers, link quality, asset and track counts, UTC clock, the cursor's
  lat/lon over the map, fps.
- The top bar slims down to the name and the attention items (alerts and tasks needing action, link trouble).

*Done when:* the bar updates live, and the cursor position follows the mouse over the map.

### Step 5 — The keyboard

- ↑/↓ move the selection in the focused table, Enter centres the map on it, Esc clears it.
- 1–5 switch tabs, `/` focuses search, `[` and `]` fold the left and right panels.
- Focus is visible (a ring on the focused table), and shortcuts appear in tooltips and menus.

*Done when:* an operator can go through tracks and assets and give an order without touching the mouse.

### Step 6 — The inspector as a property grid

- The right panel becomes label/value rows in two aligned columns, with sections that fold (Status, Health,
  Sensors, Task, Media), the way Photoshop's Properties panel does it.
- The layout persists: panel widths, which panels are folded, the tab, sort and folded groups, per browser.

*Done when:* details read as a grid, and a reload comes back to the same layout.

---

## Not in this item

- Dragging panels between docks or floating them. Two fixed docks cover the work; free docking costs a lot to build
  and makes the layout hard to predict.
- Themes. One dark theme, as now.
