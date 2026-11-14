# Weather and terrain on board: for a planner

What a node holds to decide with ([WEATHER_PLAN.md](../items/14-weather/WEATHER_PLAN.md) step 3), and how a planner on the
companion computer, the agent or an operator reads it. Everything here is answered from what the node holds, so it
keeps working cut off; each answer says the run it came from.

## Sources and who holds them

A source is a file in `node/sources/`. Any node started with `--sources <dir>` may fetch it; one node at a time does,
by lease (`Source.fetcher`, `Source.lease_until`, 3 minutes renewed every minute). Another node with the same files
stands by and takes over when the lease lapses, carrying on from the run already published.

`onboard = ["asset", "operator"]` in a file makes every node of those roles hold it for its assets' reach:

| Source | File | Licence | On board |
| --- | --- | --- | --- |
| GFS 0.25° | `wx-gfs.toml` | Public domain (NOAA) | assets, operators |
| ECMWF IFS 0.25° | `wx-ecmwf.toml` | CC BY 4.0 (© ECMWF) | assets, operators |
| Terrain heights, Copernicus GLO-30, 1″ (~30 m), squares of 0.25° of GLO-30's own posts, made by the terrain store node | `terrain.toml` | Copernicus DEM licence (© DLR, Airbus; AWS Open Data) | assets, operators |
| HRRR 3 km (US, to +18 h) | `wx-hrrr.toml` | Public domain (NOAA) | assets, operators |
| RTMA 2.5 km analysis (US) | `wx-rtma.toml` | Public domain (NOAA) | assets, operators |
| METAR | `metar.toml` | Public domain (NOAA AWC) | assets, operators |
| SIGMETs, US SIGMETs/AIRMETs, G-AIRMETs, PIREPs, TAFs | `sigmet`, `us-sigmet`, `g-airmet`, `pirep`, `taf` | Public domain (NOAA AWC) | assets, operators |
| Storm cells (Meteosat RDT) | `storm-cells.toml` | EUMETSAT data policy | assets, operators |
| Airfields | `ourairports.toml` | Public domain | assets, operators |

An asset node holds, for each asset it publishes: a disk round where it is, round its home and round its live
order's target, as far as it can reach on what it has left at cruise plus a quarter or 50 km (terrain: a quarter or
10 km, at least 30 km). An operator node holds every asset's. Objects held are pinned and capped (`--onboard-mb`,
500 by default; the far and late go first). Each node says what it holds on its entity `node-<id>` (`HeldData`).
An operator turns a source off on board for every node with the override `source.onboard_off`; what is held stays
until its next run.

## Asking

`Query` on the node's API (`ws://<node>/api`, `api.proto`), from any client role. Times are milliseconds since the
epoch (0 for now); heights are metres above mean sea level.

| Query | Answer (`QueryReply`) |
| --- | --- |
| `WeatherAt { points: [Point4], model }` | `weather`: one `WeatherSample` per point per model held (or only `model`: "GFS", "ECMWF") |
| `WeatherAlong { path: [Point4], spacing_m, model }` | the same every `spacing_m` along each leg, height and time interpolated, `along_m` from the start; at most 2,000 |
| `TerrainAt { points: [LatLon] }` | `terrain`: one `TerrainSample` per point |
| `TerrainAlong { path: [LatLon], spacing_m }` | every `spacing_m` (30 m by default), at most 10,000 |

A `WeatherSample` carries `model`, `run_time` and `values` by field name (`u`, `v` m/s; `t` K; `rh`, `cc` %; `gh` m;
`w` Pa/s; `ice` index; `edr` m²ᐟ³/s; and the surface fields `u10`, `v10`, `gust`, `t2`, `vis`, `ceil`, `cape`,
`prate`, `pmsl`, `frz`, `ts`, `dbz`, the cloud tops `ctop` and, over the US from MRMS, `etop`: the full list with units is `FIELDS` in `node/c2-wx/src/lib.rs`). Wind is the
direction the air moves to (u east, v north). Where nothing answers, `values` is empty and `why` says
`No forecast` (past the last hour held or before the run: never the last hour stretched) or `Not held`. A
`TerrainSample` carries `elevation_m` and `held`; sea reads 0. From GLO-30 it also carries, as GLO-30 publishes them,
`elevation_err_m` (its height error map, the largest of the posts the height is read between) and, at the nearest
post, `edit_code`, `fill_code` and `water_code` (its editing, filling and water body masks).

From TypeScript (`frontend/src/lib/nodeClient.ts`):

```ts
const reply = await client.query({
  body: { case: 'weatherAlong', value: { path: [{ latDeg: 31.06, lonDeg: -7.92, altM: 2500, timeMs: 0n }, { latDeg: 31.06, lonDeg: -7.8, altM: 2500, timeMs: BigInt(Date.now() + 3_600_000) }], spacingM: 2000, model: 'GFS' } },
})
for (const s of reply.weather) console.log(s.alongM, s.values.u, s.values.v, s.values.t)
```

## Limits

Each asset says the most wind and gust it flies in, in its catalog (`TaskCatalog.weather_limits`, m/s: the
quadcopter 10 and 14, the helicopter 18 and 24, the ground robots 20 and 28, the delta wing 25 and 32). An operator
tightens them for the day with the override `task_catalog.weather_limits`: each limit becomes the lower of the
asset's own and the override's, so an override never loosens them, and one of zeros takes the tightening off.

## The inspector and the agent

With a weather layer drawn, a click on the map's ground selects that point: the inspector shows its **sounding**,
from the surface to FL300 at the time the map shows, one line a level (wind, temperature, humidity, icing,
turbulence or cloud), the levels under the ground left out, the last selected asset's level marked and a wind past
its limit in the caution colour; the other model's line under a level where the two differ (5 kt, 30° or 2 °C).
Under it, **Next 24 h** at the surface: wind and gust, cloud base and rain as sparklines, the asset's gust limit
dashed and the map's time a hairline. All of it is `WeatherAt` on the operator's node; where nothing is held yet it
says `No forecast here yet: fetching` and asks again every 10 s.

The agent (`node/c2-agent/src/weather.rs`) has two looking tools on the same queries. `weather_at` is the weather at
a place (a named thing, or lat and lon), at an asset's height and against its limits if one is named, now or hours
ahead, by every model held. `weather_along` is the straight way from an asset to a place at its height, timed at
its cruise: the worst wind and surface gust and where, the mean headwind, the time in that wind, icing and
turbulence. Both end with the asset's limits and `Within them` or `OVER ITS LIMITS`; the prompt tells the agent to
read `weather_along` before sending an asset, and not to send one past its limits. The qualification scenario
`weather-hold` tightens BRAVO-2's limits to half the forecast over QUAL-AO and asks for the move.

## Hazards

The briefing's hazards are live entities on every node that holds their sources (`TEMPLATE_FEATURE`, with
`feature.hazard`, a `WxHazard`): kind, severity, base and top in metres (flight levels at standard pressure), valid
from and to, where it moves and how fast, and its ring. A planner subscribes to features and keeps those whose
`hazard` is set; one drops out when its time is over or its source withdraws it.

## Reading tiles directly

A planner that would rather sample the grid itself fetches the tiles: each grid source's entity lists its run's
tiles (`Source.weather.tiles`, `Source.terrain.tiles`), each an object fetched by id (`GET /objects/<id>` on the
node). The format, little-endian and deflated, is described at the top of `node/c2-wx/src/lib.rs`; the crate reads
it and samples it in four dimensions (`Tiles::sample`, `c2_wx::ground`) with no I/O, so a Rust planner links it and
gets the node's numbers exactly.
