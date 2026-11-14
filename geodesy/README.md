# Geodesy data

`egm96-15.pgm` is the EGM96 geoid on a 15′ grid: the height of mean sea level above the WGS-84 ellipsoid, N, so that
height above sea level = HAE − N. It is the model GPS receivers report sea level by, and the datum of the SRTM
terrain. The node embeds it (`c2_route::geoid`); the browser and the simulator read the same file
(`frontend/src/data/geoid.ts`), so the two can never disagree. See [GEODESY_PLAN.md](../docs/items/15-route-planning/GEODESY_PLAN.md).

- **Source:** GeographicLib's geoid distribution, `geoids-distrib/egm96-15.tar.bz2`
  (https://sourceforge.net/projects/geographiclib/files/geoids-distrib/), fetched 2026-11-09, unchanged.
  SHA-256 `2a12f13b6df65cdea52432c7fa1b43f34b007148eb817bf032af5af710905caa`.
- **Model:** NGA's EGM96 (https://earth-info.nga.mil/), public domain. The file is GeographicLib's (MIT licence).
- **Format:** PGM P5, 1440 × 721 big-endian 16-bit samples; N = −108 + 0.003 × v metres (the `# Offset` and
  `# Scale` header lines). Row 0 is 90°N, rows go south every 15′ to 90°S; column 0 is 0°E, columns go east every
  15′, the 360° column not repeated. Points, not cells (`AREA_OR_POINT Point`).
- **Accuracy:** read bilinearly, 0.040 m RMS and 1.152 m at worst against the full model (the header's figures).

## EGM2008, for Copernicus GLO-30 (not in git)

`egm2008-1.pgm` is EGM2008 on a 1′ grid, the geoid GLO-30's heights are measured from. Only a terrain store node
reads it (`--egm2008 geodesy/egm2008-1.pgm`, `c2_route::geoid2008`), to turn GLO-30 into heights above EGM96: see
[TERRAIN_PLAN.md](../docs/items/17-terrain/TERRAIN_PLAN.md). At 467 MB it is kept out of git (`.gitignore`); fetch it with

```sh
curl -L -o egm2008-1.tar.bz2 https://sourceforge.net/projects/geographiclib/files/geoids-distrib/egm2008-1.tar.bz2/download
tar -xjf egm2008-1.tar.bz2 geoids/egm2008-1.pgm && mv geoids/egm2008-1.pgm geodesy/
```

- **Source:** GeographicLib's geoid distribution, fetched 2026-11-13, unchanged. Archive SHA-256
  `bdb382d0be7ece9142450eacc24b7b7f0889ee3e0ba4f535b04ec383f94c0fb5`; `egm2008-1.pgm` SHA-256
  `b5b3fd38ba630285d8a0dc76071b5e7c730d9d882d8570efee45cfd58729525a`.
- **Format:** as above, 21600 × 10801, N = −108 + 0.003 × v.
- **Read:** with GeographicLib's cubic interpolation (ported from its `Geoid.cpp`): 0.003 m at worst and 0.001 m RMS
  against the full model, the header's figures (bilinear would be 0.025 m). `cargo run --release -p c2-route
  --example geoid2008_check -- geodesy/egm2008-1.pgm` checks it; Timbuktu reads 28.7881 m.
