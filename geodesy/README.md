# Geodesy data

`egm96-15.pgm` is the EGM96 geoid on a 15′ grid: the height of mean sea level above the WGS-84 ellipsoid, N, so that
height above sea level = HAE − N. It is the model GPS receivers report sea level by, and the datum of the SRTM
terrain. The node embeds it (`c2_route::geoid`); the browser and the simulator read the same file
(`frontend/src/data/geoid.ts`), so the two can never disagree. See [GEODESY_PLAN.md](../docs/plans/GEODESY_PLAN.md).

- **Source:** GeographicLib's geoid distribution, `geoids-distrib/egm96-15.tar.bz2`
  (https://sourceforge.net/projects/geographiclib/files/geoids-distrib/), fetched 2026-11-09, unchanged.
  SHA-256 `2a12f13b6df65cdea52432c7fa1b43f34b007148eb817bf032af5af710905caa`.
- **Model:** NGA's EGM96 (https://earth-info.nga.mil/), public domain. The file is GeographicLib's (MIT licence).
- **Format:** PGM P5, 1440 × 721 big-endian 16-bit samples; N = −108 + 0.003 × v metres (the `# Offset` and
  `# Scale` header lines). Row 0 is 90°N, rows go south every 15′ to 90°S; column 0 is 0°E, columns go east every
  15′, the 360° column not repeated. Points, not cells (`AREA_OR_POINT Point`).
- **Accuracy:** read bilinearly, 0.040 m RMS and 1.152 m at worst against the full model (the header's figures).
