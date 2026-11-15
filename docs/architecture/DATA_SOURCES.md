# Data sources

How outside data (terrain, weather, aviation reports, later airspace and obstacles) gets into the system, how it is
trusted, and how long it stays good. This page describes the system as built. It was designed in
[CRITICAL_DATA_PLAN.md](../items/19-critical-data/CRITICAL_DATA_PLAN.md) (item 19), which keeps the reasoning and
the history.

The mesh's own data (tracks, orders, routes, zones) is not a source: it never came from the internet. See
[ARCHITECTURE.md §4](./ARCHITECTURE.md#4-data-model).

---

## The idea in one paragraph

Every source belongs to a **tier**, set by how fast its data changes, and the tier decides how it is handled. Slow
data (terrain) is treated like an aircraft's navigation database. It comes as a known **edition**, signed by the node
that made it and checked by every node that holds it. The next edition is loaded before it takes effect. Fast data
(weather, reports) is kept and **aged**: the last copy stays in use, says how old it is, and is flagged once it is
past its limit. Nothing is edited after it arrives. The data is kept exactly as the publisher released it, with its
uncertainty beside it.

## The path data takes

```
  Internet                 one node with --sources              every node
 (NOAA, ECMWF, AWS)        (and --terrain-store for terrain)
 ─────────────────►  fetch ─► convert ─► sign an edition ─► mesh ─► check on arrival ─► hold for its reach
                             (kept as     (needs the          (obj/<sha256>,     (signature, right,      (onboard.rs, every 20 s)
                              published)   `data` right)        source entity)     every hash)                  │
                                                                                                                ▼
                                                                                         planner · map · agent · route check
                                                                                         (read only what an edition names)

  With no network:   c2-node data export ─► .c2data file ─► c2-node data import (every byte checked the same way)
```

- **One fetcher per source.** Any node given `--sources` fetches the sources its certificate may publish. A 180 s
  lease makes sure only one does each at a time, by rank then id (`sources/lease.rs`; MESH_DATA_PLAN.md step 6): a
  store or gateway first; every operator laptop stands by for the perishable and event sources and fetches while no
  store is heard, extending its lease only while its own fetches reach the internet. With no live lease the source
  reads *cut off from newer data since*. An asset's node never fetches, and its build has no fetchers.
- **Objects are named by their hash.** Every blob (a terrain square, a weather tile, a sheet) is stored and requested
  as `obj/<sha256>`, so a copy from any node checks itself.
- **Each node holds what its own assets need.** `onboard.rs` pins the data around each asset's reach, so the planner
  works with the link and the internet cut. The `onboard` key in a source file says which roles hold it.

## The five tiers

| Tier | Changes | Sources today | Versioned by | How long it stays good | With the internet cut |
| ---- | ------- | ------------- | ------------ | ---------------------- | --------------------- |
| **Static** | Over years | `terrain` (Copernicus GLO-30) | Signed edition | Never out of date | Already held, nothing lost |
| **Cycled** | On a published schedule | none yet (airspace, 28-day AIRAC, will be first) | Signed edition with an effective window | Until its `effective_until` | Current edition until it expires |
| **Updated** | Every few days or weeks | `ourairports` | Signed edition per snapshot | `stale_after` (default 4 × `every`) | Last edition, its age shown |
| **Event** | Within minutes, each item with its own time window | `sigmet`, `us-sigmet`, `g-airmet` | Each item's valid from / to | Each item to its own end | Items in force kept to their end |
| **Perishable** | Minutes to hours | `wx-*` models, `metar`, `taf`, `pirep`, `radar-*`, `tops-mrms`, `lightning-*`, `storm-cells` | Run or observation time | `max_age` | Last copy kept and aged |

**Default limits for perishable data:**

- **Models:** two runs past due, counted from the run's time: `available_after` + 2 × the gap between runs. GFS gets
  16 h 30, HRRR 3 h 20, ECMWF 32 h.
- **Reports:** METAR, TAF and PIREP set `max_age = "2h"` in their files.
- **Everything else** fetched every few minutes gets 30 min.

A file's own `stale_after` or `max_age` replaces the default.

**Old and stale are different.** *Old* means the data is past its tier's limit. *Stale* means the fetcher has missed
two fetches in a row. The first is about the data, the second about the fetcher, and both are shown.

All of these rules live in one file, [`tier.rs`](../../node/c2-node/src/sources/tier.rs). The rest of the code
asks it questions (`versioned()`, `is_current()`, `age_state()`, `item_until()`) instead of keeping its own rules.

## Editions: the static, cycled and updated tiers

An edition is a signed list of exactly which bytes make up one release of a dataset.

```
SignedEdition                      signed by a node whose certificate carries the `data` right
 └─ Edition                        version "GLO-30 · EGM96 v1", revision, made_time,
     │                             effective_from / until, vertical datum, licence, inputs (publisher files + MD5)
     └─ Sheet (one per 5° block)   an object, named by its hash
         └─ SheetPart              a terrain square, named by its hash ("" = known empty, e.g. all sea)
```

One version's editions, every maker's, are read as one union (MESH_DATA_PLAN.md step 6): each node keeps each
maker's newest revision of each version, merging a record with the one held on arrival, and takes each square from
the first sheet naming it; a square under two objects is refused and raised as *Different data*.

One signature therefore covers every byte, wherever it came from. A node fetches only the sheets for its own reach, not
the world's list of squares (about 420,000 for terrain). The types are in
[`source.proto`](../../proto/c2/v1alpha/source.proto).

**Who may publish and sign.** Only a node whose certificate carries the right for that source: `data` for every
source, or `data/<source id>` for one (`data/terrain`, `data/wx-gfs`), issued with `c2-node pki --node
gw-1:gateway:data` or `--node wx-1:gateway:data/wx-gfs,data/metar`. This holds for **every** source, weather
included, not only those with editions: a source's record from a node without the right is refused on arrival
(`Mesh::unauthorised_source`) and raised as a Warning *Source refused*, keeping what was held. An edition must be
signed with the right for the source it names, and is taken only inside that source's record. A captured or hijacked
drone can't publish data: its certificate has no such right, and a weather fetcher's stolen key can't sign terrain.

**Where it is checked:**

1. **On arrival from the mesh** (`Mesh::bad_edition` in `mesh.rs`). The signature, the certificate, the group, the
   right and revocation are all checked. A record that fails is refused whole, the node keeps what it had, and a
   Warning alert *Edition refused* goes on the source. Terrain squares arriving without an edition are refused too.
2. **When read.** Every reader takes squares through `editions::named_tiles`, so a part that no held edition names is
   never used.
3. **While held** (`scrub.rs`). Every held object of a versioned source is hashed again, slowly (`C2_SCRUB_MBPS`,
   default 4 MB/s, about 20 min for a drone's 5 GB of terrain). This runs once a day, and on each object before its
   first use after a restart. A bad copy is dropped and fetched again from any holder, and raised as a Caution alert
   *Held data failed its check*. The terrain store also checks its raw files against the MD5 in `inputs`.

**Over time** (`editions::in_force`). Each node uses the newest edition that is in effect *and* held whole over its
reach. Until then it keeps using the one before. The next edition is pinned beside the current one, and the inspector
shows it loading (`GLO-30 · EGM96 v2 r1 · loading 40%`). A higher revision of the same version replaces a lower one.
A superseded edition's squares are unpinned and age out.

**Routes record their data.** `Route.data_used` names the terrain edition and forecast run a route was planned on, for
audit and for the agent.

## Ageing: the event and perishable tiers

- **Event items** live until their own valid-to time, even if nothing has been fetched since, and are dropped after
  it. An item with no valid-to gets the source's `max_age`.
- **Perishable data** keeps its last run or observation in use, with its age shown wherever it appears. Past
  `max_age` it is *old*: still shown, with its age, and raised once per node as a Caution alert
  (`asset-1: GFS 0.25° (NOAA) 14 h old`), cleared when fresh data arrives.

## Readiness and running without the internet

- **Ready for the order** (item 18 step 1, `readiness.rs`). A source file may say `critical = true` (terrain). An
  order whose asset's own node doesn't hold such a source along its route (the squares within 10 km of it, held,
  named by the edition in force) is refused `Not ready: …`; only a person may give it anyway
  (`CreateTask.confirm_not_ready`; `--order-gate refuse` forbids it). Its route check then says `Data short` until
  the data arrives. The Assets table's Data column reads the asset's critical sources over its area: ✓, %, !.
  Nodes hold their whole reach: there is no cap on what they hold (the user, 2026-11-14).
- **At a glance.** The asset inspector's *On board* section lists what its node holds, grouped by tier. A versioned
  source's line gives how much of the reach is held and when it was last checked. If an asset's reach isn't fully held
  by a versioned source, every node shows it as an asset problem: `Data  Terrain heights 82% of reach held`
  (`problems.rs`, `reach_short`).
- **Data on a file** (`data.rs`):
  ```
  c2-node data export --db asset-1.db --area 30.5,-8.5,31.5,-7.0 --out morocco.c2data
  c2-node data import morocco.c2data --db drone.db --pki pki --group demo     # node stopped
  ```
  Import checks the whole file first, exactly as if it had come over the mesh. Only if every edition and every hash
  checks out does it keep and pin the data. Otherwise it keeps nothing.
- **Cutting the internet.** `c2-node --no-internet` refuses every outside fetch, so you can test the cut at will.
  `npm run sim:offline` (in `frontend/`) checks that a node with no internet and no peers reads the same ground from a
  file as a networked node.

## Where the code is

| What | File |
| ---- | ---- |
| The tiers and every limit | [`node/c2-node/src/sources/tier.rs`](../../node/c2-node/src/sources/tier.rs) |
| Source files, one per source | [`node/sources/*.toml`](../../node/sources/README.md) |
| Readers for live and reference sources, their formats | `sources/file.rs`, `sources/adapters.rs`, `sources/aviation.rs`, `sources/lightning.rs` |
| Readers for grid sources (weather models, radar) | `weather/file.rs`, `weather/models.rs`, `weather/grib.rs`, `weather/radar.rs` |
| Terrain: the GLO-30 store, squares, map tiles | `weather/terrain.rs`, `weather/glo30.rs`, `weather/maptiles.rs` |
| Fetching, the lease, `--no-internet` | `sources/mod.rs`, `sources/lease.rs`, `sources/http.rs` |
| Editions: sign, check, sheets, the edition in force | `editions.rs` |
| The check on arrival | `mesh.rs` (`bad_edition`) |
| Re-checking held data | `scrub.rs` |
| What each node holds for its reach | `onboard.rs` |
| Data on a file | `data.rs` |
| The reach-short problem | `problems.rs` |
| Messages: `Source`, `Edition`, `Sheet`, `HeldSource` | [`proto/c2/v1alpha/source.proto`](../../proto/c2/v1alpha/source.proto) |
| The browser's side: tier lines, On board section | `frontend/src/data/onboard.ts`, `components/SourceDetail.tsx`, `components/DetailPanel.tsx` |

Paths without a folder are under `node/c2-node/src/`.

## Settings

| Setting | What it does |
| ------- | ------------ |
| `--sources <dir>` | This node fetches the sources in `<dir>` it may publish (one fetcher per source by lease; an operator stands by). |
| `--no-standby` | An operator node given `--sources` fetches nothing. |
| `--store`, `--copies N` | Hold every square of each critical edition; how many whole copies are enough (2). |
| `c2-node pki --standby <dir>` | Operators get `data/<id>` for each perishable and event source in `<dir>`. |
| `--terrain-store <dir>` (+ `--egm2008`) | This node keeps the GLO-30 store and signs terrain editions. It needs the `data` right. |
| `--no-internet` | Refuse every outside fetch. |
| `C2_SCRUB_MBPS`, `C2_SCRUB_S` | How fast held data is re-hashed, and how often a full pass runs. |
| `C2_EDITION_EFFECTIVE_IN_S` | Tests only: makes a new terrain edition take effect this many seconds later. |

[RUNNING.md](../RUNNING.md) has the full list.

## History

| Item | Plan | What it added |
| ---- | ---- | ------------- |
| 13 | [DATA_SOURCES_PLAN.md](../items/13-data-sources/DATA_SOURCES_PLAN.md) | Source files, fetchers, layers, *stale* |
| 14 | [WEATHER_PLAN.md](../items/14-weather/WEATHER_PLAN.md) | Grid sources, held on board for each asset's reach |
| 17 | [TERRAIN_PLAN.md](../items/17-terrain/TERRAIN_PLAN.md) | GLO-30 terrain store, squares as objects |
| 19 | [CRITICAL_DATA_PLAN.md](../items/19-critical-data/CRITICAL_DATA_PLAN.md) | Tiers, signed editions, checking, ageing, data on a file |
| 18 | [MESH_DATA_PLAN.md](../items/18-mesh-data/MESH_DATA_PLAN.md) | Planned: moving this data round the mesh, loading ahead for an operation |
