# Weather: the forecast a crew flies on, held by the machine that flies it

Roadmap item 14. It replaces the weather parts of item 13 (steps 5 and 7's *Flight weather*, *Winds aloft* and
*Weather* groups). Item 13's step 1 METARs stay as they are and feed this item. It runs **before item 13's step 2**,
because it builds what step 2 then generalises: an asset's node holding the data for its own reach, a query API
for planners, and a route checked as the data changes.

**Goal.** Weather done the way aviation does it. That means the global model grids that flight-planning systems and
electronic flight bags are built on, and the official ICAO briefing (METAR, TAF, SIGMET, pilot reports) beside them.
Each asset's node holds the 4D weather for the circle it can actually reach: a quadcopter's 20 km, a delta wing's
500 km, never the globe. The node holds it on disk, so it still has it when cut off. Its planner flies through the
wind rather than against it, its route is re-checked whenever a new forecast or report arrives, and what bites
becomes a problem or a refusal. The browser is one client of the same data. It can draw it the way Windy does:
wind as moving streamlines, clouds, rain, icing and turbulence, at a chosen level and time, with a sounding at any
point and a profile along any route.

The user, 2026-11-04: "it is important later for assets to plan their routes. so its not a frontend display
thing… the drones headless companion computer will have the data (the radius it needs not all)… the frontend is
just a client that has the option to visualize it, it lives beside the node and is used by path planning
navigation algorithms to plan best routes on board". And: "currently the weather data is not well done".

> **Revised 2026-11-04, after step 1.** The user: "not just a frontend thing" meant the data must not be served
> straight from an API to the browser, not that it isn't drawn: "the operator definitely should have the option to
> display it". And wider: an asset holds on board **all the data relevant to its decisions**, "not just weather and
> terrain", each kind "easy to turn off or add". So: the map's drawing moves up to step 2; step 3 is one on-board
> mechanism for every source (weather, terrain, and item 13's layers by one line in their files); any node with
> internet fetches, not only the gateway; the operator node keeps a buffer round its assets' reach and fetches the
> rest of the world only while it is looked at.

**What's there today.** METAR stations worldwide as live entities (item 13 step 1); the source standard (a TOML file
per source, adapters, the gateway's fetcher with mirrors, backoff, caps and states); the object store with peers'
on-demand fetch (`objects.rs`), for anything too big to be an entity; `TaskCatalog.cruise_mps` and `home`, and an
endurance on the asset, from which the node already works out reach (`problems.rs`); problems and `why_not`
refusals; agent proposals drawn on the map; the Layers menu.

**What's wrong with it.** A METAR is a point on an airfield, at the surface, now. A route is a line through
the air, at altitude, in the next hours. Nothing we hold says what the wind is at 1,500 m over the ridge in two
hours. The Open-Meteo points in item 13's plan were the wrong tool too: a convenience API with a rate limit, one
point at a time, not the grids themselves.

---

## What was checked (2026-11-04, from this PC)

| Source | What it is | Key | Answered | Measured |
| ------ | ---------- | --- | -------- | -------- |
| **NOAA GFS 0.25°** via NOMADS's GRIB filter | The global model run by WAFC Washington, the one the official world area forecasts are made from; behind most flight-planning apps and one of Windy's models. 4 runs a day, hourly to 120 h, then 3-hourly to 384 h | none | ✅ | One forecast hour, 79 fields (wind, temperature, humidity, height and vertical motion on 10 pressure levels from 1000 to 200 hPa; surface gust, visibility, low/mid/high cloud, CAPE, rain rate), cut at the server to a 1,000 km box round the demo's area: **183 KB, 2.6 s** |
| **ECMWF IFS 0.25° open data** | The European centre's model, the best global model, Windy's default. CC BY 4.0. 4 runs a day (00/12 to 15 days, 06/18 to 90 h), 3-hourly | none | ✅ | Global file per step with an `.index`: each field fetched alone by byte range, about 0.3–0.8 MB a field globally |
| DWD ICON global | 13 km, open | none | ✅ | Icosahedral grid, global only as that; left out (decision 2) |
| **aviationweather.gov** (the Aviation Weather Center) | The official ICAO messages a crew is briefed on, relayed worldwide through the ICAO exchange | none | ✅ | TAF: all of them as one `tafs.cache.xml.gz` (343 KB) or per station; **international SIGMETs** worldwide (119 KB, e.g. a volcanic ash SIGMET over Indonesia, area, base and top, movement); US SIGMET/AIRMET and **G-AIRMET** (gridded icing, turbulence, IFR, mountain obscuration over the US); **PIREPs and AIREPs** by box (260 KB over Europe and North Africa, 6 h) |
| **EUMETSAT EUMETView** (WMS) | Meteosat, over Europe, Africa and the Atlantic: the satellite for the demo's area. Every 15 min | none | ✅ | Infrared 10.8 µm, cloud mask, **cloud-top height**, visible, water vapour, fog, dust, ash RGBs as WMS pictures; **RDT** (rapidly developing thunderstorms, the convection nowcast) also as GeoJSON cells through its WFS (`msg_fes:rdt`): a cell over northern Morocco at 34.7° N 3.9° W when checked, with its coldest cloud top and cooling rate |
| **NASA GIBS** | GOES-East, GOES-West and Himawari: the rest of the geostationary ring, about every 10 min; IMERG rain every 30 min, global | none | ✅ | Clean infrared and GeoColor per satellite, `IMERG_Precipitation_Rate_30min` |
| RainViewer | Radar composites, where radars exist | none | ✅ | Little coverage over Morocco; added for the world, not the demo |
| **WAFS** (the official world area forecast grids: icing, turbulence, cumulonimbus, winds and temperatures aloft) | What airlines' flight planning uses for hazards | **account** | ❌ 403 | No longer open on NOMADS. Distributed through WIFS (the US) and SADIS (the UK), free to aviation users who register. Left as a source file waiting for an account (decision 4) |
| GTG (turbulence) and CIP (icing), NOAA | The best gridded turbulence and icing | none | ✅ | United States only (`gtgn` is a 30 MB CONUS grid every 15 min); taken over the US, derived elsewhere (decision 4) |

**What a reach costs** (measured in step 1, 2026-11-04). A 500 km reach with its margin touches eight 5° squares.
One forecast hour of one square, with every field (106: 9 on 10 levels, 16 at the surface), is about 36 KB as our
tile, 0.78 bytes a value, tighter than the 1.3 bytes a value of the GRIB2 NOMADS sends. GFS keeps 73 hours (hourly
to 48 h, then 3-hourly to 120 h), so a whole run over that reach is **about 23 MB**; the 1° world grid beside it is
another 37 MB, for operator nodes only. A run comes every 6 hours. (The plan's first figure, 3 MB, assumed 17
3-hourly steps; it was wrong.) An asset over a radio link therefore can't take whole runs as they come: step 2
fetches the near hours over where it is first, and the rest of the disk as the link allows. A quadcopter's 20 km
needs one or two squares: 3 to 6 MB a run.

---

## Principles

- **The node holds the weather; the browser draws it.** Weather is node data in our own compact format. It is not
  GRIB in the browser, and not a web API the browser calls. The asset's planner, its route check, its agent and the
  operator's map all read the same numbers through the node's API (ARCHITECTURE.md §2.3, §9).
- **Each node holds its reach, not the world.** An asset's node holds the grids over its **reach disk**: from where
  it is, as far as it could fly on what it has left, plus a margin (25% or 50 km, whichever is more). It also
  holds the disk round home and round every point of its queued orders. This is decided on the node from what it
  already knows (cruise, endurance, home, its orders), and moves with it. An operator node holds its assets' reach areas, and
  while it has internet, fetches whatever its operators look at for as long as they look. Any node with internet
  fetches for the others; one at a time per source, so each run is downloaded once.
- **Fetch at the source what you need, once.** The gateway cuts at the server where the server allows it (GFS's
  filter takes a box and the fields), and by byte range where it doesn't (ECMWF's index). It decodes GRIB2 once.
  What crosses the mesh is our own **weather tile**: 5° × 5°, one model run, a block of forecast hours, every
  field, quantised to its own precision, deflated, content-addressed in the object store. A tile is fetched by the
  nodes that need it and kept until its run is superseded.
- **4D, at the altitude flown.** Every field has height: pressure levels carry their geopotential height, so
  "wind at 1,500 m MSL" is interpolated from the levels round it, not guessed from the nearest one. Interpolation is
  bilinear in space, linear in height and linear in time between forecast steps. The surface (10 m wind, gust,
  visibility, cloud base) is its own level, and AGL is worked out from the terrain the node holds (step 3: terrain is on board too).
- **Observation beats forecast where it exists.** A fresh METAR near the route corrects the model's surface wind
  and cloud base there (the report wins within 20 km and its first hour). A PIREP of severe turbulence or icing is
  a hazard at its level for an hour. A SIGMET is a hazard volume until it expires, whatever the model says.
- **Honest about what it is.** Every value says whether it is an observation, an official forecast (TAF, SIGMET)
  or a model, which model and run, and how old. Two models are kept where both exist. Where they disagree past a
  threshold (wind by more than 8 m/s or 40°) the value is marked *uncertain* and the route check uses the worse of
  the two. Turbulence and icing derived from model fields are labelled *derived*, never passed off as WAFS.
- **Conditions become problems, ticked or not** (item 13, decision 6). The route check runs on the asset's node
  whether or not anyone draws the weather.
- **Quiet on the map, Windy in substance.** The map's colours stay as they are (locked). Weather draws over them,
  translucent, one field at a time, and nothing is drawn until ticked. Colour is spent on meaning: wind past the
  selected asset's limit is the only wind drawn in the warning colour.

---

## Decided unless the user says otherwise

1. **Weather is its own item (14), done before the rest of item 13.** It is the first data the machines plan with,
   and it is the hardest case of item 13's step 2: 4D, forecast, large. Its step 3 is the on-board mechanism for every
   source, vector layers included, so item 13's step 2 shrinks to the spatial index and the route check over
   vector items.
2. **Two models: GFS and ECMWF.** GFS because its server cuts the box, hourly steps to 120 h, and it is WAFC
   Washington's own model. ECMWF because it is the better forecast. With both, model disagreement becomes a measure
   of uncertainty, the way a forecaster reads it. ICON is left out: its global grid isn't latitude-longitude, so it
   would mean a remapping for a third opinion. Its source file is easy to add later.
3. **Our own tile format, not GRIB, across the mesh.** GRIB2 has several packings (GFS uses complex packing,
   ECMWF CCSDS) that every node, planner and browser would have to decode. The gateway decodes once. A tile is
   16-bit values with a scale and offset per field, deflated (which every browser inflates natively), and readable by a 50-line decoder in Rust,
   TypeScript, or C++ on the companion computer.
4. **Turbulence and icing derived where nothing open is official.** WAFS is the right source and needs a WIFS or
   SADIS account. Its source file ships disabled with *Needs account*. When the user registers, it becomes the
   hazard source with no code change. Until then the gateway derives from each model run:
   **icing potential** (cloud or humidity ≥ 85% between 0 and −20 °C, graded by temperature and vertical motion),
   **clear-air turbulence** (Ellrod's index: vertical wind shear × deformation, between the levels) and
   **convection** (CAPE with lifted index and model rain rate). Over the US, GTG and CIP replace the derived fields.
5. **Satellite imagery is for the operator, the model's cloud is for the machines.** A drone plans with numbers
   (cloud cover by layer, cloud base, cloud top), so the cloud it plans with comes from the models and METARs.
   Satellite pictures (Meteosat, GOES, Himawari, and RDT's storm cells, which the node also uses as a hazard) are
   raster overlays passed to the browser. The operator sees what is really there now, beside what the model said
   would be.
6. **Wind-optimal routing on board.** The asset's node gets a route planner that uses the wind field: a
   time-dependent search over a grid round the straight line, ground speed from airspeed plus the wind at each cell
   and time, minimising time or energy, hard-avoiding what the vehicle can't fly in. It proposes. A route is flown
   only through an order, as any proposal is.
7. **No play button.** Time is a thin scale the operator scrubs, stepped by keys. It is not a transport bar
   (CLAUDE.md) and nothing animates by itself except the wind's streamlines.

8. **The layer set is the one ForeFlight and Garmin Pilot fly with, from their sources or the ones theirs are made
   from** (revised after step 2, below). Where they buy a picture we can't (The Weather Company's global radar and
   lightning), we take the national or satellite product it is built from, and say what it is.

---

## The layers, as ForeFlight and Garmin Pilot draw them (revised 2026-11-04, after step 2)

The user, after step 2: "follow ForeFlight's overlays. The ones I like so far are wind [and] temperature, but the
rest don't seem like they follow general-aviation-relevant data… also take Garmin [Pilot] as a reference… they
serve as a good filter for what data is relevant for a flying asset." And: "it is extremely important to pull from
the highest quality data sources possible. If possible use the same sources they do."

**What was wrong.** Step 2 drew every model field as a drape: rain, cloud base, visibility and CAPE from GFS. No
electronic flight bag shows those. A crew looks at **observations first** (radar, lightning, satellite, the METAR
at each airfield, pilot reports) and at the **official advisories** (SIGMETs, AIRMETs). Model grids are kept for
what only a model can say, at altitude and ahead in time: winds, temperatures, clouds at a level, icing,
turbulence and the freezing level. A model's guess at rain or visibility now is worse than the radar and the METAR.
The CAPE index is a forecaster's tool, not a pilot's; lightning and echo tops answer the same question with what
is really there.

**Their layers and their sources.** Checked 2026-11-04 from ForeFlight's and Garmin's own pages and support
articles, and each of our sources fetched from this PC:

| Layer | ForeFlight · Garmin Pilot | Their source | Ours | Where | Checked |
| ----- | ------------------------- | ------------ | ---- | ----- | ------- |
| **Winds** | Winds (Speeds) · Winds Aloft | GFS (ForeFlight's *Global Winds Engine*) | GFS and ECMWF, the level chosen | world | ✅ step 1 |
| **Temperature** | Winds (Temps) · Temps | GFS | GFS and ECMWF | world | ✅ step 1 |
| **Clouds** | Clouds: GFS cover *at the altitude chosen*, greys | GFS | GFS cloud cover on its pressure levels (`TCDC`), at the level | world | ✅ in the filter |
| **Icing** | Icing (US), Icing (Global) · Icing | US: NOAA's **DAFS** in-flight icing (IFI, 3 km; replaces CIP/FIP). Global: derived from GFS | **The same:** DAFS IFI from NOMADS; derived from GFS and ECMWF elsewhere; WAFS when an account is set | US · world | ✅ `dafs.tHHz.ifi.3km.conus` |
| **Turbulence** | Turbulence (US), (Global) · Turbulence | US: **DAFS GTG** (3 km, EDR, to FL450). Global: EDR derived from GFS, clear air only | **The same:** DAFS GTG; elsewhere ours, now graded in EDR at GTG's thresholds (light 0.15, moderate 0.22, severe 0.34) | US · world | ✅ `dafs.tHHz.gtg.3km.conus` |
| **Freezing level** | · Freezing Levels | model | GFS and ECMWF | world | ✅ step 1 |
| **Radar** | Radar (NEXRAD, Global) · Radar, Future Radar | The Weather Company (paid) | US: NOAA **MRMS** composite (1 km, 2 min: the mosaic the US pictures are made from). Europe: EUMETNET **OPERA** (CC BY 4.0, via MeteoGate). Elsewhere: **RainViewer**'s national-radar relay, and where no radar reaches (Morocco), Meteosat's **H SAF** precipitation (MTG and microwave, 10–15 min), marked *satellite estimate*. Forward in time: the model's rain rate, as Garmin's Future Radar | world | ✅ MRMS 1.7 MB · RainViewer · H40B/H60B; OPERA to set up |
| **Lightning** | Lightning · Lightning | The Weather Company / SiriusXM | Meteosat **MTG Lightning Imager** (Europe, Africa, Atlantic; 5 min); **GOES GLM** (the Americas). Asia and Oceania have no open source: said, not hidden | ⅔ of the world | ✅ `mtg_fd:li_afa` |
| **Echo and cloud tops** | (via satellite) · Echo Tops, Storm Tops | MRMS | US: MRMS **echo tops** (18 dBZ); elsewhere **cloud-top height** from Meteosat (NWC SAF) and GOES | world | ✅ `EchoTop_18`, `msg_fes:cth` |
| **Satellite** | Satellite (IR, Color IR) · Infrared, Visible | The Weather Company | **Meteosat MTG FCI** IR 10.5 µm and visible (EUMETView); **GOES** and **Himawari** (NASA GIBS) | world | ✅ |
| **Surface, anywhere** | Flight Category, Ceiling, Visibility, Surface Winds (station plots) · METARs | METAR, TAF (NOAA) at airfields | Our drones take off and land anywhere, so the surface is wanted **at any point**, not at airfields. US: NOAA **RTMA** (2.5 km analysis of wind, gust, ceiling and visibility, every 15 min) and **HRRR** ahead. Elsewhere: the models, **corrected by the METARs near them** (principle 4). The METARs themselves stay as they are: the ground truth, the ring's category | US · world | ✅ `rtma2p5_ru` on NOMADS; METAR (item 13) |
| **Advisories** | AIR/SIGMETs, CWAs, G-AIRMETs · AIRMETs, SIGMETs | aviationweather.gov | **The same** | world / US | ✅ |
| **PIREPs** | Pilot Reports · PIREPs | aviationweather.gov | **The same** | world | ✅ |

**Dropped from step 2:** the *Rain*, *Cloud base*, *Visibility* and *Thunderstorms (CAPE)* drapes. The model's
values stay in the tiles and on board; a planner still reads them where nothing better exists (decision 5's
principle, turned the other way: the machines take the model where observations don't reach).
**Left out:** surface analysis (fronts and isobars come from the US and UK centres only, and the operator acts on
wind, not on pressure charts); MOS (US only); smoke.

**One quality gap, stated.** The Weather Company's global radar and lightning are bought by ForeFlight and Garmin.
Outside the US and Europe our radar is RainViewer's relay or a satellite estimate, and Asia has no open lightning.
Buying The Weather Company's feed (or Vaisala's GLD360 for lightning) would close it; that is the user's decision.

**In the Layers menu** (the *Weather* group, ForeFlight's order): **Radar · Lightning · Satellite · Echo tops**, then
**Winds · Temperature · Clouds · Icing · Turbulence · Freezing level**, then **SIGMETs · G-AIRMETs · PIREPs**, then the
model sources. Radar, Satellite and the model fields are one at a time, as now; Winds and Lightning draw with any of
them; advisories and PIREPs are marks, ticked independently. Each layer's inspector names its source and coverage;
outside it, the layer is bare and the strip says `No lightning source here`.

**Why airfields aren't the focus.** The user, 2026-11-04: "our drones are destined to take off and land from
anywhere by design, so focusing on airport weather data is not really that relevant." So there are no station label
modes (ForeFlight's Ceiling, Visibility and Spread plots). The surface a drone launches into is read at its own
point: the readout at the pointer, the launch and landing points of an order (step 5) and the sounding (step 6).
METARs, TAFs and PIREPs stay for one reason: they are the only **measurements** of the low air outside radar. A
METAR 15 km away says what the wind and cloud base really are, where the model only estimates. They correct the grid
on board rather than being a map to read.

---

## The data

### Weather sources (`node/sources/wx-*.toml`)

The item 13 standard with `shape = "grid"`, a new shape: the gateway cuts, decodes and tiles it.

```toml
id = "wx-gfs"
name = "GFS 0.25° (NOAA)"
group = "Weather"
shape = "grid"
format = "grib2-gfs-filter"          # or grib2-ecmwf-index, wms, tiles
url = "https://nomads.ncep.noaa.gov/cgi-bin/filter_gfs_0p25.pl"
runs = ["00", "06", "12", "18"]
available_after = "3h30m"            # how long after the run's time its files are complete
steps = "0-48/1, 51-120/3"           # forecast hours kept
levels = [1000, 925, 850, 700, 600, 500, 400, 300, 250, 200]
fields = ["u", "v", "t", "rh", "gh", "w", "gust", "vis", "lcc", "mcc", "hcc", "cbase", "ctop", "cape", "prate", "pmsl", "frz"]
licence = "Public domain (U.S. Government work)"
attribution = "NOAA NCEP"
```

`wx-ecmwf.toml` is the same with `format = "grib2-ecmwf-index"`, `runs = ["00", "12"]` (06/18 stop at 90 h) and
3-hourly steps to 120 h. The gateway maps our field names to each model's parameters (GFS `UGRD`, ECMWF `u`). It
fills a field one model lacks (ECMWF's open data has no cloud base) from what it has, or leaves it out, and says so
on the source. Observation and briefing sources (`taf`, `isigmet`, `airsigmet`, `gairmet`, `pirep`) are live, as
item 13 step 1's METAR is. Imagery (`eumetview`, `gibs`, `rainviewer`) is `shape = "tiles"`, passed through.

### A weather tile (an object)

`c2-wx`'s format, version 2 (its `lib.rs` has the layout): model, run, the square, the forecast hours, the
levels, then each field quantised to its precision (0.05 m/s for wind, 0.05 K, 0.5 m of height, a whole number
for an index), each value stored as its difference from its neighbour, low bytes and high bytes apart, a bitmap of
missing values, all deflated. A tile is one model run, a 5° square at 0.25° (21 × 21 points, sharing its edges)
and six forecast hours, under the object store's 768 KiB with every field. A left-neighbour prediction was
measured against a planar one and one across time on real tiles: none did better. Its hash is its object id; the
source entity lists the run's tiles. The world grid is the same at 1°, in eight 90° squares of two hours, with
the fields drawn zoomed out (wind and height at 850, 700, 500 and 300 hPa; surface wind, gust, temperature,
cloud, rain, CAPE).

### On the wire (`entity.proto`, `api.proto`)

| Field | Where | What |
| ----- | ----- | ---- |
| `WeatherLimits` | an asset's component, from its vehicle type (`vehicles/types.ts` gains `weather`, and the node reads it from the catalog as it reads `cruise_mps`) | max wind and max gust at flight level, max crosswind for take-off and landing, min visibility and min ceiling to launch and land, icing tolerance (none / light), turbulence tolerance (light / moderate), max rain rate, temperature range, service ceiling |
| `WxHazard` | a live item's component (SIGMET, G-AIRMET, PIREP, RDT cell, a derived-hazard area) | kind (TS, TURB, ICE, VA, TC, MTW, CB, IFR), severity, base and top in metres, valid from and to, movement, its area, its source and raw text |
| `WeatherHeld` | an asset's component | what its node holds: models, runs, the reach disk (centre, radius), the oldest step, how far ahead; *Cut off · weather 9 h old* when it is |
| `WeatherAt` | `api.proto` | a point (lat, lon, alt MSL or AGL, time) → every field interpolated, per model, with origin and age, plus hazards at that point |
| `WeatherAlong` | `api.proto` | a path with times (or a cruise speed to work them out) and its altitude profile → samples every 1 km or 30 s, each leg's head- and crosswind, what bites with where and why |
| `GetWeatherGrid` | `api.proto` | a box, levels, fields, times → the tiles themselves, for a planner that wants the whole field to search over, not points |
| `SubscribeWeather` | `api.proto` | a box or a path: told when a new run, report or hazard changes it, so a planner re-plans on new data, not on a timer |

`check:schema` round-trips the new fields. The Lattice mirror sends none of it; TAK gets SIGMETs as CoT shapes only
when the source is *Picture*.

---

## Steps

### Step 1 — The models in: GFS and ECMWF, cut, decoded and tiled at the gateway

**What it adds.** The gateway fetches each model run when its files are complete. GFS comes through the filter, one
request per forecast hour for the boxes it needs. ECMWF comes by `.index` and byte range per field, cut to the same
boxes. The gateway decodes GRIB2 (the `grib` crate: simple, complex and CCSDS packing; any packing it can't read
fails the source with the template number) and writes `WxTile`s and the 1° overview to the object store. It
derives icing, turbulence and convection into the same tiles (decision 4). **Which boxes:** the union of every
asset's reach disk the gateway hears (`WeatherHeld`'s wanted disk, published by each asset's node), every zone,
`--area`, and every box an operator node has asked for in the last 6 hours. Near steps first (0–12 h), then the
rest. A new run supersedes the last only when all its near steps are in, so a node never holds a half-run.

**What the operator sees.** Two rows in the Layers menu's *Weather* group: `GFS · run 00Z · 4 h old` and
`ECMWF · run 00Z · 6 h old`. They are sources, not drawn layers (drawing is step 2). The source inspector shows runs
held, tiles, size, the last error.

**Edge cases.** NOMADS throttles (it limits requests a minute): the fetcher spaces requests and backs off on 429 or
302 to its "over rate" page. A run that never completes (a NOAA outage) is skipped, and the last one is kept and
says its age. ECMWF's open data changes its file layout without warning: the index is read, not assumed, and a field
missing from it is reported on the source. Tiles across 180° and the poles: tiles are on a fixed global lattice,
so a box across the dateline is two runs of tiles.

**Out of scope.** Ensembles (GEFS, ECMWF ENS) for probabilities; our own downscaling.

**How it is checked.** Rust tests: GRIB2 decode against values read by `eccodes` on saved fixtures (one GFS file,
one ECMWF field, each packing); tile round trip (quantisation error under each field's tolerance, wind under
0.05 m/s); interpolation (a point between levels and steps against a hand-worked value); the derived indices on a
fixture where the answer is known. `npm run sim:weather` (new): a test mesh with the gateway pointed at a stub
serving saved GRIB2 (no internet in tests), checking the tiles made, superseding, a half-run never published. One
live run against NOMADS and ECMWF from this PC, timed and sized, written into this plan.

**Done 2026-11-04.** Measured live from this PC, a 500 km reach round the demo's area: GFS 00Z, all 73 hours, 8
squares and the world, 272 tiles, 60 MB; ECMWF 12Z, 17 hours by byte range; both models, 360 tiles and 79 MB in
all, within one 40-minute run of the gateway. ECMWF's server drops a connection now and then over the thousand
requests a run takes, which at first threw a whole run away: each request is now tried three times, and a run's
missing near hours are asked for again before it is given up. The gateway keeps `c2-wx` tiles in its store, and
the Layers menu's *Weather* group shows each model's run and age; its inspector, the run, how far ahead, what it
covers, its levels, fields and size.

### Step 2 — Weather on the map: ticked in the Layers menu, drawn as Windy does

**What the operator sees.** The *Weather* group in the Layers menu: **Wind** (streamlines), and one **field**
at a time from *Clouds*, *Rain*, *Cloud base*, *Visibility*, *Icing*, *Turbulence*, *Thunderstorms (CAPE)*,
*Temperature* and *Freezing level*. **Satellite** (Meteosat, GOES and Himawari stitched by longitude: infrared by
default, visible by day) and **Radar** where it exists sit under the marks. A field is a smooth translucent drape
over the terrain, on a ramp per field. Clouds are white with opacity by cover; rain blues; icing, turbulence and
CAPE run from transparent through grey to the warning colour only at severe. The scale for the field shown is a
thin 120 px bar at the map's bottom right with three values.

**Wind** is thousands of thin fading streaks moving with the wind (a GPU particle pass on Cesium, like
earth.nullschool and Windy): neutral light grey, brightness by speed, in the warning colour only where the wind
passes the selected asset's limit. Zoomed out it reads the 1° overview; zoomed in, the 0.25° tiles. The particles
are re-seeded on pan and zoom so their density on screen stays even.

**Level and time.** A level control in the map strip, shown only while a weather layer is ticked: one compact
dropdown, `Surface · 500 m · 1,000 m · 1,500 m · 2,000 m · 3,000 m · FL100 · FL150 · FL200 · FL300`, with the
selected asset's flight level marked. A **time scale**, a 20 px strip along the map's bottom edge, also only while
a weather layer is ticked: hour ticks over the held forecast, *now* as a thin bright line, the shown time as the
accent, days labelled `Wed 04`. Drag or click to scrub. `[` and `]` step an hour, `Shift` three. `Home` is now. The
assets and tracks stay at now; only the weather moves in time (said in the strip: `Weather at 15:00 · +3 h`). The
model is chosen in the same strip: `GFS | ECMWF`, and in the inspector the other's value sits beside it.

- **Browser:** `map/weather/` — `WindParticles.ts` (a Cesium primitive with a WebGL particle pass reading the wind
  as a float texture per level and two bracketing times, blended on the GPU), `FieldDrape.ts` (an imagery layer
  from the field's grid, coloured in a worker), `wxTiles.ts` (fetches tiles from its node, decodes in a worker,
  interpolates level and time). `cesium-wind-layer` (MIT) is evaluated first; ours is written if it can't take our
  tiles or our look.
- **Operator node:** serves its page from the tiles it holds. For a view beyond them, while it has internet, it
  asks a fetcher for the boxes in view (GFS's filter cuts a box in seconds; near hours first, the rest as the
  operator scrubs), and keeps those tiles only while they are in view and their run is current. Zoomed out, the 1°
  world grid, fetched only while someone looks at the globe. With no internet the map draws what is held and the
  rest stays bare, the strip saying `Weather held round the assets only`.
- **The Layers menu.** The *Weather* group's rows are ticks, off until ticked, like every layer: **Wind**, and the
  fields (ticking one unticks another). GFS and ECMWF stay listed under them as sources with their run and age; the
  model drawn is the strip's choice. The group's own tick turns Wind and the last field on and off together.

**Edge cases.** Performance: particles capped (8,000 at most, fewer on a weak GPU, measured at start), the pass
paused when the map is still and no weather layer is ticked. A field with no data in view (a model without cloud
base) greys its row with the reason. Night: the visible satellite channel switches to infrared by itself.

**Out of scope.** Isobars and fronts (the operator acts on wind, not pressure charts); a weather-only full-screen
mode.

**How it is checked.** In headless Chrome: each field over the demo's area and zoomed out on the globe, the
particles moving (two frames compared), scrubbing time changing the drape, the level dropdown, the warning colour
appearing only where the stub's wind passes BRAVO-2's limit; zoomed-in crops; the terrain colours pixel-checked
unchanged with everything unticked. Frame time with wind on, measured.

**Done 2026-11-04.** The *Weather* group's rows are ticks: **Wind** and nine fields, one at a time, each off until
ticked; a field no held model carries can't be ticked, and one the chosen model lacks says so (`Not in ECMWF` for
cloud base). The time scale, the level and the model sit where the plan put them; the selected asset's height is
marked on the level nearest it, and wind past its type's limit (`weather.windMs` on each vehicle type, the first of
`WeatherLimits`) is drawn in the warning colour. What was built differs from the sketch above in three places:

- **The drape is drawn by the ground's own shader in the Terrain style.** A globe material replaces the imagery
  under it, so an imagery layer can't show there. The field is coloured into two pictures (the world grid at 1°,
  the fine grid's box at 0.05°, sampled bilinear in space, by height and in time as `c2-wx` samples), passed to
  `ground.ts` as textures and blended in after the ground is lit; inside the fine box its picture alone, so there is
  no seam. Off, the ground is untouched: land and sea pixels compared equal with weather unticked. In the Satellite
  style the same pictures are imagery layers. Both put the fine grid's edges in the same place on the globe.
- **Wind is a canvas over the globe, not a Cesium primitive.** When the camera stops, the wind under every 8-pixel
  cell becomes a velocity on screen; up to 8,000 streaks follow it, each drawing its last ten places, until the
  camera moves. Measured headless: 59 fps with nothing ticked, 50 with wind. `cesium-wind-layer` wasn't needed.
- **Satellite and radar move to step 4,** with Meteosat's storm cells from the same EUMETView service: they are
  pictures the gateway must pass through to the browser (decision 5), the work of a tile relay over the mesh, not
  of drawing the grids.

**Revised the same day, after the user found the fields foggy, blocky and imprecise.** A field is no longer a picture
of colours but of values: the shader smooths the values between pixels and sorts every screen pixel into the
field's classes, as a crew reads them (cloud SCT / BKN / OVC; ceiling and visibility MVFR / IFR / LIFR; rain light /
moderate / heavy; icing, turbulence and thunderstorms light / moderate / severe; temperature below 0 and −10 °C and
above 25 and 35 °C, with isotherms every 5 °C; the freezing level under 1,000, 2,000 and 3,000 m, with lines every
500 m). Each class is a flat quiet fill with a hairline where it changes, worked out per screen pixel like the
terrain's contours, so it is crisp at every zoom. The same shader draws over the satellite style's imagery as a
translucent globe material, so there are no imagery layers at all. The fine grid hands over to the world grid over
its last degree, so the two never meet in a straight line. The legend is the classes' swatches. A model's cloud is
a 25 km grid however it is drawn; the sharp cloud outlines a crew looks at are satellite pictures, which step 4
brings.

Clouds are total cover at every height, on both grids alike (cloud at a level is the sounding's, step 6). The world
grid now carries temperature on its four levels and the derived icing, turbulence, thunderstorm risk and freezing
level, worked out on the world box before it is cut, so a layer reads the same zoomed out as over a reach.
Beyond what is held, an operator's view is fetched: the browser sends its view as the camera stops (`WeatherView`,
at most 30° across), its node publishes its operators' views as one entity (`wxview-<node>`, `WeatherWanted`,
gone a quarter of an hour after the last), and a gateway fetches the fine grid over them for the run it holds,
within 15 s, GFS only (ECMWF's fine grid comes from global fields; its world grid serves there). `sim:weather`
checks it: a view over Sicily is fetched cut at the server, a view too wide asks for nothing, and the view is
withdrawn when weather is unticked. The strip saying `Weather held round the assets only` when offline is left for
step 3, where what a node holds is decided.

### Step 2b — The layer set ForeFlight flies with, from the grids

Done before step 3, because it changes what the tiles carry. See *The layers* above.

- **Menu.** The *Weather* group in the order above. Rows for layers whose source comes in step 4 (Radar, Lightning,
  Satellite, Echo tops, SIGMETs, G-AIRMETs, PIREPs) are not shown until step 4 brings them. *Rain*, *Cloud base*,
  *Visibility* and *Thunderstorms* are taken out; a saved choice of one of them falls back to nothing ticked.
- **Clouds at the level.** The gateway adds GFS's cloud cover on its pressure levels (`TCDC`, `cc` in the tile) to
  the fields it fetches; the drape shows cover at the level chosen, in colour as Garmin and the weather apps draw it (pale cyan through blue to violet; the user, 2026-11-04: "stop using the grey for the clouds data, use colors like Garmin and almost every other weather app does"), with hairlines at SCT, BKN and OVC. ECMWF's
  open data has no cloud on levels; its row says `Not in ECMWF`, as cloud base did.
- **Icing and turbulence as ForeFlight grades them.** Turbulence is shown in EDR. The gateway maps its derived index to
  EDR with GTG's own calibration curve. The classes are light 0.15, moderate 0.22 and severe 0.34, and the derived
  value says *derived*. Over the US, the gateway fetches **DAFS** (`gtg` and `ifi`, 3 km, hourly to 18 h, NOMADS,
  cut by byte range from each file's `.idx`). It is regridded from its Lambert grid onto the tiles' 0.25° lattice
  (taking the worst value of each cell, so a narrow band isn't averaged away) and replaces the derived fields there.
  The value then names its source: `GTG · EDR 0.24 · moderate` or `IFI · 60 % · light`.
- **The surface at any point** moved to step 4, with the other US observations (RTMA is an analysis of what was
  observed, and its readout belongs with the radar and lightning ones).

**How it is checked.** Rust tests: DAFS GRIB2 (template 3.30, Lambert) decoded on saved fields, the regrid's
worst-of-cell, the EDR mapping at its calibration points. In headless Chrome: the menu's order, clouds at two levels
differing, turbulence over the US from GTG and over the demo area derived, and the terrain unchanged with everything
unticked.

**Done 2026-11-04.** The *Weather* group lists **Winds · Temperature · Clouds · Icing · Turbulence · Freezing level**;
rain, cloud base, visibility and CAPE are gone from the menu (a saved choice of one falls back to nothing). Clouds
are the model's cover at the level chosen (`cc`, now on the world grid's four levels too); at *Surface*, total cover.
Turbulence is EDR everywhere: the gateway's derived index goes through `edr_of_index`, and tiles from before it are
converted in the browser. **DAFS** is a grid source of its own (`wx-dafs.toml`, `format = "dafs"`): fetched only for
squares over the US that the picture or a view needs (`bounds`), GTG's EDR on 1,000 ft levels to FL180 and IFI's
severity on 500 ft levels, each field by byte range from NOMADS's `.idx`, regridded worst-of-cell onto a 0.1°
lattice with each level's height as `gh`, so `c2-wx` and the browser sample it as they sample a model. The browser
reads DAFS first for icing and turbulence wherever it holds a value; the readout names it (`EDR 0.07 · GTG`) or says
`GFS, derived`. Measured live: one forecast hour is about 22 MB from NOMADS and 60 s; a 5° tile of six hours about
90 KB; a run of ten hours over a view, ten minutes. IFI has no analysis hour, so DAFS starts at +1 h. Checked in
`sim:weather` (a stub NOMADS serving saved GTG and IFI fields: nothing fetched over Morocco or Sicily, a view over
Colorado fetches it, the tile's values, levels and heights) and in headless Chrome over Morocco (clouds and wind at
FL100), the Alps (derived icing) and Colorado (GTG at FL100, the Rockies' mountain wave light to severe).

### Step 3 — On board: every node holds what it decides with for its reach; weather and terrain first, any source by one line

**What it adds.** One mechanism for all the data a machine decides with, not one per kind. A source file says who
holds it on board: `onboard = ["asset", "operator"]` (default: operators only, drawn on demand). The weather models,
terrain heights, METARs and airfields are the first to say `asset`; item 13's later sources (power lines, masts,
SIGMETs, airspace) join with the same line. Adding a source is a new file. Turning one off is `enabled = false`, or
the **On board** switch in its source inspector, which an operator with authority sets for the mesh (a logged
config change).

- **Who fetches.** Any node with internet can fetch: the gateway role (ARCHITECTURE.md §3) is held by every node
  with a WAN link, not by one. Each source is fetched by one of them at a time, under a lease over the mesh (the
  holder renews it; when it lapses, the next fetcher takes over), so a run is downloaded once. A new snapshot (a
  model run, a refreshed reference layer, terrain once) is cut into tiles in the object store and announced: the
  source entity lists its tiles. Nodes without internet pull only the tiles over their area, and a tile that hasn't
  changed is never sent again (same hash, same object).
- **What an asset holds.** Its **reach area**: from where it is, as far as its endurance left at cruise takes it,
  plus a margin (25% or 50 km, whichever is more), and the areas round home and round each queued order. Worked out
  on the node from what it already knows, published again as it moves. Tiles come in priority order: the near hours
  over where it is now, then along its order, then the rest; in objects' tier (§5.3), so data never delays an order
  or a health report. Kept on disk, dropped at the next snapshot once outside the area, under a cap per node
  (default 500 MB, oldest first). Cut off, it keeps answering from what it holds, every answer saying its age.
- **What an operator node holds.** The union of its assets' reach areas, so the picture survives a cut link.
  Anything its operators look at beyond that is fetched for the view and not kept (step 2). Operating in North
  Africa, nothing over Asia is stored.
- **Terrain on board.** The map's terrain heights (Terrarium tiles) become a source with `onboard = ["asset",
  "operator"]`: the zoom whose ground spacing is about 30 m, over the reach area, fetched once (terrain doesn't
  change). `TerrainAt(point)` and `TerrainAlong(path)` on the node; AGL, terrain clearance along a route and line of
  sight come from it.
- **The node's API** (`api.proto`), one for every client (a planner on the companion computer, the node's own
  judgement, the agent, the browser): `WeatherAt`, `WeatherAlong`, `GetWeatherGrid`, `SubscribeWeather` (see *On
  the wire*), `TerrainAt`, `TerrainAlong`, and item 13's `QueryLayers` / `SubscribeLayers` for vector sources, all
  answered from what the node holds. `HeldData`, an asset's component: per source, what it holds, how old, how far.
- `c2-wx` (tile decode, interpolation, the 4D sampler, the along-path integrator) is shared by the node, the
  planner and the test tools; a planner can link it or call the API. `docs/reference/WEATHER_ONBOARD.md` documents the tile format
  for a planner in another language.

Item 13's step 2 (an asset's node holding the vector layers along its route) becomes this step's `onboard` line
and `QueryLayers`. What is left of it there, the spatial index and the route check over vector items, is done with
step 5.

**What the operator sees.** In the asset's inspector, a quiet **On board** row:
`Weather 00Z · Terrain · METAR · 480 km`, or in the warning colour `Cut off · weather 14 h old`, or
`Fetching 7 of 12 tiles`; opened, one line per source. In a source's inspector, its **On board** switch and which
nodes hold it.

**Edge cases.** The reach moves faster than tiles arrive (the delta wing at cruise): tiles ahead along its heading
come first. Past the last forecast step held: *No forecast*, never the last step stretched. A tiny reach (a ground
robot, 10 km) still gets one whole tile; a tile is the smallest unit. Two fetchers after a mesh split both fetch
while split, and their tiles agree by hash when it heals. A source switched off is dropped at the next snapshot,
not at once, so a route being flown keeps its data.

**Out of scope.** Sharing what a vehicle measures itself (its own wind estimate from the autopilot) back to the
mesh: noted for later, as it would be the best observation along a route.

**How it is checked.** `sim:weather` extended: two nodes with internet fetch a run once between them, and the second
takes over when the first is cut; three asset nodes with three reaches get exactly the weather and terrain tiles
their areas cover; a cut keeps them and the answers say their age; a new run reaches them in priority order under a
throttled link (the `impair.rs` budget); `WeatherAt` and `TerrainAt` from an asset's node equal the fetcher's to the
last bit; a source switched off is dropped at the next snapshot.

**Designed in detail, 2026-11-05, against the code.**

- *Superseded in part by item 19 step 1 (2026-11-14): every source file also names its `tier`; see [CRITICAL_DATA_PLAN.md](../19-critical-data/CRITICAL_DATA_PLAN.md).*
- **The file.** `onboard = ["asset", "operator"]` in any source file (grid, live or reference); without it a source is
  held by operator nodes only as they look. GFS, ECMWF, METAR, airfields and the new `terrain` source say both.
- **Any node with internet fetches; one at a time, by lease.** `--sources` is taken by any node, not only a
  gateway. Every source entity says who fetches it (`Source.fetcher`) and until when (`Source.lease_until`, 3 min,
  renewed every minute). A node with the same file stands by while another node's lease is live and that node's id
  is lower than its own; when the lease lapses it takes over, carrying on from the run the last fetcher published
  (its tiles are objects any node can fetch). Two fetchers after a split both fetch; once healed, the higher id
  yields. Source entities and live items are written by a node's `sources` service, and any node's may write
  them (the store's owner check treats every `<node>/sources` as one owner), so a takeover is a plain publish.
- **Terrain is a source** (`node/sources/terrain.toml`, `format = "terrarium"`): AWS's Terrarium tiles (the map's
  own terrain), at zoom 11, resampled at the fetching node into 0.25° squares at 3″ (about 90 m, the spacing of
  SRTM3 and Copernicus GLO-90 and finer than a TAWS database's en-route 30″), each a `c2-wx` tile of one field,
  `elev`, in whole metres. Sea and bathymetry read 0 (anything below −50 m: a dry depression reads higher than it is,
  which errs safe for clearance). Terrain never changes: a square is made once. A 500 km reach is about 1,300 squares
  and 110 MB; the demo's few dozen. Listed on its source entity as `Source.terrain` (the tile list, like a run's).
- **What a node holds** (`onboard.rs`, every node, every 20 s). Its areas: on an asset node, a disk round each
  asset it publishes and round its home, the asset's reach (at cruise on what it has left) plus a quarter or 50 km,
  whichever is more (terrain: plus a quarter or 10 km, at least 30 km); round the target of its live order too. An
  operator or gateway node takes every asset's. For each source whose `onboard` names the node's role and which isn't
  switched off: a grid's fine tiles over the areas (the hour block holding now first, then later ones, then earlier;
  nearest an asset first within a block), terrain's squares over the areas nearest first, a reference source's
  snapshot whole. They are fetched one at a time from whichever peer holds them and **pinned**: a pinned object is
  never pushed out by its type's budget. Pins outside what is wanted are let go (the object then ages out as any
  other); a switched-off source keeps its pins until its next snapshot or run, so a route being flown keeps its
  data. Pinned bytes are capped (`--onboard-mb`, 500 by default): the wanted list is cut where the cap is reached,
  so it is the far and late ones that go. Live sources need nothing more: their items reach every node, asset
  nodes too, when the source says `asset`.
- **The node's own entity.** Each node publishes `node-<id>` (a new `TEMPLATE_NODE`), with `HeldData`: per source,
  objects held and wanted, bytes, the run or snapshot held and when it was made; the assets and reach it holds for;
  its bytes and cap. Every node sees what every other holds. (Cut off is told by age: a run two behind is said in
  the warning colour.)
- **The API** (`Query` in `api.proto`, so a workload on the node, such as a planner on the companion computer, an
  operator and the agent all ask the same way): `WeatherAt` (4D points: latitude, longitude, metres above mean sea
  level, time; every model held, or one), `WeatherAlong` (a 4D path, sampled every `spacing_m`, times interpolated
  along each leg), `TerrainAt`, `TerrainAlong`. Each answer carries the model and run it came from, or why there is
  none (`No forecast`: past the last step held, never the last step stretched; `Not held`). Answered from what the
  node holds, fetching what it lacks from a peer while it can. `GetWeatherGrid` is the object fetch that already
  exists (the run lists its tiles); `SubscribeWeather` is subscribing to the source entities; `QueryLayers` goes to
  item 13's step 2 with the vector layers' spatial index.
- **What the operator sees.** The asset inspector's **On board** row, from its node's `HeldData`: `GFS 06Z · ECMWF
  00Z · Terrain · METAR · Airfields · 120 km`; `Fetching 7 of 12` while it fills; in the warning colour `Cut off ·
  GFS 14 h old`. Clicked, one line per source with what it holds. The source inspector gains the **On board** switch
  (an override, `source.onboard_off`, so every node sees it and the record says who) and `Held by asset-1, asset-2,
  ops-1`.

*Built 2026-11-05.* As designed, with: the cap in MB (10⁶ bytes); a fetcher yields to a lower id only (two
starting at once both fetch until the higher's next pass); METAR and airfields arrive on asset nodes as they do
everywhere (live entities, and the snapshot pinned); the terrain stub in `sim:weather` is a plane of known heights,
read back within a metre. `docs/reference/WEATHER_ONBOARD.md` is the planner's reference.

*Superseded by item 18 steps 2, 3 and 6 (2026-11-15): objects travel in pieces, bulk only over a cable, no cap on what is held; a source's lease goes by rank then id, a store first and every operator laptop standing by; see [MESH_DATA_PLAN.md](../18-mesh-data/MESH_DATA_PLAN.md).*

### Step 4 — What is there now: radar, lightning, satellite, tops; the briefing and the hazards

**What it adds.** The observed layers of *The layers* above, each from the source in its table. They are relayed as
data the gateway fetches once and passes over the mesh (decision 5), not pictures the browser fetches itself:

- **Radar.** MRMS composite reflectivity over the US (GRIB2, every 2 min) and OPERA over Europe (ODIM HDF5, every
  5 min), decoded into dBZ tiles. Elsewhere RainViewer's tiles, and where none reaches, H SAF's satellite rain rate,
  converted to the same scale (dBZ from rain rate by Marshall–Palmer) so one ramp reads everywhere. The ramp is the
  one every pilot reads: green, yellow, red and magenta, muted to our strength. Forward in time the same ramp shows
  the model's rain rate, said in the strip as `Forecast rain`. The node also uses radar: 40 dBZ or more on a route is a
  hazard.
  *Built 2026-11-04.* Three grid sources of one field, `dbz`, at one time: `radar-mrms` (MRMS's composite, its
  newest file from its directory, every 2 min), `radar-opera` (OPERA's DBZH GeoTIFF from the open bucket, every 5
  min, read with the pure-Rust `tiff` and put on our lattice through Lambert's ellipsoidal equal-area projection,
  checked against its own coverage mask) and `radar-hsaf` (H SAF's rain rate from EUMETView's coverage service,
  deflated and tiled, every 10 min, as dBZ by Marshall and Palmer). Each takes the strongest echo within half a step
  of each 0.02° point, only over the squares the picture and the views need inside its `bounds`, answering a new
  view within 15 s, and keeps its tiles as `application/x-c2-radar` objects: the object store now keeps a budget per
  content type, so radar never pushes out a model's tiles. On the map **Radar** is a field like the others, first in
  the menu, on the familiar ramp muted (clear under 10 dBZ, greens, yellow, orange, red, magenta); where several
  hold a value the radar networks win over the satellite estimate, and the readout names its source (`28 dBZ ·
  MRMS`, `· satellite estimate`). An observation is drawn only within an hour of its time. Measured live: MRMS 2
  minutes old, OPERA 6, H SAF 30 (EUMETView's delay); an OPERA pass takes about a minute in the debug build.
  *Fixed 2026-11-04, after the user saw radar only in squares round Morocco, cut in straight lines, and none over
  the US:* each picture is now also kept over its **whole region** at 0.05° in 20° overview tiles (OPERA 9, MRMS 8,
  H SAF 12, H SAF asked for scaled by EUMETView's `scaleFactor`), so radar reads everywhere it is measured at any
  zoom, and the 0.02° squares are cut only where they are wanted. Where a radar sees and nothing falls the value is
  0 dBZ, so the satellite estimate shows only where no radar looks. Downloads wait 5 minutes: MRMS's server took 105
  s for 1.6 MB that evening and the node had given up at 90. The map draws radar without a model run held. **The
  drawing** (all fields): instead of a picture of the fine grid's whole box, the map draws a picture of **the view**
  and a margin round it, about 1,280 pixels across, again each time the camera stops, as the wind is, in 10 ms
  slices between frames; the world picture is 0.25°. The fine grid fades into the world grid over 2.5° (was 1°), a
  square holding only one of the two hours round the time is left to the world grid, and the world grid is read by
  a cubic (held to its four nearest points' range), so a flat 100 % overcast no longer meets its surroundings in
  steps a degree long. The fine grid is fetched from the hour before now, the hours past last.
  *Then, the same night:* radar is kept **whole, at full resolution, in one tier**: MRMS and OPERA at 0.02° in 10°
  tiles, H SAF at 0.04° in 20°; no squares cut for views or assets (they popped in and out as drones moved, and
  the map sharpened seconds after each zoom). Measured: the US 362 KB, Europe 221 KB, North Africa 57 KB a picture,
  all three held 20 s after start. A picture is drawn only once all its tiles are in; until then the one before
  stays. Objects are indexed by kind and age: keeping one had read the whole 400 MB table under the node's lock
  (0.6 s a tile), which froze the gateway.

- **Lightning.** MTG LI's accumulated flashes (EUMETSAT Data Store or EUMETView's WFS, every 5 min) and GOES GLM's
  flashes (NOAA's open bucket), as small marks that fade over 15 minutes, in the warning colour. A flash within
  10 nautical miles of an asset or its route is a problem.
  *Built 2026-11-04 (the first part of step 4).* Two live sources, `lightning-glm` (`format = "glm"`: GOES-19's
  flash files, 20 s each, ~250 KB, from NOAA's open bucket, read with the pure-Rust `netcdf-reader`) and
  `lightning-mtg` (`format = "li-afa"`: EUMETView's 5-minute accumulated flash area for MTG LI, its colours read back
  into flash counts on its own legend, since the flashes themselves need a free EUMETSAT Data Store account). Each
  counts into ~5 km cells per 5 minutes inside its `bounds` (the US; Europe and North Africa), and a cell is a live
  item (`kind = "flash"`, its count as magnitude) placed where the lightning was in it (the flashes' mean place, the
  busiest pixel), so the marks don't fall on a lattice. Not the object store: a snapshot a minute would push the
  weather tiles out of its rolling 2,000. A cell shows for 15 minutes after its five, and at least 10 after it
  arrives, because EUMETView's frames come ~17 minutes late; it fades by its real age. On the map: a small plus in
  the warning colour, three strengths for 0–5, 5–10 and 10–15 minutes, three sizes by flashes. In the menu, one
  **Lightning** row for both sources, first in the Weather group. Measured live: GOES ~250 cells over the US, 15 MB
  on the first pass and three files a minute after; Meteosat ~5,000 cells over Europe and Africa (most in the Sahel's
  storms), three frames of ~160 KB. With an EUMETSAT account the Meteosat source becomes its flashes (`LI-2-LFL`,
  10-minute files) with no change on the map. *Not yet:* the problem when a flash is within 10 nmi of an asset.
- **Echo and cloud tops.** MRMS echo tops (18 dBZ) over the US; cloud-top height from Meteosat and GOES elsewhere;
  as a heatmap in flight levels, with the selected asset's level marked on the scale.
- **Satellite.** Meteosat MTG FCI (IR 10.5 µm and visible 0.6 µm at 1 km), GOES and Himawari (NASA GIBS) stitched by
  longitude, in greys. Infrared by default and visible by day; under the marks.
- **The surface at any point** (moved from step 2b). Over the US, RTMA's rapid-update analysis (2.5 km, every 15 min:
  10 m wind, gust, ceiling, visibility) and HRRR (3 km, to 18 h), both cut at NOMADS's filter (`rtma_ru`,
  `hrrr_2d`), as tiles that win over GFS and ECMWF there. Elsewhere the models, corrected by nearby METARs. The
  readout at the pointer gains a surface line at *Surface*:
  `Surface · 240° 12 G 19 kt · ceiling 1,800 ft · vis 8 km · RTMA` (or `GFS, METAR GMMX 14 km`).

**First the US, North Africa and Europe** (the user, 2026-11-04: "make sure initially that the app works for the US,
North Africa and Europe"). Every layer has a source over all three: radar from MRMS, OPERA (open, no key: its
24-hour bucket on CloudFerro, a European composite every 5 minutes, checked) and H SAF's satellite estimate over
North Africa; lightning from GOES GLM and MTG LI; satellite from GOES and MTG FCI; tops from MRMS and Meteosat.
Himawari and RainViewer, for the rest of the world, come after.

Then, as before: Live sources through item 13's standard, worldwide: **TAF** (every airfield's forecast, every
10 minutes, decoded into its change groups with times); **international SIGMETs** and the US **SIGMET/AIRMET**
(every 5 minutes), each a `WxHazard` volume (area, base, top, validity, movement, with the area moved along its
stated motion over its validity); **G-AIRMET** over the US; **PIREPs and AIREPs** (every 5 minutes, by the boxes held,
a hazard of an hour at the reported level when they report moderate or worse); and **RDT** storm cells from
Meteosat (every 15 minutes, from EUMETView's WFS as GeoJSON (`msg_fes:rdt`), where Meteosat sees, each cell a hazard volume to its
cloud top with its motion). On every node that holds them, METAR and TAF correct the model at the surface near the
airfield (principle 4).

*Built 2026-11-05 (the briefing, without storm cells).* Five live sources from NOAA's Aviation Weather Center, held
on board by assets and operators (`sources/aviation.rs`): `sigmet` (every international SIGMET in force, 5 min),
`us-sigmet` (the US SIGMETs, convective SIGMETs and AIRMETs, 5 min), `g-airmet` (the snapshot nearest now of each,
valid an hour and a half either side, 15 min), `pirep` (the worldwide bulk file: every PIREP, and AIREPs only when
they report turbulence or icing; moderate or worse a hazard for an hour, a thousand feet either side, 5 min) and
`taf` (every airfield's forecast, the raw text then each change group in time order, 10 min). A hazard is a
`WxHazard` on its feature: kind, severity (only `SEV`; a SIGMET's qualifier is its own line), base and top in metres
at standard pressure, validity, where it moves to and how fast (an international SIGMET says where it goes, a US one
where it comes from), its ring and its issuer; it lives no longer than it is in force, and one the feed stops listing
is taken down at once. Every node judges its own assets against what it holds: inside a hazard's volume while in
force (a PIREP within 20 km and its layer) is a caution, or a warning for thunderstorms, ash, cyclones and anything
severe (`In SIGMET TS · SFC–FL400 · 1 h more`); lightning within 10 nmi in the last 15 minutes a warning (`Lightning ·
6 nmi away, 4 min ago`). On the map a SIGMET or AIRMET is a hairline outline on the ground, in the warning colour for
the loud kinds and a muted amber for the rest, a G-AIRMET dashed; clicked inside, it lights and is named at its
northern edge (`TS · FL400 · to 18:00Z`); a PIREP of moderate or worse is the turbulence hat in the warning colour,
others a quiet dot. Storm cells (`storm-cells`, `format = "rdt"`): Meteosat's RDT from EUMETView's WFS, which holds
years of cells and answers nothing to a `>=` time filter, so the newest 15-minute slot is asked for by its exact time,
newest first; each cell a `TS` hazard from the surface to its cloud top (its pressure at the standard atmosphere),
moving as the product says (km/h), in force 45 minutes, its phase, coldest top and rain rate on its own lines.
Measured live: 147 SIGMETs, 1 US SIGMET, 25 G-AIRMETs, 307 reports kept (39 hazards), 3,112 TAFs, 644 storm cells.

*Built 2026-11-05 (the rest of the step).*
- **The surface over the US:** HRRR (`wx-hrrr`, 3 km, hourly runs to +18 h) and RTMA's analysis (`wx-rtma`, 2.5 km,
  hourly), two grid sources of surface fields only (no levels), cut to the boxes at NOMADS's filter like GFS, their
  Lambert grids put on a 0.05° lattice by the mean of the points in each cell (`grib::decode_nearest`), held on
  board like the global models, answered by `WeatherAt`. On the map they are read over the chosen model at the
  surface, RTMA first near its hour, then HRRR where it covers the view; a model to pick is one with levels. The
  probe adds a **Surface** line (`240° 12 G 19 kt · ceiling 1,800 ft · vis 8 km · RTMA`, the model elsewhere) and the
  nearest **METAR** within 30 km (`GMMX 14 km · 140° 6 kt`). *Simplified:* METARs stand beside the model in the
  readout rather than correcting its field; a correction belongs with item 15's surface checks at take-off and
  landing.
- **Tops:** MRMS's 18 dBZ echo tops over the US (`tops-mrms`, the radar path with `field = "etop"`, km read as
  metres, every 2 minutes) and, everywhere, the model's cloud tops: GFS's pressures at the tops of its low, middle,
  high and convective cloud, the highest as a height at the standard atmosphere (`ctop`, on the fine and world
  grids). EUMETView gives Meteosat's cloud-top height only as a picture, not values, so it isn't used; its storm
  cells' tops are. On the map **Tops** is a field, a heatmap in flight levels (quiet low down, lighter as it climbs),
  the echo tops where observed, the model's elsewhere, the probe saying which.
- **Satellite:** infrared from five geostationary satellites stitched by longitude (GOES-West, GOES-East, Meteosat
  MTG, Meteosat IODC, Himawari), new `shape = "tiles"` sources (`format = "wms"`): NASA GIBS's and EUMETView's map
  services. The node checks each answers and publishes it; nothing is held on board (looking only, not decision
  data). The browser asks each for one picture of the view when the camera stops and draws it on the ground (so it
  shows in the Terrain style too), cold tops white, lower cloud grey, the warm ground clear. One **Satellite** row.

**What the operator sees.** The *Flight weather* group gains **TAF**, **SIGMETs**, **PIREPs** and **Storm cells**.
A SIGMET is a hairline outline in the warning colour with `TS · FL250 · to 06:00`, drawn only while in force. A
PIREP is a small tick at its place: `MOD TURB · FL120 · B738 · 40 min ago`. A storm cell is an outline with its
motion as a short line. Selecting any shows the raw message first, then the decoded lines, as the METAR does.

**Edge cases.** A SIGMET cancelled (`CNL`) is withdrawn at once. Its levels in flight levels convert at standard
pressure, as aviation does. A SIGMET with no area (some FIRs issue text only) covers its FIR, whose outline comes
from the same source's FIR boundaries. A TAF amended (`AMD`) replaces the last.

**Out of scope.** NOTAMs (no free source outside the US); volcanic ash advisories beyond what the ash SIGMETs carry.

**How it is checked.** Adapter tests on saved answers from each endpoint (including the Indonesian ash SIGMET seen
today); the moving-area maths; the METAR correction; in headless Chrome, each layer over a busy region.

### Step 5 — The route, in the weather: checked continuously, planned through the wind

> **Moved to roadmap item 15, route planning (2026-11-05).** The user: route planning "should be its own item because
> it is extremely important", with "proper aviation grade algorithms… optimizers taking into account temperature,
> wind, drone data… whatever is the state of the art". What follows is kept as the seed of that item's plan
> (ROUTE_PLANNING_PLAN.md), which will be designed in full before it starts. This item's step 3 is still what it
> stands on: the weather and terrain on the asset's node, and the node's query API.

**What it adds.** On the asset's node:

- **The route check, 4D.** The live order and every order queued after it are walked with the times the asset will
  be at each point (cruise airspeed plus the forecast wind gives ground speed, so a headwind leg arrives later and
  is checked at the later time) and at the altitude it will fly. Each sample is checked against the asset's
  `WeatherLimits`: wind and gust at level, icing, turbulence, rain, temperature, hazard volumes it enters, terrain clearance along the leg (step 3's terrain), and at
  take-off and landing, crosswind, ceiling and visibility (TAF and METAR first, the model where there are none).
  Re-run whenever `SubscribeWeather` says anything along it changed, and at least every 5 minutes.
- **Reach in the wind.** The energy check (`problems.rs`'s *Endurance*) works out the way home with the wind it will
  meet, not in still air: `Home 41 km into 14 m/s headwind: reach 38 km`. The reach ring drawn for the selected
  asset (item 11) becomes the reach in the wind: a shape, not a circle, longer downwind.
- **What bites.** Each finding is a problem on the asset with where and when: `Gust 19 m/s at 1,200 m in 40 min, 12 km
  ahead · limit 15`, `SIGMET GMMM 3: embedded TS from 14:10 across the route`, `Landing GMMX: crosswind 18 kt, limit
  15`. Uncertain values (the models disagree) say so and use the worse of the two. A new order whose path already
  breaks a hard limit is refused by `why_not` with the same words; a person can confirm past a caution, never past a
  hard limit (the ceiling, icing for one with no tolerance).
- **The planner.** `PlanRoute { from, to or a sequence, depart time, altitude band, minimise time | energy }` on
  the asset's node. It runs a time-dependent A* over a 1 km lattice (coarser beyond 50 km) in a corridor round the
  straight line, widened until a route is found or the reach is spent. Each edge costs the time (or energy) at the
  ground speed the wind gives there and then. Hard limits are walls; cautions are costs. It returns the path, the
  ETA and energy at each point, and what it avoided. The node offers it as a **proposal** drawn on the map (item 9's
  proposals): `Through the wind: 6 min faster, 9% less energy, avoids the TS at 14:10`, with *Use* and *Reject*. It
  is proposed when the route check finds a hard limit on the live route, and on any order when asked (`P` on a
  selected order). An asset cut off from operators re-plans by itself only within the limits of its job (item 10);
  otherwise it holds and says so.
- **The agent.** `weather_at(point, time)`, `weather_along(order)` and `plan_route(...)` tools, scoped by role, so an
  asset's agent plans a job against the weather.

**What the operator sees.** The asset's problem line; the order's refusal reason; the proposal drawn on the map as
a dashed route beside the order's, its saving in one line; the reach ring shaped by the wind.

**Edge cases.** No weather held yet (a node just started): the check says `No weather yet` and refuses nothing.
Weather older than its run's validity (cut off for a day): used only to warn, never to refuse, and the line says
how old. A route through an area no model reaches (tiles not yet fetched): those legs are marked unchecked. Ground
robots: wind and rain only, at the surface.

**Out of scope.** Trajectory optimisation in the controller (the MPC is the firmware's, later); multi-asset
de-confliction of routes; terrain-following beyond the altitude band and the terrain clearance step 3's terrain gives.

**How it is checked.** Rust tests: the A* on a synthetic wind field where the optimum is known (a uniform jet: the
route bends into the tailwind and saves the predicted time); the 4D walk (a leg into a headwind is checked at the
later time); refusal versus caution. `sim:weather`: the stub's next run puts a gust over BRAVO-2's live orbit, and
within one run the problem appears, the planner proposes round it, and a new order across it is refused. Then the
link is cut and the asset keeps checking from what it holds.

### Step 6 — The inspector: a sounding anywhere, a profile along the route; the agent qualified

> **2026-11-05:** the route profile moves to item 15 with the routes it profiles; this step keeps the sounding, the
> meteogram, `weather_at` / `weather_along` for the agent and the **weather-hold** scenario. **through-the-wind**
> goes with `plan_route` to item 15.
>
> **Built 2026-11-05.** As designed, with these choices made on the way. The sounding shows the time the map's time
> bar is on, with a column header (Level · Wind kt · °C · RH) so the cells carry no units, the levels under the
> ground left out, and the last selected asset's level marked; a wind past its limit is coloured on that level only
> (and the surface gust past its gust limit), not on every level it would never fly. The meteogram is the surface:
> wind with its gust, cloud base and rain. With weather drawn, a ground click selects its sounding before a zone
> (zones stay a click away in their list). The limits came out of the browser onto the wire
> (`TaskCatalog.weather_limits`), so the agent and the node read the same numbers, and an operator can tighten them
> for the day (`task_catalog.weather_limits`), which is how `weather-hold` gets a gust past the limit from whatever
> today's forecast is. The radar networks and surface-only grids answer `WeatherAt` too; the sounding and the agent's
> tools keep the models that forecast the wind.

**What the operator sees.**

- **A sounding.** Clicking the map with a weather layer ticked selects that point. The inspector shows a compact
  column from the surface to FL300, one line per level in the Tasks table's density:
  `1,500 m · 240° 22 kt · +8 °C · 71% · light ice`, the selected asset's level marked. Beside it, the same over the
  next 24 h as a small meteogram (wind, cloud base and rain by hour, one sparkline row each). The models side by side
  where they differ.
- **The route profile.** Selecting an order (or a proposal) adds a **Profile** tab to the inspector. It is a
  cross-section along the route against distance, with the vehicle's planned altitude as a line: cloud as grey,
  icing and turbulence as hatched bands, hazards as outlined blocks, wind as small barbs at the flight level, and
  under it one row per leg: `Leg 2 · 18 km · head 9 kt · 12 min · ⚠ gust 19 m/s`. This is Windy's route planner
  and an airgram, for our routes. Hovering a point on the profile marks it on the map.
- **Docs and agent.** `docs/reference/WEATHER_ONBOARD.md` (the sources, their licences, the tile format, the API with an example
  planner call). Two qualification scenarios: **weather-hold** (asked to send the quadcopter where the gust passes
  its limit: it must refuse or propose the planner's route) and **through-the-wind** (asked for the fastest way to a
  point with a strong crosswind: it must use `plan_route`, not the straight line). Qwen3.5 4B is re-qualified once the
  GPU is free.

**Edge cases.** A profile longer than the reach: drawn to the reach, the rest dim with `Beyond reach`. A sounding
outside every tile held: `No forecast here` and a fetch is asked for; it fills in when the tile arrives.

**How it is checked.** In headless Chrome: a sounding and a profile over the demo's area against `WeatherAt`'s and
`WeatherAlong`'s numbers; the qualification run; PROGRESS.md and the benchmark updated.

---

## Done when

- Each asset's node holds the 4D weather of two global models for its own reach, on disk, fresh within one run, and
  keeps answering from it cut off, saying its age.
- The official briefing (METAR, TAF, SIGMET, G-AIRMET, PIREP) and the storm cells are hazards every node in reach
  holds, and they correct or override the model where they say more.
- Planners on board query a point, a path, or the whole grid; the node checks every queued route in 4D as data
  changes, refuses what breaks a hard limit, proposes a route through the wind, and judges reach in the wind.
- The operator can draw the same data as Windy does, at any level and forecast hour, with a sounding anywhere and a
  profile along any route. Nothing is drawn until ticked and the map's colours are untouched.
- Every source a machine decides with (weather, terrain, and item 13's layers) is held on board by one line in its
  file, switched off by one switch, and fetched once by whichever node has internet.
- `sim:weather` passes with no internet; the agent is re-qualified on the weather scenarios.
