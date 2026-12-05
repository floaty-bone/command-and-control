# General: log

Work outside the roadmap items (mostly the map and the demo) and things to know when working on the code.
The status at a glance is in [PROGRESS.md](../../PROGRESS.md).

## Things to know

- **Map clicks need rendered terrain.** In the automation tab, clicks before the terrain has drawn land on nothing
  (`globe.pick` has no tiles) and are ignored. Wait for the relief before clicking.
- **CSS load order:** component stylesheets load before `ui.css`, so a component rule that overrides a shared
  primitive (`.dot`, `.segmented .btn`) needs a doubled class to win. Hit twice so far (Classify, alert dots).
- **Browser testing caveat:** the automation tab runs in the background, where Chrome pauses rendering. The map
  takes 30–60 s to appear and early clicks are dropped. Probably not the app; unconfirmed by hand.
- **Cesium gotcha:** a particular comment line inside the globe material's GLSL made Cesium silently drop the
  material (ground drawn in the plain base colour, no error). Keep GLSL comments short, and check the ground colour
  after any shader edit.

## Done, oldest first

- **Fixed: `npm run build` failed** on six type errors: `disableDepthTestDistance` on polylines in `MapView.tsx`.
  Cesium's polylines have no such option and never read it, so it is removed; nothing on screen changes.
- **Fixed: ground clicks landing in the wrong place while terrain refines.** `globe.pick` hits the tiles last
  *rendered*, while everything is placed with `globe.getHeight` on the most detailed tiles *loaded*; mid-refinement
  they disagreed by hundreds of metres, which on an oblique ray moved a click far up-range (seen as a circle draft
  drawing away from its centre). Every ground pick now goes through `map/groundPick.ts`, which refines the hit
  along the ray against the same ground surface everything is placed on.
- **Performance pass (zoom on busy areas):** zone outlines are capped at ~300 samples and updated in place; the zone
  draft is cached between changes; AO is switched off and the tile error relaxed while the camera moves (back after
  250 ms still); an asset's sensor ring/cone is skipped once it is larger than two screens; orbit rings and search legs
  re-sample terrain only when tiles settle. Checked by type check and lint only, not profiled in the browser.
- **Fixed: freezes while zooming and drawing zones (profiled).** The real cost was `globe.getHeight`: a ray-cast
  against a tile's ~33k-triangle mesh, 5–26 ms a call until Cesium has indexed the tile, called in bulk by zone
  outlines, the zone draft (every mouse move), tracks, search legs, and by Cesium itself every frame and inside the
  render pass. All ground heights now come from the decoded heightmaps (`TerrariumTerrainProvider.heightAt`, bilinear,
  well under a microsecond, matches Cesium's own `interpolateHeight`), and `globe.getHeight` / `scene.updateHeight`
  are routed to it. Measured on a forced-GPU-sync bench: zooming 47 → ~8–19 ms/frame avg; each draft mouse move
  152 → 24 ms (max 460 → 44); sim tick ~9 ms; no mesh picks left in the render pass.
- **Fixed: "An error occurred while rendering … This object was destroyed" after clicking a zone.** The
  motion-time quality switch turned the AO stage off and on. Disabling a Cesium post-process stage destroys the
  texture built from its noise-canvas uniform; re-enabling only queues a replacement for the next frame, so a
  disable within that frame (a fly-to starting as the 250 ms settle timer fires) destroyed it twice. AO now drops to
  zero steps while moving (no samples, no occlusion) and is never disabled. Reproduced and verified in the browser.
- **Map look: crisp over realistic.** The Dark style is replaced by **Terrain** (the default): no imagery, the
  ground drawn by the globe's shader (`map/ground.ts`) in one grey with flat-shaded facets and per-pixel contours
  (50 m / 250 m), so nothing loads blurry. Names, roads and built-up areas come from OpenFreeMap vector tiles
  (`map/features.ts`) and are drawn as geometry and text, never as tiles: roads draped on the ground, built-up areas
  as a faint clamped fill, names in the interface's own font (cities and towns, a village per ~4 km up close, the
  highest peak per ~15 km). AO, FXAA, supersampling, atmosphere and haze are gone; labels are sized in device pixels
  with no distance scaling; sensor rings are 1 px lines. Satellite stays as a
  toggle. The saved style key moved to `map-style-v2`, so everyone starts on Terrain once.
- **Ground detail loads wherever the camera goes.** Names, roads and built-up areas used to be read once for a
  fixed box (Marrakech to the fleet), so nowhere else had any. They are now read around the point the camera looks
  at, in tiers (`FEATURE_TIERS` in MapView): city and town names (z8, under 400 km), main roads and built-up areas
  (z11, under 250 km), villages, peaks and tertiary roads (z12, under 60 km), and **building outlines** (z14, under
  8 km; 1 px lines, one batched geometry per tile). Each vector tile is its own chunk of labels and primitives; the
  least recently needed are dropped. Checked in the browser at Essaouira, Casablanca and Tarfaya.
- **Fixed: false islands along the coast, and Essaouira drawn as sea.** The sea's lighter grey is the 0 m contour
  flooding flat ground, and the coast came from elevation alone: noise offshore read as land, and low towns
  (Essaouira's streets read 0–1 m) as sea. The terrain decoder now takes the coastline from the OpenStreetMap ocean
  polygons in the same vector tiles: ocean is exactly 0 m, land is kept at least 1 m from 0. Heights are no longer
  clamped at 0, so land below sea level (Sebkha Tah, −63 m, checked) stays land. Sea and land colours unchanged.
  Cost: one extra vector tile per low-lying terrain tile (cached by the tile service worker).
- **Fixed: sea-coloured holes in low coastal towns (Essaouira).** Only flat ground at 0 m is drawn as sea, and land
  within a few metres of sea level is lifted to 1 m. Colours unchanged.
- **Denser cities.** Streets (`minor`) and service roads now load with the building tier (under 10 km), in quieter
  greys than the tertiary roads. Buildings come from Overture's PMTiles archive (OpenStreetMap plus Microsoft's
  machine-detected footprints, 2× OSM's count in eastern Casablanca); the release is read from Overture's STAC
  catalog at startup because each release is deleted after ~60 days, with OpenFreeMap's buildings as the fallback.
  The finest tier now loads first, so streets and buildings arrive before the coarse names.
- **Smaller, crisper map text.** Labels are rasterised at 4× device density and drawn at 1/4
  (`TEXT_SCALE` in MapView), independently of the 2× buffer supersample — oversampling past the
  buffer's own density is what keeps thin stems on texel boundaries. Weight went 300 → 400 (a Light
  stem at 8 px is sub-pixel and greys out) and every size dropped a point: city 9, town 8,
  village/peak 7, asset/track tags 8, halo 1 px.
- **Lit marks on the map (2026-11-03).** Assets and tracks are no longer solid fills with a black keyline: one
  shader (`MarkerOverlay.ts`, `GLYPH_FRAGMENT`) draws each as a distance field, a thin lit outline with a whiter
  core, a tight glow in its colour, a faint tint inside and a soft shade under it, the glow and shade both gone
  within 3.5 px of the line (a longer tail fogged the map where marks crowd, zoomed out); the heading tick is part of the
  same field. An asset is a ring with a bright centre, a track its frame with no centre. The map's disposition
  colours (`DISPOSITION_COLOR`) are light luminous tints; the panels keep theirs. The selected asset's field of
  view is near clear inside and brightens to its rim, the 3D bodies are tinted glass without outlines, the trail
  is a thin glowing line, and orders are a pale blue (`OBJECTIVE_COLOR`). Selection brackets and name tag, zones
  and the ground are unchanged. The overlay renders at twice the screen's pixels, as the globe does, and its lines
  (sensor rim, rings, ellipses, bearings) are three.js screen-space lines 1.1 px wide (`LineSegments2`) rather than
  GL lines, which are one hardware pixel and stair-stepped at 1x. Selecting anything (asset, track, zone, team,
  signal, point) no longer flies the camera to it; it moves only for Reset or framing an agent's proposal.
- **A smaller, spread-out demo (2026-11-03).** Six assets instead of nine (ECHO-5, INDIA-9 and CHARLIE-3 are gone)
  and three seen contacts instead of five (the neutral person and the animal are gone; the two heard-only
  emitters stay). The rest start about a kilometre or more apart across AO rather than within one: ALPHA-1 now
  starts on AO's eastern edge and flies west through NO-GO, taking over the keep-out Warning CHARLIE-3 raised
  (`sim:smoke` waits for ALPHA-1's), and the schema round trip orders GOLF-7 where it ordered CHARLIE-3. Seeded
  zones are unchanged. `check:schema` failed on `home` and `movingRuntimeS` until item 12 step 4.
- **Selection on every mark (2026-11-03).** A selected located signal or point of interest gets the same brackets
  and name tag as an asset or track (`MarkerOverlay.updateTags`). The brackets are smaller (20 px square, 4 px arms)
  and 1 px thick, snapped to a whole pixel as the tag is, so they are as sharp as it rather than smeared across two.
- **Map settings (2026-11-03).** A gear in the map strip, between the basemap and zoom, opens a small panel
  (`MapSettings.tsx`): the map's brightness, 50–150%, at its darkest (50%) by default (click the value or double-click the slider to go back to it), and which
  of the terrain style's layers are drawn: place names, peaks, roads, rivers, built-up areas, buildings and contour
  lines. Everything applies at once and is remembered in the browser (`useMapDisplay`); "Reset to default" puts it
  back, and the gear stays lit while anything differs. The layers are the terrain style's own, so they are
  disabled on satellite; brightness scales the satellite imagery there. Rivers are new: the tile worker reads
  OpenMapTiles' `waterway` lines (rivers and canals from zoom 11, streams from 12, tunnels left out) and they are
  draped like roads in a cool grey a shade apart from the roads' (`WATER_STYLE`); off by default, so the map looks
  as it did. Each tile's roads and rivers are their own primitives so each can be hidden. The ground's distance
  fade is now in multiples of the camera's height above the ground (`eyeM`, set every frame) rather than fixed
  kilometres, so zooming out no longer darkens the whole map: at the operating view it is the 25–200 km it was
  tuned at.
- **Selecting an asset, without the wait (2026-11-10).** A click took up to several seconds to show anything,
  measured with the operator's own saved layout (contours on, Video unfolded). The click itself: WebRTC's one-off
  start-up (1.2–1.4 s, the page's first camera) is paid while the page loads; the label shaders Cesium compiled on the
  first selection (labels show only for the selection) are compiled at start-up by a clear label drawn for five
  frames; the time formatters build one `Intl.DateTimeFormat` each instead of one per call (167 ms a render of the
  Activity list). Click to paint is now 136–272 ms on the dev server (56–240 ms built). The panel: the node answered
  its questions one after another (asked together, 15 s; a 15 ms one took 300–800 ms while a reach ran), so the
  reach now views only the entities it reads (`Store::matching`: 15,000 entities, nearly all map features, were
  copied under the state lock up to three times a reach), weather tiles are shared rather than copied
  (`c2_wx::Tiles` holds `Arc<Tile>`), a tile is decoded off the runtime's threads, and a reach that can't be worked
  out is refused before it queues. The browser no longer waits out the last asset's reach before asking for the new
  one's, and Diverts and Performance are there at the click, folded, with a fading *Working out…* until the node
  answers (Diverts had appeared 2–7.5 s later, from nowhere). Checked in headless Chrome with the user's layout
  (`sim/probe-select.ts` times the node's answers). The node side takes effect when the nodes restart.
- **2026-11-14 · Architecture docs in one folder.** `docs/architecture/` for a new engineer: a README (reading
  order; as built against intended; how the pages are kept), ARCHITECTURE.md moved there (filename kept, so code
  comments citing `ARCHITECTURE.md §N` still find it; every link to it fixed), a new DATA_SOURCES.md (the tiers,
  editions, ageing, data without the internet, where the code is), and the two diagram pages' HTML in `diagrams/`,
  so they are versioned with the code and published from there. `node/sources/README.md`: how to add a source.
  Checked: every relative link in docs/ resolves (272); both diagrams render from the files in headless Chrome.

## Status notes to 2026-11-16

The running status kept at the top of [PROGRESS.md](../../PROGRESS.md) until 2026-12-05, moved here unchanged
(its relative links now resolve from this folder).

**Now:** Roadmap item 15, route planning, is done (2026-11-11): all 17 steps of [ROUTE_PLANNING_PLAN.md](../15-route-planning/ROUTE_PLANNING_PLAN.md), through the agent choosing compromises (Qwen3.5 4B: Look in both roles) and the flight controller's monitors. Still off for path-planning development: `weather_constraints` and `fuel_limits` (and the simulator's `FUEL_LIMITS`), to be switched back on. **Item 16, fleet coordination, planned (2026-11-11):** [FLEET_PLAN.md](../16-fleet/FLEET_PLAN.md), six steps designed, the user's choices taken; survey in [FLEET_SURVEY.md](../16-fleet/FLEET_SURVEY.md). Next: step 1 (bids; weather and fuel limits back on). **MINCO refinement added to the planner (2026-11-12):** [MINCO_PLAN.md](../15-route-planning/MINCO_PLAN.md). **Item 17, terrain (GLO-30), done (2026-11-13):** the planner and the map read Copernicus GLO-30 from a store node, every zoom of the map from the page's node, so with the internet cut the held region (Morocco) plans and draws as before; `npm run check:terrain` checks they read one terrain. Committed with the uncommitted item 16 and long-route work its files were mixed with. **Item 19, critical data, done (2026-11-14):** every source in a tier with its limit; terrain signed as an edition by a node with the data right, checked by every node it reaches and wherever it is held, a bad copy fetched again; the next edition loaded ahead and switched in when whole; events kept to their end, old data said; each asset's data by tier at a glance; data carried on a file and loaded with no internet (`--no-internet`, `c2-node data export/import`). Weather stays off in the planner meanwhile. **Data strategy and item 18 planned (2026-11-14):** [DATA_STRATEGY.md](../18-mesh-data/DATA_STRATEGY.md) (every layer, static to perishable, its whole life); two safety fixes first (a missing GLO-30 tile was read as sea; sources other than terrain were taken unsigned); [MESH_DATA_PLAN.md](../18-mesh-data/MESH_DATA_PLAN.md) seven steps, the order gate first (warns, the operator confirms), bulk never over a radio, then no centre (a group cut off from every store keeps operating: stores fetch first, standby laptops fetch weather when no store is heard, editions named by their upstream run so split halves merge), role builds last. **Step 1 done:** an order whose asset doesn't hold its terrain along the route asks the operator to confirm (Give anyway), says "Data short" until loaded; a Data column on the Assets table; storage caps removed (the user). **Step 2 done:** objects travel in 64 KiB pieces at the lowest priority, resumable, each timed by the link; the On board line says how fast and how long; over a slow link a new terrain edition no longer lets go every square held. **Step 3 done (2026-11-15):** links have a class (`#radio` on an endpoint, cable by default, the live one read from Zenoh); bulk only between two nodes on a cable, a budget for the rest, commands never behind data; On board says `waits for cable`; the edition held whole stays in force on a slow link. **Step 4 done (2026-11-15):** each node says its disk, power, internet and the terrain sheets it holds whole (the link popover, click a node); the nearest holder is asked first (an asset's node last, direct, not slow), the loading line says from whom; a bug since step 2 fixed (every holder read as `*`). Found: a group cut off between two terrain revisions stays on the older (ISSUES.md, step 6). **Step 5 done (2026-11-15):** each node counts the whole copies of critical data the nodes it hears hold of what it holds for (the source's inspector: `Copies  2 · ops-c, store-c`); fewer than `--copies` (2) raises a Caution alert on the source; `--store` has any node hold every square of each critical edition. The checks keep their meshes on D: (`target/tmp`), not C:. **Item 18 done (2026-11-15), steps 6 and 7:** no centre: a store fetches first, every operator laptop stands by for the perishable sources and fetches while no store is heard (`standby, no store heard since`, or `cut off from newer data since` with no fetcher), one version's editions from every maker read as one union so a cut group's data merges on heal, different bytes for one square raised; a drone's build (`--features edge`, no fetchers or bridges, a third smaller), the demo's asset nodes on it. `c2-core` as a crate went to Later. **Item 20, the planner in its own process, done (2026-11-15):** every route search runs in a `c2-node planner` process the node supervises (killed past its deadline, held to 4 GB, restarted), so a search that runs out of memory or crashes never takes the node down; fixed 2026-11-16, long routes no longer run it out of memory (one copy of what a corridor's searches share; its limit half the machine's memory), and the terrain squares read only as the plan needs them, a capped few held at once. Next: item 16 step 1 (bids; weather and fuel limits back on).
