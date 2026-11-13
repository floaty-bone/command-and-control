/**
 * Our own basemap abstraction. The rest of the app only knows about `Basemap`;
 * everything provider-specific lives in this file, so switching to a
 * self-hosted tile pipeline later means adding one entry here.
 */
import { nodeHttp } from '../lib/useNodePicture'

/**
 * terrain: the ground drawn in one grey by the globe's own shader (map/ground.ts), with no imagery
 * at all, so it is sharp at every zoom and has nothing to load. satellite: real imagery.
 */
export type MapStyle = 'terrain' | 'satellite'

/** An XYZ raster tile layer. */
export interface TileLayer {
  /** Tile template. Order of {z}/{x}/{y} may vary; {s} picks from `subdomains`. */
  url: string
  subdomains?: string
  maxZoom: number
  credit: string
}

export interface StyleLayers {
  /** Bottom to top. */
  layers: TileLayer[]
}

export interface Basemap {
  id: string
  styles: Record<MapStyle, StyleLayers>
  /**
   * Terrarium-encoded elevation tiles for 3D topography, from the page's node at every zoom (TERRAIN_PLAN.md steps 4
   * and 5): the terrain the planner decides on from `edgeToEdgeFrom` (pixels are heights at points, edge to edge),
   * the terrain store's overviews above it. Nothing else is asked for terrain, so it draws with the internet cut.
   */
  terrain?: { tileUrl: string; maxZoom: number; credit: string; edgeToEdgeFrom: number }
  /** OpenMapTiles-schema vector tiles (TileJSON) that the terrain style's place names come from. */
  places?: { tileJson: string; credit: string }
  /**
   * Building footprints with better coverage than `places` has: a STAC catalog of releases and
   * the PMTiles archive of buildings in each. Without it, buildings come from `places`.
   */
  buildings?: { catalog: string; archive: (release: string) => string; credit: string }
}

const MAPTILER_KEY = import.meta.env.VITE_MAPTILER_KEY as string | undefined

const ESRI = 'https://services.arcgisonline.com/ArcGIS/rest/services'
const OPENFREEMAP = 'https://tiles.openfreemap.org/planet'
const OSM_CREDIT = '© OpenFreeMap © OpenStreetMap contributors'

const DAY_IMAGERY: TileLayer = {
  url: `${ESRI}/World_Imagery/MapServer/tile/{z}/{y}/{x}`,
  maxZoom: 19,
  credit: 'Imagery © Esri, Maxar, Earthstar Geographics',
}

const PLACES: TileLayer = {
  url: `${ESRI}/Reference/World_Boundaries_and_Places/MapServer/tile/{z}/{y}/{x}`,
  maxZoom: 19,
  credit: '© Esri',
}

const SOURCES: Record<string, () => Basemap | null> = {
  // Keyless, no hard request cap: fine for development.
  open: () => ({
    id: 'open-dev',
    styles: {
      terrain: { layers: [] },
      satellite: { layers: [DAY_IMAGERY, PLACES] },
    },
    terrain: {
      // The version names the dataset: a new one is a new address, so the browser never draws an old tile for it.
      tileUrl: `${nodeHttp}/terrain/{z}/{x}/{y}.png?v=glo30-2`,
      maxZoom: 14,
      // Outside the store's held region the zoomed-out ground is Mapzen's, kept by the store.
      credit: 'Terrain: Copernicus DEM GLO-30 · Mapzen',
      edgeToEdgeFrom: 9,
    },
    places: { tileJson: OPENFREEMAP, credit: OSM_CREDIT },
    // Overture's buildings: OpenStreetMap's, plus machine-detected footprints where it has none.
    buildings: {
      catalog: 'https://stac.overturemaps.org/catalog.json',
      archive: (release) => `https://overturemaps-extras-us-west-2.s3.us-west-2.amazonaws.com/tiles/${release}/buildings.pmtiles`,
      credit: 'Buildings © Overture Maps Foundation, OpenStreetMap contributors, Microsoft',
    },
  }),
  // Rate-limited on the free plan; needs VITE_MAPTILER_KEY.
  maptiler: () =>
    MAPTILER_KEY
      ? {
          id: 'maptiler',
          styles: {
            terrain: { layers: [] },
            satellite: {
              layers: [{ url: `https://api.maptiler.com/maps/hybrid/256/{z}/{x}/{y}.jpg?key=${MAPTILER_KEY}`, maxZoom: 19, credit: '© MapTiler © OpenStreetMap contributors' }],
            },
          },
        }
      : null,
  // Future: self-hosted pipeline, e.g.
  // selfhosted: () => ({ id: 'selfhosted', styles: { ... }, terrain: { tileUrl: '/tiles/terrain/{z}/{x}/{y}.png', maxZoom: 12, credit: '' } }),
}

/** The basemap selected by VITE_BASEMAP (default "open"), or null if it isn't configured. */
export function getBasemap(): Basemap | null {
  const name = (import.meta.env.VITE_BASEMAP as string | undefined) ?? 'open'
  const basemap = SOURCES[name]?.() ?? null
  if (!basemap) console.warn(`Basemap "${name}" is not configured; showing a blank globe. See .env.example.`)
  return basemap
}
