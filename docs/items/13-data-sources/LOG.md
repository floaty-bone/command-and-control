# Item 13 — Data sources: log

What was built for this item and how it was checked; fixes and findings under Notes, oldest first. The status at a
glance is in [PROGRESS.md](../../PROGRESS.md), the design in the plan beside this file.

Outside data plugged in by configuration: a source is a file the gateway fetches, worldwide, published to the mesh
as our own data. For the machines first (an asset's node plans its route with it), the operator second (a Layers
menu, nothing outside drawn until ticked). Every step is designed in [DATA_SOURCES_PLAN.md](DATA_SOURCES_PLAN.md);
choices decided 2026-11-04 (earthquakes and disaster alerts dropped by the user as irrelevant).

| Step | What | Status | Commit |
| ---- | ---- | ------ | ------ |
| 1 | The standard (source files, adapters for GeoJSON and CSV, the gateway's fetcher), the Layers menu, METAR and airfields | ✅ | `e61c36b` |
| 2 | The machines use it: an asset's node holds what bears on its route, a query API for planners, the route checked as reports change | ⬜ | |
| 3 | Energy and critical sites (OpenStreetMap, WRI), and routing round power lines | ⬜ | |
| 4 | Telecoms and the links we depend on; space weather | ⬜ | |
| 5 | Aircraft and ships; the flight briefing (TAF, SIGMET, winds aloft); GNSS interference | ⬜ | |
| 6 | Satellites overhead | ⬜ | |
| 7 | Fires, surface weather, cameras; the agent qualified on it | ⬜ | |

## Notes

- **The Layers menu, organised (2026-11-05).** It was 932 px of rows and scrolled; now 558 px, with nothing
  dropped. Each group folds (its chevron beside its tick), remembered across reloads; folded it says how many of its
  layers are on. The map's own detail and Terrain start folded. What was said on every row is said once in the
  group's header (`No run yet`); `derived` moved to the row's tooltip. The model is one GFS | ECMWF switch under the
  weather layers, in place of radio rows among the sources, and each group's sources (the ten weather grids, the
  radar networks) sit on one folded **Sources** line with their state and age. A source's `i` shows only on the row
  under the pointer. The filter still opens everything that matches.
