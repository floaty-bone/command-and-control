# Geodesy: heights and distances as navigation software has them

**Done 2026-11-09** (`6ba42a2`, `eb1b799`, `cea4d91`, `31a0b10`, `cc0dcc3`); as built, with measurements, in
[PROGRESS.md](../../PROGRESS.md).

*Planned 2026-11-09, at the user's request after the Atlantic order (5,719 km). Part of roadmap item 15, route
planning; it comes before step 4.3c.*

The planner already works on a sphere: a corridor's frame lies along the great circle from A to B, each join is
measured by its great-circle distance and true course, and a threat's view is cut by a 4/3 Earth. The map drew legs as
chords and the simulator flew flat bearings; both now follow great circles (`5dc917a`, `00c2be0`). What is left
between this and the geodesy of a flight management system, in order of how much it matters:

1. **Heights mix two datums.** `Position.alt_hae_m` is height above the WGS-84 ellipsoid (`common.proto`: "convert
   from mean sea level before publishing"); `Point4.alt_m`, every route point, is above mean sea level. Nothing
   converts between them. The simulator publishes its sea-level altitude as HAE, and the node reads HAE as sea level
   in the planner (`plans.rs:155`), the route check (`checks.rs:137`), the direct line (`route.rs:190`), diverts,
   the performance model and its fit, the problem line and the agent's weather. The two mistakes cancel in the
   simulator; with a real GPS every terrain clearance is off by the geoid's height there, −106 to +85 m.
2. **A sphere, not the ellipsoid.** Distances are up to 0.5% off (about 25 km over the Atlantic order), courses by a
   fraction of a degree. A flight management system measures on WGS-84 (ICAO Annex 15).
3. **Shapes are measured on the frame's flat sheet.** A zone's distance and the terrain clearance radius are taken in
   (s, d), where along-track metres shrink by the cosine of the cross-track angle: under 0.1% within 250 km of the
   line, 1.2% at 1,000 km.
4. **The simulator's tick is flat** and breaks at the poles and across the antimeridian.

## Decisions

- **The geoid is EGM96 at 15′**, GeographicLib's distribution (`egm96-15.pgm`, 1440 × 721, 2 MB): the model GPS
  receivers report height above sea level by, and the datum of the SRTM terrain. Bilinear: 4 cm RMS, 1.15 m at
  worst (GeographicLib's figures). One file, read by the node (embedded at build) and by the browser and simulator,
  so the two can never disagree; a test holds them to each other.
- **Inside, heights are above sea level; on the wire, a position's is HAE.** The node converts a `Position` the
  moment it reads it for flight (`geoid::msl_of`) and never publishes a sea-level height as one. The browser and
  simulator keep sea level inside (the map's terrain is sea level) and convert in `proto/convert.ts`. Route points
  stay sea level, as `Point4` says.
- **Distances and courses on WGS-84 by Karney's algorithm** (`geographiclib-rs`, `geographiclib-geodesic`): exact to
  nanometres anywhere, antipodes and poles included. Joins and ticks, a few kilometres at most, use the local radii of
  curvature (meridian and prime vertical at the middle latitude), as cheap as the haversine, so the search costs what
  it did. *As built: within 0.5 mm of Karney to 2.5 km and 4 mm to 5 km, the limit past which (or past 80°) Karney's
  is used; the course is the one halfway along, the leg's own for the wind.*
- **The frame stays a spherical parameterisation.** (s, d) only name points; every metre that matters (a join, a
  leg, fuel, wind) is measured between their true latitudes and longitudes on the ellipsoid. Shapes measured in the
  sheet are corrected by its local scale (step 6).
- **Magnetic variation is out of scope.** Everything inside is true; an operator's display may add it later.

## Steps

### Step 1 — The geoid, one grid for every part

- `geodesy/egm96-15.pgm` at the repository's root, with its `.aux.xml` and `.wld` and a README: source URL, the
  NGA model it samples, the licence (public domain model; GeographicLib's file, MIT), the format (P5, 16-bit big
  endian, N = −108 + 0.003·v, origin 90°N 0°E, lon east, lat south, 15′ step, the 0° column not repeated).
- `c2_route::geoid`: the grid `include_bytes!`, parsed once (`OnceLock`); `undulation(lat, lon)` bilinear, longitude
  wrapped, latitude clamped; `msl(lat, lon, hae)` and `hae(lat, lon, msl)`.
- `frontend/src/data/geoid.ts`: the same, the grid fetched once (`/geoid/egm96-15.pgm`, served from `geodesy/` by a
  Vite alias, read from disk in the simulator); `undulation`, `msl`, `hae`; `ready()` awaited before the app and the
  simulator start.
- Tests: GeographicLib's published points (`GeoidEval` with egm96-15: 16°46′33″N 3°00′34″W 28.7068 m, and its
  documented others), the poles, the antimeridian on both sides, a cell's corners exactly. A check prints both sides
  on 1,000 random points and fails past 1 mm.

### Step 2 — Heights at the node's edges

- Every read of a position for flight goes through `geoid::msl_of(&Position)`: the planner's start (`route_basis`),
  the route check's start (`ahead_of`), the direct line (from and to), diverts, `perf` and `fits` (the atmosphere is
  sea level), `problems` (against terrain and hazards), and the agent's `weather_at` and `weather_along`.
- Pass-throughs stay HAE: CoT (`hae`), the Lattice bridge, history, the flight controller (local, from home, whose
  height is HAE too: `--mcu-home` says so in the docs).
- `common.proto` says both datums in one place; `Point4`'s comment names EGM96.
- Tests: an asset at HAE h where N = 45 m plans from h − 45 (the planner's request, the check's first point, the
  direct line's first point); a position published HAE comes back the same through CoT and the Lattice bridge.

### Step 3 — Heights at the browser's and the simulator's edges

- `proto/convert.ts`: an asset's and a track's `alt` (sea level inside) is published as `hae(lat, lon, alt)` and read
  as `msl(...)`; trails in `nodeClient` the same.
- The simulator's own positions (`sim/flown.ts`, `sim/check.ts`, `sim/qualify.ts`) through the same functions.
- The map is unchanged: its terrain is sea level and so is everything drawn on it.
- Checks: `check:schema` round-trips a position at sea level through HAE to 1 mm; `check:route`, `check:picture`,
  `sim:route` as before (on the side mesh, ports 7170/7171/5180, while the user's stack runs).

### Step 4 — The node on WGS-84

- `geo.rs` keeps its API: `distance_m`, `bearing_deg` and `destination` become Karney's (inverse, direct);
  `short_leg(a, b) -> (metres, course)` by the local radii, for legs under 5 km and 80°, tested against Karney.
- The frame keeps its own spherical length and maths (`Frame::length` the sphere's), so B is still at (length, 0).
- The search's joins and ramps (`search/mod.rs:730, 840`), the heuristic's backward lengths and bins, the route
  check's legs and samples, reach, diverts, options and profile all measure on the ellipsoid; joins by `short_leg`.
- The viewshed's rays (`mask.rs`): sampled along a geodesic line per ray (one direct problem per ray, then cheap
  positions along it), the 4/3 sphere kept for refraction, now of the local radius.
- Bench: the thirteen live orders and the 892 km scene by `replay`: costs move by under 0.5% (the Earth's own
  difference), search and compile times within 5%. `c2-route`, `c2-node` pass; the tests that hold a figure from the
  sphere get the ellipsoid's.

### Step 5 — The browser and the simulator on WGS-84

- `data/geo.ts`: `metresBetween`, `bearingTo` by Karney (`geographiclib-geodesic`); `alongGreatCircle` becomes
  `alongGeodesic`, points along the geodesic line; `advance` by the direct problem, so a tick is right at the poles
  and across the antimeridian (longitude wrapped).
- The map's drawn legs, rings and zone outlines that are generated from a centre and radius use the same.
- Checks: distances and courses against GeographicLib's test set (a dozen of its published inverse problems); an
  asset flown over the pole and across 180° arrives; `check:*` and `sim:route`.

### Step 6 — Shapes measured on the Earth

- `compile::Vol::dist` and its outline tests: the sheet's along-track scale at a volume's centre, cos(d₀/R), applied
  to the point and the outline, so a zone's distance is right to second order across it, however far off the line.
- The terrain clearance's max filter: its radius in cells along track divided by the same scale at each row.
- A test: zones and a circle 1,000 km off a 5,000 km line; the compile's distances against Karney's within 0.05%;
  the clearance radius within one cell.
- Verified end to end: an order across the Atlantic on the stack, its route drawn on the map and in the mesh
  viewer's globe, the asset flown by the simulator; PROGRESS and this plan updated.
