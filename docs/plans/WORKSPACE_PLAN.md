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
runs under the side panels, so it covered the zone list. It stays a popover over the map, the way the user prefers
it, now placed just past the left panel (following it as it is resized or folded) and in the panels' look: solid
with a hairline edge, 11px type, a 28 px header with the shape beside the title, 20 px fields without monospace,
small Cancel and Finish at the right with their keys (Esc, Enter) in their tooltips. Putting it in the right panel
was tried and undone: the user liked the popover better.

*Verified:* in headless Chrome, each tab shows its columns; tracks sort by name ascending and descending, keep
it after switching tabs, and return to newest-first on the third click; the Zones + starts drawing, shows
pressed, and cancels it on a second press, with no footer button left.

### Step 3 — Panel tabs ✅

- The left panel gets tabs across its top (Assets, Tracks, Zones, Alerts, Tasks), each showing its count, and
  alert-coloured when it needs attention.
- The icon rail shows only while the panel is folded, as Photoshop's "collapse to icons"; clicking one unfolds
  the panel.
- The panel's own toolbar (search, New zone, Ack all) sits under the tabs, in one consistent strip.

*Done when:* the tabs switch panels, folding the panel leaves the icon strip, and both remember their state.

*As built:* the left panel's header is a 30 px tab strip (`Sidebar.tsx`): Assets · Tracks · Zones · Alerts · Tasks,
each with its count in the quiet grey; the open tab is cut out of the strip in the panel's grey. The Alerts count
becomes a small tag in its worst level's colour while any alert needs attention. A chevron at the strip's end folds
the panel. Under the tabs, one 28 px toolbar holds the open tab's tools: search, then "3 of 12" while filtering,
then New zone on Zones; on Alerts, Ack all (dim when nothing needs it); Tasks has no tools, so no strip. The icon
rail renders only while the panel is folded, and `--rail-w` drops to 0 while it is open, so the resize handle and
the zone draft follow. The tab is remembered (`lib/usePanelTab.ts`), as the width and the fold already were.
Issuing an order still switches to Tasks, but now from the order itself: before, any rise in the task count did
it, so tasks arriving on load (or another operator's) took the tab.

*Verified:* in headless Chrome, each tab switches the table and its toolbar; folding leaves the rail with its
badges and the panel at the rail's edge; a reload comes back folded on the same tab, a rail icon unfolds on its
tab, and a reload with the panel open comes back on the tab last open.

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

*As built (the grid, pulled ahead of steps 3–5):* `Inspector.tsx` holds the parts: a 30 px header with the
subject and its tools, `Section`s that fold like the tables' groups (kept per title while the page is open),
`Prop` rows on one grid (label 84 px in the quiet grey, value in `--text-value`, a step below the brightest),
row-sized buttons, pick rows for lists. No monospace anywhere; figures use tabular digits.
- Asset: Status, Order (Stop in the section title), Last order, New order / Retask, Health, Sensors. Orders are
  the asset's catalog as a two-column palette, one click each, instead of New Task opening a menu; the one being
  placed on the map stays pressed, and pressing it again (or Esc) abandons it. Resume sits in the same section
  while a flight controller flies a contingency.
- Track: a likely merge as a strip under the header (Merge in it); Classification (the disposition frames as a
  compact segmented row, Threat and High value as row toggles, who decided), Kinematics, Tracking, Includes
  (Split per member), Merge with, Investigate and Engage as pick rows.
- Then, at the user's choice among alternatives: the disposition is a tool strip of the map's own symbols, grey
  outlines with the chosen one in its colour and framed (`FrameIcon muted`), and Threat and High value are a
  checkbox row each, with the table's mark and who raised it once on.
- Zone: Name and Kind edited in place in the grid, Shape and Area; Inside and Alerts as pick rows. Delete Zone
  is gone: a trash tool in the header, or the Delete key, asks once in a strip under the header, where Enter
  deletes and Esc keeps it.
- The dropdown is in the same look (22 px options, a neutral selected fill) and draws its menu on the page itself,
  so no panel can clip it. Media tiles lose their large radius.

*Verified:* in headless Chrome: DELTA-4 shows its sections with Stop on its order; Move to stays pressed with the
map's hint up and Esc releases it; a track shows its sections and pick rows; on AO the Delete key opens the strip
and Esc closes it; the Kind menu opens over the panel. Still to do here: the layout persisting across reloads.

---

## Not in this item

- Dragging panels between docks or floating them. Two fixed docks cover the work; free docking costs a lot to build
  and makes the layout hard to predict.
- Themes. One dark theme, as now.
