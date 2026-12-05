# Changelog

Notable changes, newest first. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). The
project is pre-release and has no versions yet; milestones are listed by roadmap item
([docs/PROGRESS.md](docs/PROGRESS.md)), each with its plan and log in [docs/items/](docs/items/).

## Unreleased

### Added
- Repository standards: CI for the node, console, schemas and firmware; contributing guide, security policy,
  decision records, CLI reference and a documentation index.
- **Operator guide**: using the console, from the window and the picture to orders, zones and rules, alerts and
  tasks, the agent, the mesh, and every keyboard shortcut.
- **Documentation site**: `docs/` published with mdBook to GitHub Pages on every push to `master`, with search; pull
  requests fail on a relative link that leads nowhere.

### Changed
- Known issues moved from `docs/ISSUES.md` to labelled GitHub issues; the page now indexes them.
- The console's UI guidelines moved from `CLAUDE.md` to `docs/ui-guidelines.md`, which `CLAUDE.md` imports.
- `docs/PROGRESS.md` opens with a short status table; the running notes it held moved to the general log.

### Removed
- `docs/reference/LATTICE_ARCHITECTURE.md` and `LATTICE_TECH_STACK.md`, which inferred another company's internals.
  The feature benchmark against Lattice's public developer documentation stays.

## 2026-11: Planning, data and the design language

### Added
- **The brutalist thread (item 22).** Identifiers and coordinates in the mono, an inspector built with rules,
  altitude and time scales drawn as instruments, controls that step.
- **One design language (item 21).** Geist and Geist Mono, square geometry, one icon grammar, solid disposition
  frames, the star emblem.
- **The planner in its own process (item 20).** Route searches run in a supervised `c2-node planner` process with a
  memory limit, so a search that crashes or runs out of memory never takes the node down.
- **Critical data (item 19).** Sources in five tiers; terrain signed as editions and verified wherever held; next
  editions loaded ahead; data carried on a file with the internet cut (`c2-node data export/import`, `--no-internet`).
- **Data held in the mesh (item 18).** An order gate for missing data, objects in resumable pieces, link classes with
  bandwidth budgets, nearest holder first, two copies of critical data, no centre, and a smaller edge build for
  vehicles.
- **Terrain (item 17).** Copernicus GLO-30 for the planner and the map from a terrain store node, at every zoom, with
  no internet needed.
- **Route planning (item 15).** 4D trajectory optimisation through terrain and weather on the asset's own node from
  each vehicle's performance model, reach and divert tables, MINCO refinement, routes rechecked as data changes, and
  the flight controller's monitors.
- **Weather (item 14).** GFS and ECMWF grids, METAR/TAF, SIGMETs, G-AIRMETs, PIREPs, storm cells and lightning; a
  field view and a sounding anywhere.
- **Identity (item 12).** Transponders and IFF, alternate IDs, emergency, starred and exercise flags, NATO symbols.

## 2026-10: The node core, the mesh and the operator's picture

### Added
- **The sensor picture (item 11).** Uncertainty ellipses, signals located from bearings, range rings, points of
  interest.
- **Agents on any node (items 9, 10).** An optional agent beside a node that answers questions about the picture and
  carries out outcomes given in plain words once its plan is approved; runs on Claude or a local model; models
  qualified per role with cards.
- **Missions (item 8).** Orders that wait for the link (*Pending*, *Not delivered*), an audit trail every operator
  agrees on, teams, scheduled orders and rules.
- **Media (item 6).** Live video per camera asset over WebRTC (MediaMTX), and thumbnails.
- **Operator decisions on tracks (item 5).** Threat decisions, merge and split, search and filter.
- **Asset health (item 4), tasking vocabulary (item 3), zones and breach alerts (item 2), adversary picture
  (item 1).**
- **Node core, phases 1 to 7.** Protobuf schemas; the Rust node with SQLite storage; two nodes, then replication with
  partition and heal across three; mutual TLS, a private CA, signed commands and revocation; the gateway with Parquet
  history, a Cursor-on-Target bridge and a Lattice adapter; the STM32 flight controller firmware with
  software-in-the-loop builds.
