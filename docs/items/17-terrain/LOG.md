# Item 17 — Terrain: Copernicus GLO-30: log

What was built for this item and how it was checked; fixes and findings under Notes, oldest first. The status at a
glance is in [PROGRESS.md](../../PROGRESS.md), the design in the plan beside this file.

Mapzen's SRTM-era terrain (rank 10 in [TERRAIN_DATA_SURVEY.md](TERRAIN_DATA_SURVEY.md)) gives way to
Copernicus GLO-30 (rank 5, the best free one) for everything that decides and for the map, which takes its terrain
from its node so it shows what the planner uses. A node started with `--terrain-store` keeps the raw tiles: Morocco
and Algeria in full, elsewhere fetched from AWS when first needed. GLO-30 is never edited (the user, 2026-11-13):
every 1″ post unrounded, no margins, its error map kept per post beside the heights, the planner on the posts
themselves and fast through exact indexes. Plan: [TERRAIN_PLAN.md](TERRAIN_PLAN.md); recommendations taken.

| Step | What | Status | Commit |
| ---- | ---- | ------ | ------ |
| 1 | GLO-30 read and converted; the store on disk | ✅ | |
| 2 | Squares made from GLO-30 at 1″; every reader on them | ✅ | with step 5 |
| 3 | The held region downloaded in full; the store shown | ✅ | with step 5 |
| 4 | Map tiles from the node | ✅ | with step 5 |
| 5 | The map's terrain with no internet: every zoom from the node, GLO-30 overviews, the sea from its water mask; one terrain checked | ✅ | |

**Step 1 done 2026-11-13.** GLO-30 is read as published: `weather/glo30.rs` decodes a tile's five layers (heights,
height error map, editing, filling and water body masks) with the `tiff` crate, which undoes GLO-30's floating-point
predictor; on the real Toubkal tile N31 W008 all 64.8 M posts match an independent decoder (zlib and the predictor by
hand in numpy) bit for bit. The posts are pixel-is-point on whole arc seconds from the tile's north-west corner, so a
square is a copy of posts, never a resampling. `c2_route::geoid2008` reads GeographicLib's EGM2008 1′ grid with its
cubic interpolation, ported from `Geoid.cpp` (0.003 m at worst against the model; Timbuktu 28.7881 m, the poles
14.898 m and −30.150 m); near Toubkal EGM2008 is 1.95 m above EGM96, so the conversion matters. GLO-30's open sea
reads exactly 0.0 (3.8 M posts off Essaouira), confirming EGM2008 heights; in our EGM96 heights the sea becomes
N₂₀₀₈ − N₉₆ (−0.6 to +1.9 m here), so the map will take the sea from GLO-30's water mask, not from height 0.
`weather/store.rs`: `--terrain-store <dir> --egm2008 <pgm>` (`--terrain-store-gb`, 50), one folder a tile, files
read before they're kept and written through `.part`, 404 remembered as sea, least recently used out past the cap
except held regions. `c2-wx` format v3 keeps a field exact (Float32 bit patterns, predicted and split into byte
planes); weather tiles stay v2, which the browser reads.

**Step 2 done 2026-11-13, not committed** (its files are mixed with item 16's and the long-route work, uncommitted
too). A square is GLO-30's own 901 × 901 posts copied, never resampled (`glo30_square`, checked post for post against
the tile: 0 values differ), with the five layers as published. A square is about 4 MB as it travels, flat or
mountainous (exact Float32 heights barely compress), so terrain squares have their own object cap (`MAX_TERRAIN_
OBJECT`, 12 MiB; other objects keep 768 KiB). Until that, every square was made and then silently refused by the
store, and nothing was ever held; a refused square is now logged. Squares the store can make from tiles on disk are
made first (nearest first among them), so a download (1.5–3 min a tile on this connection) doesn't hold up the
squares round the assets; progress is logged every 16. The planner's floor reads the posts (cells of 30 m, each its
highest post, `dem::Square::highest_in` over a block-maxima index); masking, `TerrainAt` and `TerrainAlong` (30 m
by default) read the same posts. `TerrainSample` also says GLO-30's height error (the largest of the posts read) and
its editing, filling and water codes at the nearest post. Plans on GLO-30 over the High Atlas took 0.5–2.5 s (90 m:
0.4–1.3 s), the routes unchanged and the direct line's floor up to 23 m higher. Checked: `sim:mask` 6/6 on real
GLO-30, `sim:route` 16/16, c2-node's tests, c2-route's but the jet-stream track-pass test (long-route work).
Not passing here: `sim:reach` (OurAirports' 12 MB file doesn't come in 60 s on this connection, ~55 KB/s; and its
reach is 996 squares, ~20 min to make in a debug build) and `sim:check`'s storm-cell warning (`weather_constraints`
is off). Open: an object is fetched from a peer within 5 s, too short for a 4 MB square over a real radio link.

**Step 3 done 2026-11-13, not committed** (same reason). A store node fills its held regions in the background
(`weather/terrain.rs` `fill`, `Store::next_missing`): one tile at a time, nearest its assets first (it waits up to a
minute after starting to hear them), what's on disk already held, so a restart resumes; a tile that fails is tried
again two minutes on. Every store fills its own, whichever node makes the squares. Squares wanted now wait for at most
the one tile being fetched. The terrain source says what its store holds (`TerrainSet.store`: per held region tiles
held / wanted and bytes, the rest, the cap), republished after each tile, and the Sources inspector's Terrain section
shows it: `Held  Morocco and Algeria · 15 / 540 tiles · 1.2 GB`, `Elsewhere  0 tiles · up to 50 GB` (sizes now go to
GB). Measured: of the box's 540 one-degree tiles 462 have land (GLO-30's tile list); a stored tile with its five
layers is 67–94 MB, mean 88 MB, so the region is about **41 GB** on disk (the plan guessed 5–7 GB of heights alone).
To cut the download the held region is now Morocco north of 27.67°N (27–36°N, 14°W–1°W): 84 land tiles, about 7 GB.
On this connection a tile took 2–5.5 min, so the whole region is roughly 1–2 days of downloading; D: has 592 GB free.
Checked: a test with a stub bucket (a region of four tiles, one sea, fetched in full nearest the asset first; a cut
`.part` cleared on restart and only the two missing tiles fetched), c2-node's tests, and a test mesh with the real
store: the first tile filled was N32 W007 beside the asset, the count rose on the inspector, seen in headless Chrome.

**Step 4 done 2026-11-13, not committed** (same reason). Every node serves `GET /terrain/{z}/{x}/{y}.png`
(`weather/maptiles.rs`), zoom 9–14, Terrarium-encoded, made from the planner's squares by the planner's own reading
between posts (`Square::ground`); pixel p is p/255 of the way across, so neighbouring tiles share their edges, and the
browser reads samples between pixels for these tiles (`edgeToEdge`). A square not yet made answers 503 and goes into
`terrainview-<node>` (`Entity.terrain_wanted`, new); the store makes those first and breaks off reach squares when a
map asks. No terrain, or squares that can't be fetched, answers 404. The browser (`TerrariumTerrainProvider`) takes
zooms 9–14 from its node and Mapzen below; Cesium doesn't retry a failed terrain tile, so the provider waits out a
503 (every 2 s, up to a minute), draws Mapzen where the node has nothing, and when the node gives such a tile again
drops them all and reloads the globe's tiles. The prefetch warms only Mapzen's zooms. Checked on the demo stack:
every pixel of a zoom-14 tile over Toubkal and a zoom-9 tile (12 squares) equals `Square::ground` on squares made
straight from the store within 0.002 m (half the encoding's step; `examples/maptile_check.rs`). The map's `heightAt`
against the planner at 60 points: median 0.1–1.0 m, worst 1.6 m (Toubkal, 9 km up), 4.9 m (the Atlas, 60 km up,
coarser tiles); on Mapzen it was up to 35 m. A square never made (Tarfaya): 503 four times, made by the store in 3 s,
the tile 8.4 s after first asked. Store "unreachable" (a proxy refusing `/terrain/`): 64 tiles drawn from Mapzen; let
through again, all back on GLO-30 21 s later. Land and sea in headless Chrome: Essaouira identical with and without
the node's tiles (its blocky offshore patches and the lighter box by the island were there before, from the
coastline), the Atlas's relief finer, the colours unchanged. Seen meanwhile: peers drop and come back on every node
while headless Chrome software-renders the globe (all cores busy); none dropped while tiles were fetched without it.

**Step 5 done 2026-11-13.** The browser asks nothing but its node for terrain, at every zoom 0–14. Zoom 0–8 are made
by the store (`weather/overview.rs`): over the held region each pixel is the mean of the GLO-30 posts under it, from
each 1° tile's share of the zoom-8 pixels worked out once and kept beside the tiles (117 shares, 7 s a tile in a debug
build; every coarser zoom is exact sums of them); elsewhere Mapzen's tile, fetched by the store and kept for good
(`backdrop` in `terrain.toml`); with neither, flat at 0 m, served as `x-terrain: partial` and made again by the store
every 2 minutes until whole. The tiles are objects listed in the terrain source (`TerrainSet.map_tiles`). The sea is
the node's now, from GLO-30's water mask (an ocean post 0 m, land between −5 and 1 m drawn at 1 m), and the browser's
coastline masking is gone. A tile the node can't give yet (squares waiting on a download from AWS) fails and Cesium
draws its parent stretched: a first try drew it flat, and land waiting on its squares (Spain, the Haouz plain) showed
as sea for a minute. `npm run check:terrain` (new): at 100 seeded points over the High Atlas, TerrainAt, masking and
the planner floor's 30 m cells read the same posts (Rust, on squares made from the store); a zoom-14 pixel is
TerrainAt there within 0.002 m; the map's `heightAt` is TerrainAt within its mesh, median 0.09 m, worst 2.87 m; zoom
0–14 served whole. Internet cut (the test store's outside addresses pointed at a closed port): Morocco from 1,800 km
and Essaouira identical to the pixel, the Atlas but for the roads; the page asked outside only for OpenFreeMap's names;
northern Japan, never held, drew coarse, then in full four minutes after the internet came back, in the same page.
Found and fixed on the way: the store came back only to partial tiles a map was still asking for, and the page asked
about one fallback tile at random; the Norway run never recovered. Seen, not fixed: thin dark slivers on tile edges
over flat sea (ISSUES.md). Credits: "Terrain: Copernicus DEM GLO-30 · Mapzen"; the source carries GLO-30's licence.
Docs: ARCHITECTURE.md §8 (the terrain store), FUTURE.md, TERRAIN_DATA_SURVEY.md, WEATHER_ONBOARD.md. The user's `npm
run dev` must be restarted to run the new node: until then its browser (already on the new frontend) gets no zoom 0–8
terrain from the old node.

**Fixed 2026-11-14: a missing tile was read as sea** (found in the data strategy, `items/18-mesh-data/DATA_STRATEGY.md`).
The store took any 404 from AWS as an all-sea tile, kept it in `sea.txt` for good, and the square went into a signed
edition at 0 m. GLO-30 on AWS withholds 25 land tiles (Armenia and Azerbaijan: in GLO-90's `tileList.txt`, not
GLO-30's, checked 2026-11-14), so Yerevan and Mt Aragats (4,090 m) would have been sea level. Now the store keeps both
buckets' `tileList.txt` (fetched once, beside the tiles): a tile in GLO-30's list is land and fetched, a 404 for it an
error tried again later; in neither list, sea; in GLO-90's only, withheld (`withheld.txt`), its posts NaN, which the
planner and route check already read as not held. Without the lists nothing new is classed; once held, anything kept
as sea or withheld that they disagree with is dropped and classed again. Checked: three new store tests (withheld,
a listed tile that 404s, no lists and a wrong old `sea.txt`); all 265 c2-node unit tests; `glo30_square` against AWS
over Yerevan (40.25, 44.25): 811,801 posts, all missing, `withheld.txt` written, no `sea.txt`; and on the user's store,
the High Atlas (31, −8) and the sea off Larache (35.75, −6.25) identical to GLO-30 post for post. The user's 36 kept
sea tiles were checked against both lists: all are sea. The map draws a withheld tile as ground not held.
