# Terrain: Copernicus GLO-30, held in the mesh

*Planned 2026-11-13. Roadmap item 17.* Background: [TERRAIN_DATA_SURVEY.md](TERRAIN_DATA_SURVEY.md)
(GLO-30 is the best free surface model, rank 5) and the two entries in [FUTURE.md](../../FUTURE.md) (paid terrain one
day; terrain stored in the mesh).

## Where we are

Two copies of the same terrain, fetched apart:

- **On board** (`node/sources/terrain.toml`, `weather/terrain.rs`): the source's fetcher node (lease, today gw-1)
  reads Mapzen's Terrarium PNGs at zoom 11 and resamples them into 0.25° squares at 3″ (~90 m), `c2-wx` tiles of one
  field `elev`, whole metres above sea level. It makes them for every asset's reach; every node pins the squares over
  its own assets' reach (`onboard.rs`). The planner's terrain floor (`compile/terrain.rs`, 90 m cells), masking, the
  route check, `TerrainAt`/`TerrainAlong` and diverts all read them.
- **On the map** (`map/basemap.ts`, `TerrariumTerrainProvider`, `tileWorker.ts`): the browser fetches Terrarium PNGs
  from AWS itself, zoom 0–15, and places everything on the ground from them (`heightAt`).

Mapzen in Morocco is SRTM (2000, ~90 m, LE90 5.6–9 m): rank 10 in the survey.

## What this item does

1. **GLO-30 replaces Mapzen** for everything that decides: the planner, the checks, masking, queries.
2. **A store node holds GLO-30 itself.** A node started with `--terrain-store <dir>` keeps the raw 1° tiles on disk:
   a held region (Morocco; Morocco and Algeria at first) downloaded once in full, anywhere else downloaded the first time it's needed
   and kept under a cap. This is the first, small form of "server-type nodes" from FUTURE.md: only nodes started with
   the flag hold the store; every other node gets squares from the mesh, as today. Until store nodes are designed
   properly, the store reaches AWS for what it doesn't hold (the "temporary API pull").
3. **The map draws the terrain the planner uses.** The browser takes terrain tiles from its node, made from the same
   squares; Mapzen stays only for the zoomed-out globe (below zoom 9) and wherever the mesh holds nothing.

Out of scope: paid data, obstacles and wires, a real design for store nodes (which hold what, finding the nearest,
replication between stores), the simulator's own ground (it takes no terrain from the map), bathymetry.

## Facts this rests on (checked 2026-11-12/13)

- `s3://copernicus-dem-30m`, public, no key: 26,450 tiles, 589 GB of heights worldwide. A tile is one 1° square,
  `Copernicus_DSM_COG_10_N31_00_W008_00_DEM/…_DEM.tif`: Float32, DEFLATE, floating-point predictor (3), 1024 × 1024
  internal tiles, 3600 × 3600 pixels up to 50° (narrower further north: 2400 at 55°N). The High Atlas tile N31 W008 is
  40.6 MB, a flat one (N33 W009) 10.1 MB.
- No file exists for an all-sea square: absent means sea, height 0. Heights are above the **EGM2008** geoid; ours are
  above **EGM96** (GEODESY_PLAN). Around Morocco the two differ by about a metre, a few metres in the mountains.
- The node already depends on `tiff 0.11` (radar) and `png`; the browser already decodes Terrarium.

## Decisions

**Rule (the user, 2026-11-13): GLO-30 as it is, as accurate as possible, and fast.** The data is never edited:
nothing added to it or taken from it, no margins, no smoothing, no rounding, no resampling. Its uncertainty is kept
as GLO-30 gives it, per post, as data beside the heights, and is not applied to them. The one transformation is the
datum change below, which changes what the numbers are measured from, not the ground they describe. Precision
matters most on the node, where the planner reads this terrain, and the planner must stay fast: speed comes from how
the planner reads the data (exact indexes over it), never from coarser data.

- **Every post, every value, exactly.** Squares stay 0.25° (one format for every reader) at GLO-30's own 1″ posts
  (901 × 901), and the heights are GLO-30's Float32 values bit for bit after the datum change: no resampling, no
  rounding. `c2-wx` quantises to whole metres today (`elev` precision 1.0, i16); terrain gets a lossless Float32
  field (byte planes split, then zstd), so a square is ~2–3× the bytes of a quantised one (measured in step 2).
  *Removes:* up to 0.5 m of rounding on every post, and Mapzen's resampling.
- **The datum changed exactly where it matters.** What the planner needs is the clearance, aircraft height minus
  terrain height, both above the ellipsoid. The aircraft's sea-level height is made from its GPS height with our
  EGM96 grid, and the terrain's from GLO-30 with that same grid, so EGM96's own grid error (up to 1.15 m) cancels in
  the clearance. What doesn't cancel is EGM2008's, turning GLO-30 into ellipsoid heights: for that the store node
  uses GeographicLib's finest grid, `egm2008-1.pgm` (1′, 467 MB, on the store node only, not in git, checksum kept)
  with its cubic interpolation, whose stated error step 1 records. The browser keeps its 2 MB EGM96 grid.
  *Removes:* a coarse EGM2008 grid's interpolation error.
- **Sea level and the sea as GLO-30 has them.** No clamping: land below sea level keeps its height, and only a
  missing tile (no file on AWS) reads as sea 0. *Removes:* today's "below −50 m is sea" rule.
  *Superseded 2026-11-14 (fix in this item's LOG):* sea is decided by GLO-30's and GLO-90's tile lists, never by a
  missing file; a land tile GLO-30 withholds reads as no data.
- **GLO-30's uncertainty kept, unapplied.** Every GLO-30 tile comes with a height error map (HEM, per post) and a
  fill mask (posts GLO-30 filled from other data). Squares hold both exactly, as fields `elev_err` and `filled`
  beside `elev`, so every region keeps its own uncertainty. Nothing folds them into a height: the planner plans on
  `elev` alone. They are answered by `TerrainAt`/`TerrainAlong` and shown where the operator looks at the ground
  (the point inspector's height line: `2,914 m ±3.1`).
- **The planner reads the posts themselves, at their own spacing** (cells of 30 m, 90 m today). A cell's height is
  the highest post in or on it, read from the posts (a new `Ground::highest_in(box)`), never from values
  interpolated between them, which could fall beside a peak. *Removes:* 90 m cells that close narrow valleys, and
  samples that can miss a summit.
- **Fast by exact indexes, not by coarser data.** Each square carries, next to its posts, a pyramid of block maxima
  (the highest post in each 2×2, 4×4 … block), computed from the posts and exact. `highest_in` over a wide box reads
  a few pyramid entries instead of thousands of posts, and empty blocks are skipped as now. The raster's cell limit
  (`MAX_CELLS`, 16 M) is raised to fit; past it, a coarser cell is still the highest post in it, read from the
  pyramid, and the route's report says the cell size used. Plan time on the saved orders is measured before and
  after, and a slowdown is worked on in the planner, not by thinning the terrain.
- **Line of sight and queries at 1″.** Masking rays step at the posts; `TerrainAlong` defaults to 30 m.
- **Map tiles come from the node** at `/terrain/{z}/{x}/{y}.png`, zoom 9–14, made from the squares: zoom 14 tiles
  have a sample every ~16 m, more than one for each 30 m post, so the map holds every post. The map draws the
  values unchanged too: today the browser lifts low land near the coast and flattens the sea to 0 m so the ground
  shader can tell them apart; for node tiles the sea comes from the coastline mask passed beside the heights, and the
  heights are left alone (step 4).

## Steps

| Step | What | Status | Commit |
| ---- | ---- | ------ | ------ |
| 1 | GLO-30 read and converted; the store on disk | ✅ | |
| 2 | Squares made from GLO-30 at 1″; every reader on them | ✅ | |
| 3 | The held region downloaded in full; the store shown | ✅ | |
| 4 | Map tiles from the node | ✅ | |
| 5 | The map's terrain with no internet: every zoom from the node, GLO-30 overviews, the sea from its water mask; one terrain checked | ✅ | |

### Step 1 — GLO-30 read and converted; the store on disk

**c2-route `dem` module** (library, no I/O): `Glo30Tile::decode(bytes) -> heights` with `tiff`, checked: Float32,
predictor 3, pixel-is-point georeference read from the tags, any width (tiles past 50°N). If `tiff 0.11` can't undo
predictor 3, the predictor is undone by hand after a raw decode (byte-plane de-interleave plus horizontal sum: about
30 lines, tested on a real tile). The same reader takes the tile's auxiliary files: the height error map (HEM,
Float32) and the fill mask (which posts GLO-30 filled from other data); their exact names in the bucket are read from
a listing of one tile's folder here.

`geoid2008`: GeographicLib's `egm2008-1.pgm` (1′, 467 MB) read from disk by the store node (`--egm2008 <file>`;
fetched once by a script with its checksum, not committed), cubic interpolation as GeographicLib does it, checked
against GeographicLib's own test values; its stated interpolation error goes into PROGRESS.md.
`glo30_to_msl(lat, lon, h) = h + N_2008(lat, lon) − N_96(lat, lon)`, N_96 from the grid every node and the browser
already use, so the clearance an aircraft computes against this terrain equals the ellipsoid clearance (see
Decisions).

**c2-node `terrain/store.rs`**: `--terrain-store <dir>` (off by default). The tile and its auxiliary files kept as
on AWS (`<dir>/glo30/N31_00_W008_00/…`), written through `.part` files and renamed, so a cut-off download never
leaves a bad file. `get(lat0, lon0)`: held → read from disk; else fetched (whole files, timeout 120 s, up to 64 MB
each), kept, then read; an absent tile on AWS (404) is remembered as sea (`<dir>/glo30/sea.txt`), so it isn't asked
again. Decoded tiles kept in memory: the last 4 (a 1° tile's heights and errors are 104 MB as f32). Downloads one at
a time.

**Cap:** `--terrain-store-gb` (default 50). Tiles in a held region never go; others go least recently used past the
cap.

**Checked:** unit tests (a synthetic predictor-3 TIFF; geoid2008 against GeographicLib's published values; the sea
list). Every post of the real N31 W008 tile read by our decoder equals GDAL's reading of it (`gdal_translate` to raw,
compared value for value; GDAL from OSGeo4W or a pip wheel, used only for this check). `cargo run -p c2-node --example
glo30_at -- 31.0597 -7.9156` prints Toubkal summit, its HEM and fill flag, beside Mapzen's.

### Step 2 — Squares made from GLO-30 at 1″; every reader on them

**The source file** `terrain.toml` becomes:

```toml
id = "terrain"
name = "Terrain heights"
group = "Terrain"
shape = "grid"
format = "glo30"
url = "https://copernicus-dem-30m.s3.amazonaws.com/{name}/{name}.tif"
spacing_arcsec = 1.0
max_tiles = 20000
licence = "<the Copernicus DEM licence's required notice, copied word for word in this step>"
attribution = "Terrain: Copernicus DEM GLO-30"
onboard = ["asset", "operator"]
held = [{ name = "Morocco", south = 27.0, north = 36.0, west = -14.0, east = -1.0 }]
```

*Superseded by item 19 step 1 (2026-11-14): the file also needs `tier = "static"`, as every source file now names its tier; see [CRITICAL_DATA_PLAN.md](../19-critical-data/CRITICAL_DATA_PLAN.md).*


`format = "terrarium"` still parses (tests, the stub in `sim/weather.ts`, a node without a store). A `glo30` source is
fetched only by a node with a store: the lease is taken only by such a node, so gw-1 in `npm run dev` gets
`--terrain-store node/terrain-store` (gitignored).

**Squares** are copied post for post from the store's 1° tiles (a square lies inside one tile: 0.25° divides 1°; its
shared edge row comes from the neighbouring tile). If GLO-30's posts turn out not to sit on whole arc seconds (read
from the tags in step 1), the squares are laid on GLO-30's own posts instead of being resampled: `Tile` already takes
any origin. Five fields, as GLO-30 publishes them: `elev` (m above sea level, EGM96, unrounded), `elev_err` (HEM, m)
and the editing, filling and water body masks `edm`, `flm`, `wbm` (GLO-30's codes, not reduced to a flag).

**Lossless tiles (`c2-wx` format v3):** a field may be `exact`, stored as its Float32 values, byte planes split and
zstd-compressed, decoded bit for bit. Weather fields stay quantised as now; v2 tiles still decode. A unit test round-
trips a real square and compares every bit. Square sizes are measured here and written into reference/WEATHER_ONBOARD.md.

**On board:** squares this size are many times today's. `--onboard-mb` default goes from 500 to 4,000 and
`onboard.rs`' decoded cache (`CACHE_BYTES`) from 768 MB to 3 GB; the demo's reach (assets near Marrakesh, 250 km) is
measured against both and the numbers set from it. No squares are dropped for size inside an asset's reach: if the
cap can't hold the reach, the node says so as a problem rather than holding less.

**Readers:**
- `compile/terrain.rs`: cells of 30 m (`TERRAIN_CELL_M` from `TerrainSet.spacing_deg`), each the highest post in or
  touching it, via `Ground::highest_in(box)` over the block-maxima pyramid (posts read directly, never samples).
  `MAX_CELLS` raised to fit a 250 km reach at 30 m; past it, a cell is still the highest post in it, and the route's
  report says the cell size used.
- `mask.rs` (viewshed) steps rays at the posts; `TerrainAt`/`TerrainAlong` answer from the posts, bilinear between
  them, and also say `elevation_err_m` (the largest of the posts read) and the nearest post's `edit_code`, `fill_code`
  and `water_code` (new fields on `TerrainSample`); `TerrainAlong` defaults to 30 m.
- **No fallback to Mapzen anywhere that decides.** Where no GLO-30 square is held, the ground is "not held", as
  today, and the planner and checks treat it as they do now.

**Checked:** `npm run bench:route` on the dumped orders: routes and plan times before and after, reported in full
(the floor reads nine times the cells; the pyramid is there to win that back). The routes are expected to change
(closer to the ground in valleys); each changed route is looked at against the terrain. `sim:route`, `sim:check`,
`sim:mask`, `sim:reach` pass. The terrarium stub source still works.

*Superseded by item 18 step 2 (2026-11-14): squares no longer come from a peer whole within 5 s, but in pieces, resumable, each timed by the link; see [MESH_DATA_PLAN.md](../18-mesh-data/MESH_DATA_PLAN.md).*

### Step 3 — The held region downloaded in full; the store shown

The store node downloads every tile of each `held` region once, in the background, nearest the assets first, one at
a time, resumed after a restart from what's on disk. Morocco and Algeria's box (19–37°N, 17.5°W–12°E) is 540 squares
of 1°, of which 462 have land (measured: GLO-30's tile list); a stored tile with its five layers is 67–94 MB, so about 41 GB.
To cut the download the user narrowed it to Morocco north of 27.67°N (2026-11-13): 27–36°N, 14°W–1°W, 117 tiles of
which 84 have land, about 7 GB.

**The source entity says it** (`TerrainSet` gains `store`: per held region name, tiles held / wanted, bytes; and the
store's total and cap). The Sources inspector's existing source row shows, for the terrain source, one more line in
its detail: `Morocco and Algeria  312 / 351 tiles · 5.1 GB` and `Elsewhere  14 tiles · 0.3 GB of 50 GB`. No new panel.

**Squares for the whole region** are not made in advance: squares are made where assets reach (as now) and where
operators look (step 4), from the store, in under a second each, with no internet.

**Checked:** a test with a stub server: a held region of four tiles is fetched in full, a restart resumes, a
`.part` file left by a kill is discarded. On this PC: the real download runs once (time and size into PROGRESS.md).

### Step 4 — Map tiles from the node

**Node:** `GET /terrain/{z}/{x}/{y}.png` (zoom 9–14; 404 outside), the same Terrarium encoding the browser decodes now
(steps of 1/256 m), 256 × 256, made from the squares under the tile (a zoom-9 tile spans ~0.7°, up to 16 squares;
zoom 14, one or two).
Squares come from what the node holds, else from the mesh (`node.object`), and are kept in a small cache.

When a square doesn't exist yet, the node asks for it: it keeps the squares its tiles asked for in the last
15 minutes (at most 400) and publishes them as `terrainview-<node>` (`Entity.terrain_wanted`), as `wxview-<node>`
does for weather; the store node makes them first, before reach squares, and breaks off a batch of reach squares when
a map asks. The tile answers 503 meanwhile. *As built:* Cesium never asks again for a failed terrain tile (it
upsamples the parent for good), so the browser's provider waits itself: a 503 is asked again every 2 s for up to a
minute; after that, or on 404 or the node unreachable, the tile is drawn from Mapzen, and every 30 s the provider asks
the node for one of those; once the node gives it, every Mapzen tile in the node's zooms is dropped and the globe
loads its tiles again. Made tiles are kept by the browser (`Cache-Control: max-age` a day; the URL carries the
dataset, `?v=glo30`, so a new dataset is a new URL).

**Browser:** `basemap.ts`' terrain gains `node: { from: 9, to: 14 }`: `TerrariumTerrainProvider` takes the node's
tiles at those zooms, Mapzen's below 9 and where the node answers 404 (no data and no store reachable). The
coastline masking in `tileWorker.ts` is kept for drawing (it only moves heights within a few metres of sea level, on
the screen, never on the node). `maxLevel` becomes 14; `heightAt` reads the same tiles.

**Locked colours:** land and sea pixels compared with the previous commit at the usual views (memory: map colours
locked), and zoomed-in crops of the Atlas and Essaouira's coast looked at in headless Chrome.

**Checked:** a zoom-14 tile over Toubkal decodes to the square's posts (within the encoding's 1/256 m); the map's
`heightAt` at 20 inland points against the node's ground (*as built:* equal only at the mesh's samples, every
~16 m at zoom 14; between them the mesh is read linearly where the posts are, so a few metres on steep ground; see
PROGRESS); with the store node down the map still draws (Mapzen), and comes back to GLO-30 when it returns.

### Step 5 — The map's terrain with no internet

*Added 2026-11-13, the user's rule:* the internet can be cut, and only a node beside a server reaches outside; every
other node and every browser is served from the mesh. After step 4 the browser still reached outside for terrain in
three ways: Mapzen below zoom 9, Mapzen where the node has no tile, and OpenFreeMap's coastline, without which a tile
near the sea fails outright. This step ends all three. With the internet cut, the map over the held region draws
exactly as with it.

- **Every zoom from the node.** `/terrain/{z}/{x}/{y}.png` answers zoom 0–14; the browser asks nothing else for
  terrain.
- **Overviews from GLO-30 over the held region (zoom 0–8).** The store makes them from the tiles on its disk once a
  1° tile is held, each pixel the mean of the posts under it (the honest way to draw ground smaller: taking every
  n-th post shimmers, taking the highest exaggerates), and keeps them (tens of MB for Morocco). For the screen only:
  nothing that decides reads a map tile, and the planner keeps the posts as published.
- **Outside the held region: the backdrop kept by the store.** Mapzen's tiles at zoom 0–8 are fetched by the store,
  never the browser, the first time a node asks for one while the internet is up, and kept (Mapzen's world to zoom 6
  is about 5,500 tiles, a few hundred MB). Zoom 9–14 outside the region stays GLO-30 squares, fetched by the store as
  today. With the internet cut and nothing kept there, the node answers flat ground at sea level and says so in the
  answer, so the browser draws something and asks again later.
- **The sea from GLO-30's water mask, on the node.** Posts GLO-30 marks as ocean (`wbm` 1) are drawn at exactly 0 m
  and land within a metre of 0 lifted to 1 m, the job the browser's coastline did (only on the map: the squares keep
  the heights). The browser's coastline masking goes. Locked colours: land and sea compared with step 4's views
  (Essaouira, the Atlas, Toubkal), zoomed in.
- **One terrain, checked.** `check:terrain`: TerrainAt, the planner's floor, the masking ray and the map's `heightAt`
  read the same ground at 100 seeded points in the Atlas (the map within its mesh, as step 4 measured).
- Mapzen is left only as the store's backdrop source outside the held region and in the Terrarium parser's tests. The
  terrain source says GLO-30's licence and attribution; the map's credit says "Terrain: Copernicus DEM GLO-30".
- Docs: reference/WEATHER_ONBOARD.md's source table and spacing, TERRAIN_DATA_SURVEY.md's "where we stand", the store
  in ARCHITECTURE.md (store nodes, what's held, the temporary pull), FUTURE.md's mesh entry updated.
- **Checked with the internet cut** (the store's outside fetches refused, as the browser's): the three views draw
  the same; a view outside everything held draws flat and comes back when the internet does.
- The demo re-run in the user's `npm run dev`.

The rest of the map (names, roads, buildings, imagery) still comes from the internet in the browser: not terrain, so
not this item; recorded in ISSUES.md as the basemap held in the mesh.

*As built (2026-11-13):*

- **Overviews** (`weather/overview.rs`). Each held 1° tile's share of the zoom-8 pixels it touches is worked out once
  (per pixel: the sum of its posts' heights above sea level, how many, how many GLO-30 marks as ocean; posts with no
  height left out) and kept beside the tiles (`glo30/overview8/<tile>.bin`, 117 for Morocco, 7 s a tile in a debug
  build). A pixel at zoom z < 8 is exactly 4^(8−z) zoom-8 pixels, so every zoom is a sum of shares, exact. The store
  makes the tiles over its held regions (about 120) and any a map asks for, as Terrarium PNG objects of their own
  type (`application/x-c2-terrain-map`), and lists them in the terrain source (`TerrainSet.map_tiles`, with
  `map_version`: tiles made another way are made again). A known-sea tile's height above sea level is the two geoids'
  difference at each pixel's middle, not at each post (millimetres; it is drawn at 0 m anyway).
- **Pixels the held tiles don't cover** take Mapzen's tile (`backdrop` in `terrain.toml`), fetched by the store and
  kept on its disk for good (`glo30/backdrop/z/x/y.png`); with neither, flat at 0 m and the tile listed incomplete.
  The node serves an incomplete tile with `x-terrain: partial` and `no-store`. The store comes back to every incomplete
  tile every 2 minutes (a node serving one doesn't ask for it again); once a backdrop fetch fails in a round, it
  doesn't wait on the rest.
- **Not as planned:** the node doesn't answer flat ground for zoom 9–14 where it has nothing; the tile fails, and
  Cesium draws its parent stretched (the zoomed-out tile, which has Mapzen's backdrop), until the node gives it. A
  first try drew a failed tile flat at sea level: over Spain and the Haouz plain, land waiting on its squares was drawn
  as sea for a minute.
- **The sea** at zoom 9–14: a pixel whose nearest post GLO-30 codes as ocean (`wbm` 1) is 0 m, land between −5 m and
  1 m is drawn at 1 m (the browser's old rule, now on the node); at zoom 0–8 a pixel most of whose posts are ocean is
  0 m; Mapzen's backdrop, which has no water mask, is sea at or below 0 m. The browser's coastline masking is gone
  (`tileWorker.ts`): it asks nothing but its node for terrain. The browser's URL became `?v=glo30-2`, so no tile with
  the old sea is drawn from its cache.
- **`npm run check:terrain`**: `examples/terrain_check.rs` (on squares made from the store, at 100 seeded points
  over the High Atlas, TerrainAt's and masking's `ground_msl` equal `Square::ground`; the planner floor's 30 m cell
  is its highest post by brute force, never under the ground), then `sim/terrainCheck.ts` (on a node of its own, or
  `C2_TERRAIN_PORT`): zoom 0–14 over the Atlas served whole; a zoom-14 pixel is TerrainAt there within 0.002 m; the
  map's `heightAt` is TerrainAt within its mesh, median 0.09 m, worst 2.87 m.
- **With the internet cut** (the test store's AWS and backdrop addresses pointed at a closed port): Morocco from
  1,800 km and Essaouira identical to the pixel to the connected run, the Atlas identical but for the roads (draped
  as they arrive); the page asked outside only OpenFreeMap's names. Northern Japan (never held nor asked for) drew
  coarse, from the zoomed-out tiles the store had made while connected, and flat beyond; with the internet back the
  same page drew it in full within four minutes, with no reload. A first try, over Norway, didn't come back: the store
  went back only to tiles a map was asking for (a node serving a partial tile doesn't ask again), and the page asked
  the node about one tile at random each time; now the store goes back to every partial tile and the page asks about
  all of them, a few at once.
- **Seen, not fixed** (ISSUES.md): thin dark slivers along tile edges over flat sea at mid zooms, where tiles at
  different levels meet.

## Choices for the user

1. **Held region**: the box 19–37°N, 17.5°W–12°E (Morocco, Western Sahara, Algeria, and the edges of their
   neighbours: simplest), or the countries' outlines only (fewer tiles, a border file to keep)? *Recommended: the box.*
2. **Store cap** outside the held region: 50 GB? *Recommended: 50 GB* (602 GB free on D:).
3. **On the map only, below zoom 9 and where nothing is held**: Mapzen keeps drawing the globe, or flat ground?
   Nothing that decides ever reads it. *Recommended: Mapzen.*

Settled by the user (2026-11-13), no longer choices: GLO-30 unedited (no margins, rounding or resampling), its
uncertainty kept per post and not applied, 1″ squares everywhere on board, the finest EGM2008 grid on the store node.
"Get to work" (2026-11-13): the recommendations above are taken.
