# Source files

One TOML file per outside data source. A node started with `--sources <this folder>` fetches them. How sources are
organised, trusted and aged is in [docs/architecture/DATA_SOURCES.md](../../docs/architecture/DATA_SOURCES.md).

## Adding a source

1. **Pick its shape.** The shape decides which reader takes the file, and each reader refuses keys it doesn't know:

   | `shape` | For | Reader | Look at |
   | ------- | --- | ------ | ------- |
   | `live` | Items that come and go (reports, warnings, strikes) | `c2-node/src/sources/file.rs` | `metar.toml`, `sigmet.toml` |
   | `reference` | A list that rarely changes | `c2-node/src/sources/file.rs` | `ourairports.toml` |
   | `grid` | Gridded fields: weather models, radar | `c2-node/src/weather/file.rs` | `wx-gfs.toml`, `radar-mrms.toml` |
   | `grid`, `format = "glo30"` | Terrain | `c2-node/src/weather/terrain.rs` | `terrain.toml` |

   A new `format` also needs its parser: `sources/adapters.rs` for live and reference sources, `weather/` for grids.

2. **Pick its tier** (required). Ask how fast the data changes:

   | `tier` | When | Optional limit |
   | ------ | ---- | -------------- |
   | `static` | It changes over years (terrain) | none: never out of date |
   | `cycled` | On a published schedule (airspace) | `stale_after` |
   | `updated` | Irregularly, days to weeks (obstacles) | `stale_after`, default 4 × `every` |
   | `event` | Each item has its own valid-from and valid-to (SIGMETs) | `max_age` for items with no end |
   | `perishable` | Minutes to hours (forecasts, observations) | `max_age`, default two runs past due or 30 min |

   Limits are written as a number then `s`, `m`, `h` or `d`: `"2h"`, `"30d"`. A limit on the wrong tier is refused.

3. **Say who holds it on board:** `onboard = ["asset", "operator"]`. Hold only what a node decides with. Leave it
   empty for data operators only look at.

4. **Fill in the rest:** `id`, `name`, `group` (the Layers menu heading), `url`, `every`, `licence` and
   `attribution` (both required: we show the publisher's notice). Copy the nearest existing file and start from it.

5. **Check it.** `cargo test -j 2 -p c2-node every_shipped_source_file` reads every file in this folder and fails on
   a file with a mistake, giving the reason. Then run the node with `--sources ../node/sources` and look at the source in the Layers menu and its
   inspector.
