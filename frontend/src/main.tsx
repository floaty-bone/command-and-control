import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import './index.css'
import Root from './Root.tsx'
import { loadGeoid } from './data/geoid'
import { warmWebRtc } from './lib/whep'
import geoidUrl from '../../geodesy/egm96-15.pgm?url'

// Persistent tile cache (see public/tile-sw.js).
if ('serviceWorker' in navigator) {
  navigator.serviceWorker.register('/tile-sw.js').catch(() => {})
}

// Heights cross the wire above the ellipsoid and are kept above sea level here: the geoid first (GEODESY_PLAN).
const root = createRoot(document.getElementById('root')!)
const geoid = fetch(geoidUrl)
// While the grid downloads: WebRTC's one-off start-up, which would otherwise freeze the first selection.
warmWebRtc()
geoid
  .then((r) => {
    if (!r.ok) throw new Error(`${r.status} ${r.statusText}`)
    return r.arrayBuffer()
  })
  .then((b) => {
    loadGeoid(b)
    root.render(
      <StrictMode>
        <Root />
      </StrictMode>,
    )
  })
  .catch((e) => {
    document.getElementById('root')!.textContent = `The geoid grid didn't load (${e}): heights can't be converted.`
  })
