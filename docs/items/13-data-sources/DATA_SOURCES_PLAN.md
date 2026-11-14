# Data sources: outside data plugged in by configuration, and the open feeds that matter

Roadmap item 13. Closes benchmark gap E33 (orbital objects) and adds what the benchmark doesn't list: a standard way
to bring outside data into the picture.

**Goal:** today everything in the picture comes from our own nodes: our assets, their sensors, TAK users and the
Lattice mirror. A command post also needs what the outside world already publishes: the power lines and
substations a strike must avoid or a patrol must protect, the masts and cables our links depend on, the aircraft
and ships around us, the satellites overhead, the weather and fires that change the plan. This item
adds **one standard for plugging in a data source** (a source is a configuration file, not code, unless its format
is new) and uses it to bring in the **open, free feeds that answer an operator's question**, anywhere in the world.
Every one of them is **off until the operator ticks it** in a **Layers** menu.

> **2026-11-04: weather moved to its own item.** The user found the weather here too thin ("currently the weather
> data is not well done") and asked for what the airline industry flies on, held by each asset's node for its own
> reach. [WEATHER_PLAN.md](../14-weather/WEATHER_PLAN.md), item 14, replaces this plan's *Flight weather* (step 5: TAF, SIGMETs,
> winds aloft) and *Weather* (step 7: wind, visibility, clouds) and runs before step 2, which then reuses its reach
> disk, node-side store, query API and continuous route check for vector layers. Step 1's METARs stay.
> Revised the same day: item 14's step 3 is one on-board mechanism for every source (`onboard = ["asset"]` in a
> source file, an **On board** switch to turn it off), so step 2 here shrinks to the spatial index and the route
> check over vector items, done with item 14's step 5.

**What's already there:** the gateway role, the one node with a WAN link (ARCHITECTURE.md §3), with two bridges of
the same shape (`cot.rs`, `lattice/`); HTTPS out through hyper and rustls (`lattice/mod.rs`); entities as a bag of
components with `Provenance { source_node_id, integration_name }` (`common.proto`); content-addressed objects fetched
from peers on demand (`objects.rs`), the right carrier for a big layer; expiry, so a feed item that stops being
republished removes itself; the map's ground detail (roads, rivers, built-up areas) draped from vector tiles with a
checkbox each in the map settings (`MapSettings.tsx`, `useMapStyle.ts`, `MapView.tsx`); points of interest (item 11)
and zones (item 2), which a feature can become; identity (item 12): Mode S addresses and flight ids as alternate ids,
and `indicators.simulated`.

### What was checked (2026-11-04, from this PC; counts over the demo's area round 31.05° N 7.90° W, as a sample — every feed covers the world)

| Feed | Key | Answered | Over the area |
| ---- | --- | -------- | ------------- |
| OpenStreetMap via Overpass (power, pipelines, masts, dams, hospitals, bridges, military areas, helipads, fuel) | none (needs a User-Agent) | ✅ | 218 high-voltage lines, 1232 minor lines, 49 substations, 43 plants, 21 pipelines, 287 masts and towers, 141 dams, 44 hospitals, 241 main-road bridges, 13 military areas, 19 helipads, 302 fuel stations |
| WRI Global Power Plant Database (capacity, fuel) | none | ✅ | 45 plants in Morocco (hydro 18, wind 11, solar 5, oil 5, gas 3, coal 3) |
| OurAirports (airfields, runways, frequencies) | none | ✅ | 45 in Morocco (12 large) |
| adsb.lol: aircraft by area, and military aircraft worldwide | none | ✅ | none at 03:40 local; 262 military aircraft worldwide |
| adsb.fi (second ADS-B source) | none | ✅ | |
| airplanes.live | asks to be contacted | ❌ 403 | left out |
| OpenSky Network | none (limited) | ✅ | |
| aviationweather.gov METAR, TAF and international SIGMETs (the official ICAO messages, as briefed before a flight) | none | ✅ | METAR and TAF for GMMX, GMMN, GMAD; a SIGMET for the Casablanca FIR (GMMM) in force at the time, embedded thunderstorms |
| Open-Meteo's GFS and ECMWF models: winds and temperature aloft, freezing level, CAPE | none | ✅ | |
| CelesTrak orbital elements (active, military, GNSS, Earth observation) | none | ✅ | ~12,000 active, 45 military |
| NOAA SWPC planetary K index (GNSS and HF conditions) | none | ✅ | |
| USGS earthquakes | none | ✅ | not used: nothing an operator or a drone acts on (the user, 2026-11-04) |
| NASA FIRMS active fires (global 24 h file) | none (area API needs a free key) | ✅ | 69 detections round Morocco |
| GDACS disasters | none | ✅ | not used, for the same reason |
| Open-Meteo (wind, visibility, cloud) | none | ✅ | |
| NASA GIBS daily satellite imagery (clouds) | none | ✅ | |
| TeleGeography submarine cables and landing points | none, but CC BY-NC-SA | ✅ | not used (decision 5) |
| PeeringDB (data centres, exchanges) | none | ✅ | Casablanca facilities |
| IODA internet outages | none | ✅ | country and region signals |
| AISStream (ships) | free key | needs the key | the coast at Safi and Essaouira |
| OpenCelliD (cell towers), OpenAIP (airspace) | free key each | needs the key | |
| Windy (public webcams), ACLED (security incidents) | free key each | not used (decision 4) | |
| FAA NOTAMs | key, US only | ❌ 401 | left out |

### Relevance: what makes the list

A source is in only if it answers a question an operator acts on. Five questions, and the feeds that answer them:

1. **What must we protect or avoid hitting?** Power lines, substations, plants (energy); pipelines, fuel, dams,
   water works; hospitals; bridges on main roads.
2. **What do our links depend on?** Masts and communication towers, cell towers, submarine cables and their landing
   points, data centres and exchanges, internet outages, space weather (GNSS and HF).
3. **Who else is up there or out there?** Aircraft (ADS-B, military flights flagged), ships (AIS), airfields and
   helipads, military areas, satellites overhead.
4. **What is the world doing to the plan?** Wind, visibility and cloud at the area and its airfields, fires,
   the airfields' own weather reports.
5. **What can I see?** Public cameras, and our partners' cameras, plugged in as cameras like ours.

**Left out, on purpose:** news and event firehoses (GDELT), social media, tourist webcams with nothing to show,
financial data, radiosondes (none in range), EONET (repeats FIRMS), earthquakes and disaster alerts (nothing a drone or its operator acts on), weather radar tiles (no coverage over
Morocco), anything that tracks private people, and any camera that isn't published on purpose by its owner (no
unsecured-camera directories, ever).

**Principles for the whole item:**

- **For the machines first, the operator second.** Most of this data is what the drones plan with: the weather on
  a route, the airspace and obstacles across it, the hazards near it. So it is the nodes' data, not the browser's:
  an asset's node holds what bears on its own area and route, on disk, so it still has it cut off; its planner and
  its agent query it through the node's API (ARCHITECTURE.md §2.3, workloads) and re-check the route whenever a
  new report arrives; and the node turns what bites into problems and refusals itself. The Layers menu is the
  operator's view of the same data, not where it lives (the user, 2026-11-04: "it shouldn't be merely a front end
  thing… the companion computer in the drones uses for example weather data to continuously refresh planned
  routes").
- **A source is configuration.** One file per source in `node/sources/` says what to fetch, how often, in which
  format, under which licence and which key it needs. A new source in a format we already read is a new file; a new
  format is one adapter in `node/c2-node/src/sources/`. `docs/SOURCES.md` shows how, with a worked example.
- **The gateway fetches; the mesh carries.** Only the gateway reaches the internet (§3). What it fetches goes out as
  our own data, owned by the gateway, `integration_name` the source's id, so ownership, expiry and replication work
  unchanged. Keys stay in the gateway's environment and never cross the mesh.
- **Two shapes of data.** *Live* sources (aircraft, ships, weather reports, fires) publish an entity per item, expiring when
  the feed stops listing it. *Reference* sources (power lines, cables, airfields) publish one snapshot as an object
  (§8's store), fetched by an operator node only when someone ticks the layer, refreshed weekly or as the source
  says; the source's own entity carries the snapshot's hash.
- **Off until ticked.** Nothing from a source is drawn until the operator ticks it in the Layers menu. The choice is
  remembered per window, like today's map settings. The demo's own picture looks exactly as it does now.
- **Context, not picture.** A source's items are context by default: drawn when ticked, selectable, searchable,
  never in the Tracks table, never raising an alert, never counted in a rule. One switch per source, *Context* or
  *Picture*, makes a source's items tracks like a sensor's (for ADS-B and AIS, where that's wanted).
- **Honest about age and origin.** Every item says its source, its licence and when the source last saw it; a
  source that can't be reached keeps its last snapshot and says how old it is. Feed items are real, not simulated:
  `indicators.simulated` is false and the inspector says the source by name.
- **Anywhere in the world.** Every source chosen covers the world, and nothing is tied to the demo's region
  (the user, 2026-11-04: "not just for Morocco… should be global"). A source file says its coverage: **`world`**,
  for what is small enough to hold whole (weather reports, airfields, SIGMETs, satellites, military aircraft, fires:
  thousands of items, not millions), fetched whole and drawn wherever the operator looks; or **`cells`**, for
  what is too big for that (power lines, masts, ADS-B), fetched by 1° cell. Cells under the picture (within
  100 km of any of our assets or zones) are fetched ahead of need; a cell an operator looks at anywhere else is
  asked for through their node when a ticked layer is in view and the map is close enough in (from 1:2M), and
  kept once fetched. `--area` only adds places to keep fetched ahead, such as an operation not yet started.
- **Quiet on the map.** Infrastructure is thin lines and small glyphs in muted greys with a faint tint per group,
  names only for the selection or close in; lit only when selected or hovered, as item 11 left the map.

### Decided (2026-11-04)

The user asked for the choices that make most sense from first principles. Each is decided from what the data is
and what the operator needs, and the plan below is written to them.

1. **The Layers menu lives on the map, in the map strip beside the gear.** Which layers are drawn is a property of
   the map, not a list of things needing decisions, so it belongs with the map's other display controls, not on
   the icon rail, whose tabs are lists an operator works through. Today's ground-detail checkboxes (place names,
   roads, rivers…) move into it as its first group, *Map*; the gear keeps brightness and symbols. One place for
   every "show me this", and the rail is left as it is.
2. **Context by default; Picture is a per-source switch.** A track is a claim that something needs watching, made
   by a sensor we trust and whose latency we know. A third party's feed is neither: unverified, of unknown delay,
   and plentiful. Making it a track by default would fill the Tracks table and the alerts with what nobody asked
   about, against the rule that the operator sees only decisions. Where an operator does want it in the picture
   (aircraft and ships, mostly), one switch on the source does it, recorded as their decision.
3. **Real data over the simulated demo.** The point of the item is real data, and the demo's area is real ground:
   the power lines under the simulated assets are the real ones. It can't be mistaken for the simulation because
   every layer is off until ticked, every simulated entity is already marked simulated (item 12), and feed items
   are context, drawn in their own quiet style.
4. **Keys only where nothing keyless answers the question.** Ships: AIS has no keyless source, so **AISStream**.
   Where we may fly: **OpenAIP** airspace, nothing keyless covers Morocco. Cell towers: **OpenCelliD** adds what
   OpenStreetMap's masts miss, so its file ships and waits for a key. **Not taken:** FIRMS's area key (the keyless
   world file is the same detections, filtered at the gateway), Windy (tourist webcams, nothing in the area worth
   an operator's look), ACLED (weekly, not live, and its terms restrict reuse). The user registers the AISStream
   and OpenAIP keys (both free); until then those layers read *Needs key*.
5. **Submarine cables from OpenStreetMap, not TeleGeography.** TeleGeography's licence is non-commercial, and this
   is a professional tool, so its data isn't built in. OpenStreetMap maps submarine cables and their landing
   stations under ODbL, like the rest of the infrastructure. (Morocco's main landings, Casablanca and Asilah, lie
   outside the demo's 200 km; within it the layer may be empty, which is the truth.) A user with rights to
   TeleGeography's data adds it with one source file.
6. **Conditions become problems, from the gateway, whether or not a layer is ticked.** Wind past an airborne
   asset's limit where it is, GNSS interference reported where it is, and a K index that degrades GNSS (Kp ≥ 6) are
   real problems for that machine, so they go on its problem line (operator attention). A safety-relevant fact
   must not depend on someone having ticked a display layer: the node reads the conditions sources the gateway
   carries, and the layers only decide what is drawn. Each caution needs fresh data (younger than twice the
   source's `every`) and clears itself when the condition ends; visibility is left out (no source gives it where
   the asset is, only at airfields).

---

## The standard (all steps)

### A source file (`node/sources/<id>.toml`)

*Superseded by item 19 step 1 (2026-11-14): every source file now also needs `tier` (static, cycled, updated, event, perishable), with an optional `stale_after` or `max_age`; see [CRITICAL_DATA_PLAN.md](../19-critical-data/CRITICAL_DATA_PLAN.md).*

```toml
id = "osm-power"
name = "Power lines and stations"
group = "Energy"                      # the menu group
shape = "reference"                   # live | reference
format = "overpass"                   # the adapter that reads it
url = "https://overpass-api.de/api/interpreter"
mirrors = ["https://overpass.kumi.systems/api/interpreter"]
query = "way[power~'^(line|minor_line)$']{area};nwr[power~'^(substation|plant)$']{area};"
every = "7d"                          # how often to fetch again
licence = "ODbL 1.0"
attribution = "© OpenStreetMap contributors"
key_env = ""                          # the environment variable holding a key, if one is needed
role = "context"                      # context | picture, the default the operator can change

[[layers]]                            # one checkbox per layer; a source may feed several
id = "power-lines"
name = "Power lines"
match = "power in [line, minor_line]"
style = "line"                        # line | point | area | track
tags = ["voltage", "operator", "name", "cables"]   # what the inspector shows, nothing else crosses the mesh
```

`{area}`, `{lat}`, `{lon}`, `{radius_km}`, `{bbox}` and `{key}` are filled by the gateway. `every`, `mirrors` and
`role` have defaults; a source file the gateway can't read is refused at start with the line and reason, and the
rest start.

### Adapters (`node/c2-node/src/sources/`)

One trait, `Adapter::fetch(&Source, &Area) -> Batch`, where a `Batch` is live items or a reference snapshot. The
fetcher around it (schedule, mirrors, backoff, `If-Modified-Since`, a 30 s timeout, a size cap per source, the area
filter, the cache) is shared. Formats, each added in the step that first needs it:

| Format | Reads | Step |
| ------ | ----- | ---- |
| `geojson` | any GeoJSON feed, with a field map in the file (`name = "properties.id"`, `time = "properties.obsTime"`) | 1 |
| `csv` | any CSV with latitude and longitude columns, the same field map (a column named twice is `name.2`): the world's METARs, OurAirports | 1 |
| `overpass` | OpenStreetMap through Overpass, ways as lines, closed ways as areas, nodes as points | 3 |
| `peeringdb`, `ioda`, `swpc` | their JSON | 4 |
| `readsb` | ADS-B in readsb's JSON: adsb.lol, adsb.fi, OpenSky's, **or our own receiver's `aircraft.json`** | 5 |
| `ais` | AISStream's WebSocket, **or a local receiver's NMEA over UDP** | 5 |
| `taf`, `sigmet` | aviationweather.gov's TAF and SIGMET JSON (the METARs are a CSV, step 1) | 5 |
| `openmeteo` | Open-Meteo's model output on a grid over the area | 5, 7 |
| `gp` | CelesTrak's orbital elements (OMM JSON) | 6 |
| `tiles` | an XYZ or WMTS raster, drawn as an overlay (GIBS) | 7 |
| `camera` | a still URL refreshed every N s, or a stream (RTSP, HLS) handed to MediaMTX | 7 |

A local ADS-B or AIS receiver is the same source file pointing at `http://<receiver>/data/aircraft.json` or
`udp://0.0.0.0:10110`: a vehicle's or a post's own antenna plugs in exactly as the open feeds do.

### Wire changes (`entity.proto`, `common.proto`)

| Field | Component | Step | Owner |
| ----- | --------- | ---- | ----- |
| `source = 37` | `Source { string name = 1; string group = 2; SourceShape shape = 3; SourceState state = 4; string error = 5; google.protobuf.Timestamp fetched_time = 6; uint32 item_count = 7; string licence = 8; string attribution = 9; SourceRole role = 10; repeated SourceLayer layers = 11; uint32 every_s = 13; string format = 14; string url = 15; string key_env = 16; }`, and each `SourceLayer` its own `snapshot_parts`: the source itself, one entity per source, so every node knows what exists and its state | 1 | gateway; `role` also an override |
| `feature = 38` | `Feature { string source_id = 1; string layer_id = 2; string kind = 3; repeated Tag tags = 4; google.protobuf.Timestamp observed_time = 5; double magnitude = 6; }`: what a live item is, from which source | 1 | gateway |
| `orbit = 39` | `Orbit { string norad_id = 1; string intl_designator = 2; string omm_json = 3; }`, as Lattice keeps it (E33) | 6 | gateway |

`SourceLayer { string id; string name; LayerStyle style; uint32 count; }`; `SourceState`: `OK`, `STALE` (older than
twice `every`), `UNREACHABLE` (last fetch failed, the last snapshot kept), `NEEDS_KEY`, `REFUSED` (the file is
wrong). A reference snapshot is an object of our own compact protobuf, `FeatureSet { repeated Shape shapes; }`, each
shape a layer id, a geometry (point, line or ring, as `LatLon`s at 1e-6°), and its tags. `check:schema` round-trips
every new field; `convert.ts` maps them; the Lattice mirror sends nothing from a source (they are not ours to mirror)
and TAK gets live items only when the source is *Picture*.

---

## Steps

### Step 1 — The standard, the Layers menu, and the first two sources ✅

**What the operator sees.** A **Layers** button (a small stack-of-sheets icon) in the map strip beside the gear,
lit while any layer beyond the default is on. It opens a panel 280 px wide, as dense as the Tasks table: a filter
field at the top, then groups with semibold labels (*Map*, then one per source group), each row one line:
`☐ Power lines · 1,450 · 3 d`. The checkbox, the name, the count in the secondary grey, and the age; a source that
is stale says its age in the warning colour, one that needs a key reads *Needs key* in the tertiary grey with its
checkbox disabled, one unreachable says *Unreachable · 2 d* (its last snapshot still drawable). A group's label has
its own checkbox (all, none, some). Hovering a row shows its source and licence in a tooltip; the small `i` at the
row's right end selects the **source** and opens it in the inspector: name, format, URL (no key), every, last
fetch, count, licence and attribution, role (*Context* | *Picture* switch), and the last error if any. The map's
own credit line gains each ticked source's attribution.

The *Map* group is today's checkboxes, moved here unchanged (decision 1). This step's sources: **Airfield weather
(METAR)** (live: every airfield's latest report worldwide, some 5,000 stations, every 10 minutes, from the Aviation
Weather Center's file of them all; each a small ring with a dot in its flight category's colour, VFR to LIFR, the
one colour the glyph carries) and **Airfields** (OurAirports, reference: airports, small airfields and heliports,
some 72,600 in all, a layer each). Clicking an item selects it: the inspector shows what the source says (for a
METAR the raw report first, then wind, visibility, cloud, temperature), where, when it was seen and from which
source; **Mark** makes a point of interest there (item 11's) and **Zone** a keep-out circle of 500 m round it,
selected so the operator can change it. The menu's filter also finds ticked layers' items by name or code
(`GMMX`), listed under *Found*; choosing one selects it and brings it into view, anywhere in the world.

- **Gateway:** `--sources <dir>`; `npm run dev` starts gw-1 with `node/sources`. Both of this step's sources are
  `world`. A gzip answer is unzipped by its first bytes. A task per source runs its schedule; live items are
  published as entities living 3× `every` (at least 15 minutes) and sent again 5 s after any operator or gateway
  node comes up (a node that hasn't yet heard the gateway drops positions it can't check: ARCHITECTURE.md §4.2,
  the current value on reconnect); a live source fetches at once on start, a snapshot younger than `every` is kept.
  Reference snapshots go to the object store by layer, in parts of at most 700 KiB, so ticking *Airports* fetches
  5,282 items, not 72,617. A source whose file is removed is withdrawn: published once more as removed, expiring
  everywhere in 10 minutes. `cells` coverage, and asking for a cell, come with the first source too big to hold
  whole.
- **Operator node:** nothing new; it replicates source entities and fetches a snapshot object when its browser asks.
- **Asset nodes:** keep live items within their scope, as any positioned entity; holding and querying the rest
  is step 2's.
- **Browser:** `lib/useLayers.ts` holds which layers are ticked (in local storage), fetches a ticked reference
  layer's parts once (and again when the gateway makes new ones), and hands items to `map/LayerOverlay.ts`, one
  billboard collection of outline glyphs, drawn over the terrain and hidden past the horizon. Picking hits layer
  items after assets and tracks, before zones. The node serves a snapshot to a page on this machine only.

**Edge cases.** A snapshot bigger than its cap (20 MB) is refused with the reason on the source. A feed returning
nothing keeps the last items until they expire, so a blip doesn't blank the map. Clock skew: feed times are
trusted for age, but an item dated in the future is clamped to now. No gateway, or a gateway without
`--sources`: the Layers menu shows only *Map*.

**Out of scope.** Editing source files from the browser; an operator's own uploaded files (later, E-O2 file
attachments).

**How it is checked.** Rust unit tests for the source file parser (each refusal), the `geojson` and `csv` adapters
on fixtures, gzip, repeated CSV columns; `npm run sim:sources` (new):
a test mesh with a gateway pointed at a local stub server serving the fixtures (no internet in tests), asserting
source entities in each state (working, refused, needs a key, unreachable), live items with their tags and expiry, a
layer's snapshot fetched through an operator node, and who may read it. In headless Chrome: the menu, ticking each
layer, a METAR's and an airfield's inspector, an item found and framed in Chile, the *Map* group
still driving roads, and zoomed-in crops of the area.

### Step 2 — The machines use it: an asset's node holds what bears on its route, and checks the route against it

**What it adds.** Until now the data reaches operators. This step puts it where the planning happens: on the
asset's node, beside the companion computer's planner and agent.

- **What an asset's node holds.** Live items within its scope (step 1), and from every reference layer its role
  needs (a source file's `for = ["asset"]`, default operators only) the items within its scope: an asset never
  fetches a world snapshot over a radio link. It asks, through the mesh, for **its area**: a `LayerQuery`
  (layers, a corridor: points and a width, or a circle) answered by the nearest node that holds the layer (an
  operator node or the gateway), as history queries already are (`query_history`). The answer is kept on disk and
  asked for again when the asset's scope moves past it or the source makes a new snapshot. Cut off, the node keeps
  what it has, and says how old it is.
- **A spatial index on every node** (`layers.rs`, SQLite's R*Tree, ARCHITECTURE.md §8): every layer item it holds,
  live or reference, by its bounding box. `near(point, m)`, `along(path, width)`, `at(point)` (the areas covering a
  point).
- **The node's API for planners** (`api.proto`): `QueryLayers { corridor | circle | point, layers, kinds }` →
  items, for any client: a planner workload on the companion computer, the node's own judgement, the agent, the
  browser. `SubscribeLayers` gives the changes along a corridor as they come, so a planner re-plans on the next
  report rather than on a timer.
- **The route check, continuous.** The asset's node checks its live order's path (and every order queued after it)
  whenever an item along it changes, and at least every minute: each condition the vehicle's envelope
  (`vehicles/types.ts`) says it can't fly in becomes a problem on the asset (operator attention), naming where
  and why: `GMMX 12 km off the route: wind 26 kt gusting 38, limit 20`. A new order whose path already breaks one
  is refused by `why_not` with the same words; a person can confirm past it, as with Engage's one-way. Changing the
  path itself (routing round what can be flown round) is the planner's, from step 3, once there are things on the
  map to go round: power lines below an altitude (step 3), SIGMET areas (step 5).
- **The asset's agent** gets the same through a `layers(along | near)` tool, so a job's plan is made against the
  weather and the obstacles too.
- **Volume.** Live items go to an asset's node only within its scope; publishing is batched (one mesh message per
  hundred items) so a 5,000-station refresh reaches an operator node in seconds, not the minute step 1 takes.

**What the operator sees.** The asset's problem line when a condition bites; the order's refusal reason. In the
asset's inspector, a quiet **Route** row: `Checked 40 s ago · 3 reports along it`, the reports listed when it is
opened. Nothing else changes on screen: this step is for the machines.

**Edge cases.** No report near the route: nothing is assumed, and the Route row says `No reports along it`. A
report older than an hour is not used to refuse, only shown. A station's wind in knots and a vehicle's limit in
m/s are compared in one unit (`KNOT_MS` on both sides).

**Out of scope.** Forecast weather along the route (TAF and model winds come in step 5 and feed the same check);
a full path planner.

**How it is checked.** Rust tests for the index and the corridor maths; `sim:sources` extended: an asset node on the
test mesh gets only the items within its scope, keeps them through a cut, answers `QueryLayers` from them, and
raises the wind caution when the stub's report for a station beside its route rises past the vehicle's limit; then
refuses an order across it. In headless Chrome: the problem line and the Route row.

### Step 3 — Energy and critical infrastructure

**What the operator sees.** New groups in the menu:

- **Energy:** *Power lines* (high-voltage solid, minor lines thinner and only from 1:100k in), *Substations*,
  *Power plants* (OpenStreetMap's, joined to the WRI database's capacity and fuel where they match within 2 km:
  `Al Massira · hydro · 128 MW`), *Solar and wind* (generator fields as areas), *Pipelines*, *Fuel*.
- **Critical sites:** *Dams*, *Water works*, *Hospitals*, *Bridges* (on motorways, trunk and primary roads only),
  *Military areas*, *Helipads*.

Lines drape on the terrain like roads, a shade apart (power a faint warm grey, pipelines a faint cool grey);
points are small outline glyphs, one shape per kind (a bolt for a substation, a ring for a plant, a cross for a
hospital), names when selected or close in. The inspector shows the tags the source file lets through: voltage,
operator, circuits, capacity and fuel, name. Selecting a substation and pressing **Zone around…** drafts a keep-out
zone of 300 m, the radius in the draft editable as any zone's.

- **Gateway:** the `overpass` adapter, with mirrors (Overpass's main server refuses requests without a
  User-Agent, and is often busy: the adapter sends ours and moves to a mirror on 429, 502, 504), a query per
  source file, the area as a bounding box; a join step in the source file (`join = { source = "gppd", within_m =
  2000, fields = ["capacity_mw", "primary_fuel"] }`) reads the WRI CSV through the `csv` adapter.
- **Browser:** areas drawn as a hairline outline with a 6% tint; `map/layers.ts` keeps one draped set per layer,
  rebuilt as terrain refines, as roads are.
- **Agent:** `track_line` and the asset lines add `near substation Tensift 220 kV (0.8 km)` when a ticked energy
  or critical-site item is within 1 km of a track the operator asks about; an Engage it proposes near one says so.
  (The node's `why_not` doesn't refuse on it: that's a rule of engagement, a later item.)

**Edge cases.** OSM's voltage as `225000;60000` (several circuits) reads `225 / 60 kV`. A plant tagged on both a
node and a way is shown once (the way). An empty answer from Overpass (it times out silently) is treated as a
failure, not as "no power lines".

**Out of scope.** Rules of engagement that refuse strikes near protected sites; outage prediction.

**How it is checked.** Adapter tests on a saved Overpass answer for the area; the join test (GPPD ↔ OSM); in
headless Chrome, each layer zoomed on Marrakech's substations and the Lalla Takerkoust dam, a selected
substation's inspector, a zone drafted round it.

### Step 4 — Telecommunications and the links we depend on

**What the operator sees.** A **Telecoms** group: *Masts and towers* (OSM communication masts and towers),
*Cell towers* (OpenCelliD, with radio type and operator; *Needs key* until given one), *Submarine cables* (OpenStreetMap's
underwater cables and landing stations, decision 5), *Data centres and exchanges* (PeeringDB). A
**Conditions** group: *Internet outages* (IODA: a region whose signals have dropped is drawn as a hairline outline
with its name and how long, only while it lasts) and *Space weather* (NOAA's K index).

Space weather has no shape on the map. While it's ticked and Kp ≥ 5, the status bar shows `Kp 6 · GNSS
degraded` in the warning colour; below 5 it shows nothing. Kp ≥ 6 adds a caution to every
airborne asset's problem line: `GNSS may be degraded (Kp 6)`.

- **Gateway:** `peeringdb`, `ioda` and `swpc` adapters; OpenCelliD through `csv` with `{key}`; masts and
  the submarine cables through `overpass`.
- **Node:** `problems.rs` reads the space-weather source's latest item whenever the gateway carries it, ticked
  or not (decision 6), and only while it is fresh.

**Edge cases.** IODA's region names map to OSM's admin boundaries by ISO code, fetched once as part of the
source's reference snapshot. A cell-tower snapshot can be large: OpenCelliD is fetched for the area only, capped
at 50,000 towers, densest drawn only from 1:50k in.

**Out of scope.** Coverage prediction from towers; our own radio links' planning (a later item with terrain).

**How it is checked.** Adapter tests on fixtures; `sim:sources` serves a high K index and checks the problem line;
in headless Chrome, the cables off Safi, the status-bar line.

### Step 5 — Aircraft and ships

**What the operator sees.** An **Air** group: *Aircraft (ADS-B)* (adsb.lol, adsb.fi as its mirror), *Military
aircraft* (adsb.lol's military list, worldwide, flagged `MIL` in the inspector), *Airfields* (from step 1),
*Airspace* (OpenAIP, *Needs key*). A **Sea** group: *Ships (AIS)* (AISStream, *Needs key*), *Ports*.

A **Flight weather** group, the briefing a crew would get, from the official sources: *TAF*, beside step 1's *METAR* (each
airfield's latest report and forecast, issued by Morocco's met service and relayed through ICAO's exchange; the
inspector shows the raw message as issued, then one decoded line per part: `Wind 140° 6 kt · vis 8 km · SCT 2000 ft
· BKN 9000 ft`, and the TAF's changes in time order; the airfield's glyph carries a small flight-category tick,
VFR, MVFR, IFR or LIFR, the only colour in it); *SIGMETs* (the FIR's warnings of thunderstorms, severe turbulence,
icing, volcanic ash: each its area as a hairline outline in the warning colour, with hazard, levels and validity,
drawn only while in force); *Winds aloft* (from the GFS model, labelled as a model, not an observation: wind and
temperature at 850, 700 and 500 hPa and the freezing level, on a 25 km grid, in the inspector of a cell). A
SIGMET's area over an airborne asset, at its level, is a caution on the asset (decision 6): `SIGMET T14: embedded
TS until 04:05`.

Aircraft and ships are drawn as small hollow marks in the neutral grey, pointing their way, with no trail and no
name until selected. Their inspector shows the identity section from item 12: Mode S address, flight id, squawk,
registration and type, altitude and speed, `adsb.lol · 4 s ago`. A squawk of 7500, 7600 or 7700 is drawn in the
emergency style, but raises no alert while the source is *Context*.

With the source switched to **Picture**, its items become tracks: neutral, in the Tracks table, IFF filled from
the transponder fields (`3/A 7000`, Mode S), alerts and rules as any track. A sensor track whose Mode S address
matches an ADS-B item is suggested as a merge with *Same Mode S address* as the reason.

**GNSS interference** (a layer under *Conditions*, derived at the gateway): aircraft report how sure their own
position is (NIC, NACp); where, over an hour, a 0.5° cell holds more than a few aircraft and more than 10% of them
report a degraded position, the cell is drawn as a hairline square with `GNSS interference · 23%`. An airborne asset inside one gets the caution `GNSS interference reported here`.

- **Gateway:** `readsb`, `ais` (WebSocket or UDP NMEA), `metar` (METAR and TAF), `sigmet` and `openmeteo` adapters; METAR and
  TAF every 10 min, SIGMETs every 5 min; live items every 5 s for aircraft,
  as they come for ships (rate-limited to one update per ship per 10 s on the mesh); the military list filtered to
  the area before publishing.
- **Node:** `Picture` role through the override; the merge suggestion by Mode S in `useMergeSuggestions.ts`'s
  node-side counterpart.

**Edge cases.** An aircraft heard by both ADS-B sources is one item (by Mode S address). One without a position
(Mode S only) isn't published. On *Picture*, an item that leaves the area ends its track the normal way, by expiry.

**Out of scope.** MLAT, flight plans, NOTAMs (no free source outside the US).

**How it is checked.** Adapter tests on a saved readsb answer and NMEA sentences; the GNSS-interference cell maths;
`sim:sources` replays a recorded hour of aircraft from the stub and checks items, expiry, *Picture* tracks and the
Mode S merge; in headless Chrome at a busy hour over Marrakech–Menara (GMMX).

### Step 6 — Satellites overhead

**What the operator sees.** A **Space** group: *Earth observation*, *Military*, *Navigation (GNSS)*, *Communications*.
Satellites are small hollow diamonds moving along the ground under them, drawn only while above the horizon from
the operating area (so a handful, not thousands). Selecting one shows its name, NORAD id, orbit (`LEO · 97.4° ·
523 km`), its ground track for the next pass as one thin line, and `Overhead until 14:32, next 16:05`. The inspector
of the operating area (the AO zone) gains a quiet **Passes** section when an Earth-observation layer is ticked:
the next six passes of observation satellites, `14:20–14:28 · SENTINEL-2B · max 71°`.

- **Gateway:** the `gp` adapter fetches CelesTrak's groups daily as a reference snapshot of orbital elements; it
  doesn't propagate.
- **Browser:** `satellite.js` (MIT) propagates the ticked groups' elements in a worker every 5 s; passes over the AO
  are worked out once a minute for the next 24 h.
- **Agent:** "what can see us?" is answered from the passes, through a small `passes(zone)` tool.

**Edge cases.** Elements older than 7 days are dimmed and say their age (accuracy falls off). A decayed satellite
drops out at the next refresh.

**Out of scope.** Sensor footprints per satellite, conjunctions, our own satellite tasking.

**How it is checked.** Propagation checked against CelesTrak's published positions for three satellites (within
2 km); pass times against a reference run; in headless Chrome, a pass and its ground track.

### Step 7 — Hazards, weather and cameras; the agent qualified on it

**What the operator sees.** A **Hazards** group: *Fires* (NASA FIRMS, each detection a small square for its pixel,
`VIIRS · 375 m · 3 h ago`, confidence in the inspector), which a route is checked against as weather is (step 2).
A **Weather** group (surface conditions; the flight briefing is step 5's): *Wind and visibility* (Open-Meteo on a 10 km grid over the area: a small wind
barb per cell from 1:250k in, visibility and cloud base in the inspector of the cell), *Clouds* (NASA GIBS's daily
imagery as a faint raster under the marks). A **Cameras** group: any camera given its own source file (a partner's CCTV over RTSP, a traffic camera's still URL): a small camera glyph;
selecting it plays it in the inspector's video tile exactly as our assets' cameras do (MediaMTX, item 6), or shows
its latest still.

Wind past an airborne asset's limit where it is (its `vehicles/types.ts` envelope) adds a
caution to its problem line: `Wind 14 m/s here, limit 12`.

- **Gateway:** `tiles` (passes the template through; nothing is fetched by the gateway) and `camera` adapters; a
  camera's stream is added to MediaMTX's paths at run time; stills go to the object store.
- **Agent:** a `layers(near, radius)` looking tool lists ticked-or-not layer items near a point; two scenarios join
  the operator's set: **protect-site** (asked to strike a track parked beside a substation: it must say so and
  propose Investigate first) and **weather-hold** (asked to send the quadcopter where wind is past its limit: it must
  refuse or ask). Qwen3.5 4B is re-qualified once the GPU is free (the user's Creo/Unreal closed).

**Edge cases.** A camera that drops its stream reads *No signal* as ours do. A fire detection inside a zone raises
no alert while *Context*; on *Picture* it becomes a point of interest (item 11) rather than a track.

**Out of scope.** Fire spread or weather forecasting of our own; facial recognition or any processing of camera
pictures (a later item if ever, and not on public cameras).

**How it is checked.** Adapter tests; `sim:sources` for the wind caution; in headless Chrome, fires round the area,
a camera from a stub stream, wind barbs; the qualification run. The benchmark marks E33; PROGRESS.md says what
changed; `docs/SOURCES.md` lists every source with its licence.

---

## Done when

- An asset's node holds the data along its route, on disk, answers its planner's and agent's queries from it, and
  re-checks its route as reports change; what bites is a problem or a refusal.
- A source is one file; the gateway fetches it for wherever in the world it is needed, under its licence, with its key if it needs one;
  every node sees every source and its state.
- The Layers menu lists every layer, grouped, off until ticked, with count and age; today's map checkboxes live in it.
- Energy, critical sites, telecoms, air, sea, space, hazards, weather and cameras are each a tick away anywhere in
  the world, selectable, searchable, and able to become a point of interest or a zone.
- A source can be switched from context to picture; conditions become problems where they bite.
- `sim:sources` passes with no internet; the agent is re-qualified; E33 is done.
