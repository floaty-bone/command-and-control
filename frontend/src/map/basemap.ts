/**
 * Our own basemap abstraction. The rest of the app only knows about `Basemap`;
 * everything provider-specific lives in this file, so switching to a
 * self-hosted tile pipeline later means adding one entry here.
 */
export type MapStyle = 'satellite' | 'night' | 'dark'

/** An XYZ raster tile layer. */
export interface TileLayer {
  /** Tile template. Order of {z}/{x}/{y} may vary; {s} picks from `subdomains`. */
  url: string
  subdomains?: string
  maxZoom: number
  credit: string
}

/** Our own dark street map (streets.ts), drawn from OpenMapTiles-schema vector tiles and shaded with the terrain. */
export interface StreetsLayer {
  kind: 'streets'
  tileJson: string
  credit: string
}

/**
 * Close-up night view (nightLights.ts) from `lights` imagery, streets from `tileJson`, and a
 * moonlit `day` photo. Shown only past the last level of `lights`, which shows below that.
 */
export interface NightDetailLayer {
  kind: 'night'
  tileJson: string
  credit: string
  lights: TileLayer
  day: TileLayer
}

export type Layer = TileLayer | StreetsLayer | NightDetailLayer

export interface StyleLayers {
  /** Bottom to top. */
  layers: Layer[]
  /** Drape a wireframe grid over the terrain. */
  grid?: boolean
}

export interface Basemap {
  id: string
  styles: Record<MapStyle, StyleLayers>
  /** Optional Terrarium-encoded elevation tiles for 3D topography. */
  terrain?: { tileUrl: string; maxZoom: number; credit: string }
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

// Earth at night: NASA's VIIRS Black Marble composite, real satellite imagery of city lights.
// Keyless (NASA GIBS); its ~500 m resolution ends at z8.
const NIGHT_LIGHTS: TileLayer = {
  url: 'https://gibs.earthdata.nasa.gov/wmts/epsg3857/best/VIIRS_Black_Marble/default/2016-01-01/GoogleMapsCompatible_Level8/{z}/{y}/{x}.png',
  maxZoom: 8,
  credit: 'Night imagery: NASA Earth Observatory / NOAA NGDC (VIIRS Black Marble)',
}

const NIGHT_DETAIL: NightDetailLayer = {
  kind: 'night',
  tileJson: OPENFREEMAP,
  credit: OSM_CREDIT,
  lights: NIGHT_LIGHTS,
  day: DAY_IMAGERY,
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
      satellite: { layers: [DAY_IMAGERY, PLACES] },
      night: { layers: [NIGHT_LIGHTS, NIGHT_DETAIL, PLACES] },
      dark: {
        layers: [
          { kind: 'streets', tileJson: OPENFREEMAP, credit: OSM_CREDIT },
          { url: `${ESRI}/Canvas/World_Dark_Gray_Reference/MapServer/tile/{z}/{y}/{x}`, maxZoom: 16, credit: 'Labels © Esri' },
        ],
        grid: true,
      },
    },
    terrain: {
      tileUrl: 'https://s3.amazonaws.com/elevation-tiles-prod/terrarium/{z}/{x}/{y}.png',
      maxZoom: 15,
      credit: 'Terrain © Mapzen, AWS Open Data',
    },
  }),
  // Rate-limited on the free plan; needs VITE_MAPTILER_KEY.
  maptiler: () =>
    MAPTILER_KEY
      ? {
          id: 'maptiler',
          styles: {
            satellite: {
              layers: [{ url: `https://api.maptiler.com/maps/hybrid/256/{z}/{x}/{y}.jpg?key=${MAPTILER_KEY}`, maxZoom: 19, credit: '© MapTiler © OpenStreetMap contributors' }],
            },
            night: { layers: [NIGHT_LIGHTS, NIGHT_DETAIL] },
            dark: {
              layers: [{ url: `https://api.maptiler.com/maps/dataviz-dark/256/{z}/{x}/{y}.png?key=${MAPTILER_KEY}`, maxZoom: 19, credit: '© MapTiler © OpenStreetMap contributors' }],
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
