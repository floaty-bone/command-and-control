# Terrain data for low-level flight

Elevation datasets ranked for low-level flight at about 200 m/s. Researched 2026-11-12.

## Where we stand

Since 2026-11-13 (TERRAIN_PLAN.md, roadmap item 17) the nodes and the map use **Copernicus GLO-30** (rank 5 below,
the best free one), kept as published by a terrain store node and converted only from EGM2008 to our EGM96 geoid
(`c2_route::geoid`): every 1″ post unrounded, its height error map and masks kept beside the heights. The map draws
the same squares the planner reads, and the zoomed-out map is GLO-30 too over the held region; Mapzen's Terrarium
tiles (SRTM-era, rank 10) are left only as the store's backdrop outside it. The whole world is 26,450 height tiles,
589 GB (1,384 GB with its masks and previews), measured from the public `copernicus-dem-30m` AWS bucket on
2026-11-12; Morocco north of 27°N, held in full, is 84 land tiles, 7 GB with their layers.

## What changes at low level and high speed

- **The surface, not the ground.** At low altitude you hit treetops and roofs. Bare-earth models (FathomDEM,
  FABDEM) drop from near the top to unusable.
- **A complete map you can trust.** At 200 m/s the aircraft covers 1 km in 5 s, so there is no time to deal with
  holes or unknown errors. Gap-free coverage, certification and per-pixel error information count for more than
  raw accuracy.
- **Finer pixels matter less than you'd think.** At this speed the aircraft can't follow features of a few
  metres. Anything at or below about 12 m is enough; 30–90 m grids start to shave off narrow ridges and peaks.

## Ranking

| # | Dataset | Free? | Grid & type | Vertical / horizontal accuracy | Why this rank |
| --- | --- | --- | --- | --- | --- |
| 1 | Lido Surface Data NEXTView (Lufthansa Systems + Intermap) | No | Worldwide 6 m surface | 3–20 m LE90 vertical, 5 m CE90 horizontal | The only one built and certified for aviation (EASA, DO-200B, DO-276C, DO-291C). Includes trees, buildings and billions of obstacles. Updated continuously. Raw vertical accuracy is lower than #2. |
| 2 | WorldDEM Neo (Airbus) | No | 5 m surface, pole to pole | < 1.4 m LE90, < 6 m CE90 | Most accurate complete map, refreshed with 2025 data. No obstacles, no aviation certification found. The radar reads slightly into canopy and snow, so it can put the surface too low there: the dangerous direction. |
| 3 | WorldDEM / TanDEM-X 12 m | No (free for research) | 12 m surface | RMSE 1.29 m, LE90 1.93 m | Same accuracy class as #2, but data from 2010–2014. |
| 4 | Vantor Vivid Terrain (formerly Precision3D) | No | 0.5–4 m surface | Spec < 3 m LE90; measured 6.6 m LE90, > 10 m in forests | Finest detail, best for buildings and narrow valleys. Archive covers only about 80% of land, and some errors come from missed trees. Best as a detail layer over #1 or #2. |
| 5 | Copernicus DEM GLO-30 | Yes | 30 m surface, global | LE90 2.17 m on open ground, < 6 m CE90 | Best free option. Every pixel has an estimated height error, and masks show filled or interpolated areas. 30 m pixels can clip narrow peaks. Data from 2011–2015. |
| 6 | AW3D Standard (NTT Data) | No | 2.5–5 m surface | 5 m LE90 or better | Optical stereo, so it sees treetops, but less accurate than the radar maps. |
| 7 | CO3D (CNES/Airbus) | No | 1 m surface | Targets about 4 m absolute | Promising and recent, not yet validated or widely available. |
| 8 | AW3D30 (JAXA) | Yes | 30 m surface | RMSE 1.78–5.68 m | A useful free second source to cross-check #5. |
| 9 | Copernicus GLO-90 / TanDEM-X 90 m | Yes | 90 m surface | Same as #5 | Too coarse for low level: smooths ridgelines. Route-level awareness only. |
| 10 | SRTM / NASADEM | Yes | 30 / 90 m surface | 5.6–9.0 m LE90 | Data from 2000, nothing above 60° latitude, radar penetrates canopy. |
| 11 | ASTER GDEM v3 | Yes | 30 m surface | RMSE 8.52 m; fails on ice | Noisy, with false spikes and pits. Not for flight. |
| 12 | GEBCO 2025 | Yes | About 450 m | Coarse | Far too coarse. |
| 13 | FathomDEM | Academic only | 30 m bare ground | < 1 m open, 2.8 m in forest | Unsafe as a flight surface: trees and buildings deliberately removed. |
| 14 | FABDEM | Non-commercial only | 30 m bare ground | RMSE 2.33–6.66 m | Unsafe for the same reason. |
| 15 | MERIT DEM | Yes | 90 m | Tree heights removed | Unsafe, and too coarse. |
| 16 | DeltaDTM | Yes | 30 m bare ground | MAE 0.45 m | Bare ground, coasts only. |
| 17 | ICESat-2 | Yes | Laser tracks, not a map | RMSE 0.93 m | Can't navigate with it; use it to check the other maps. |
| 18 | GEDI | Yes | Laser footprints, not a map | RMSE 2.96 m | Checking only. |

## What none of these solve

- **Wires and masts.** Aviation treats terrain and obstacles as separate databases, and almost none records wires
  or cables. Apart from NEXTView's obstacle layer, you need obstacle data plus onboard sensors (radar altimeter,
  forward-looking sensor).
- **The aviation benchmark.** ICAO's whole-country standard is 90 m spacing, 30 m vertical, 50 m horizontal:
  enough for route warnings, not low-level flight. The stricter airport class is 30 m spacing, 3 m vertical,
  5 m horizontal. Only ranks 1–5 roughly reach it.
- **Horizontal error on slopes** becomes height error: on a 45° slope, 6 m of position error is about 6 m of
  height error. Steep terrain, where the aircraft manoeuvres hardest, is where every map is weakest.
- **LE90** means 1 point in 10 is worse than the stated figure. The safety margin has to cover map error,
  navigation error and obstacles not in the data.
- **Height reference.** GNSS gives ellipsoid heights. Copernicus uses the EGM2008 geoid, TanDEM-X the WGS84
  ellipsoid. Mixing them can put you tens of metres off. (We hold EGM96 today; adopting Copernicus means moving to
  EGM2008.)

## Recommendation

NEXTView if certified data is needed. Otherwise WorldDEM Neo as the base map, with Vantor detail over specific
routes, or Copernicus GLO-30 if it must be free. Whichever is chosen, add obstacle data and onboard terrain sensing.

## Sources

- Lido Surface Data NEXTView specification sheet
- Intermap: NEXTView for the UAS market
- ICAO eTOD requirements (WACAF)
- ICAO / Jeppesen eTOD area specifications
- NLR paper on helicopter TAWS and wire data
- Copernicus DEM GLO-30 layers (Earth Engine catalog)
- Accuracy figures for the other datasets come from earlier research rounds and their sources.
