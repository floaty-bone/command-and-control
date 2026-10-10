/**
 * Our own basemap abstraction. The rest of the app only knows about `Basemap`;
 * everything provider-specific lives in this file, so switching to a
 * self-hosted tile pipeline later means adding one entry here.
 */
export interface Basemap {
  id: string
  /** XYZ raster imagery tile template. Order of {z}/{x}/{y} may vary. */
  imageryUrl: string
  /** Optional transparent overlay (place names, borders). */
  labelsUrl?: string
  /** Optional Terrarium-encoded elevation tiles for 3D topography. */
  terrain?: { tileUrl: string; maxZoom: number }
  /** Optional TileJSON endpoint of OpenMapTiles-schema vector tiles for extruded 3D buildings. */
  buildingsTileJson?: string
  attribution: string
  maxZoom: number
}

const MAPTILER_KEY = import.meta.env.VITE_MAPTILER_KEY as string | undefined

const SOURCES: Record<string, () => Basemap | null> = {
  // Keyless, no hard request cap: fine for development.
  open: () => ({
    id: 'open-dev',
    imageryUrl: 'https://services.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/{z}/{y}/{x}',
    labelsUrl:
      'https://services.arcgisonline.com/ArcGIS/rest/services/Reference/World_Boundaries_and_Places/MapServer/tile/{z}/{y}/{x}',
    terrain: { tileUrl: 'https://s3.amazonaws.com/elevation-tiles-prod/terrarium/{z}/{x}/{y}.png', maxZoom: 15 },
    buildingsTileJson: 'https://tiles.openfreemap.org/planet',
    attribution:
      'Imagery © Esri, Maxar, Earthstar Geographics · Terrain © Mapzen, AWS Open Data · Buildings © OpenFreeMap, OpenStreetMap contributors',
    maxZoom: 19,
  }),
  // Rate-limited on the free plan; needs VITE_MAPTILER_KEY.
  maptiler: () =>
    MAPTILER_KEY
      ? {
          id: 'maptiler-hybrid',
          imageryUrl: `https://api.maptiler.com/maps/hybrid/256/{z}/{x}/{y}.jpg?key=${MAPTILER_KEY}`,
          attribution: '© MapTiler © OpenStreetMap contributors',
          maxZoom: 19,
        }
      : null,
  // Future: self-hosted pipeline, e.g.
  // selfhosted: () => ({ id: 'selfhosted', imageryUrl: '/tiles/imagery/{z}/{x}/{y}.jpg', terrain: { tileUrl: '/tiles/terrain/{z}/{x}/{y}.png', maxZoom: 12 }, ... }),
}

/** The basemap selected by VITE_BASEMAP (default "open"), or null if it isn't configured. */
export function getBasemap(): Basemap | null {
  const name = (import.meta.env.VITE_BASEMAP as string | undefined) ?? 'open'
  const basemap = SOURCES[name]?.() ?? null
  if (!basemap) console.warn(`Basemap "${name}" is not configured; showing a blank globe. See .env.example.`)
  return basemap
}
