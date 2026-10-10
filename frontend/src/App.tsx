import { lazy, Suspense, useEffect, useRef, useState, type CSSProperties } from 'react'
import AssetPanel from './components/AssetPanel'
import DetailPanel from './components/DetailPanel'
import type { MapHandle } from './components/MapView'
import MapStylePicker from './components/MapStylePicker'
import ResizeHandle from './components/ResizeHandle'
import StatusBar from './components/StatusBar'
import TopBar from './components/TopBar'
import { INITIAL_ASSETS, stepAssets } from './data/assets'
import { useMapStyle } from './lib/useMapStyle'
import { usePanelWidth } from './lib/usePanelWidth'
import './components/ui.css'
import './App.css'

// Cesium and Three.js are heavy: load them after the shell has painted.
const MapView = lazy(() => import('./components/MapView'))
const ThreeMapView = lazy(() => import('./components/ThreeMapView'))

type Engine = 'cesium' | 'three'

export default function App() {
  const [assets, setAssets] = useState(INITIAL_ASSETS)
  const [selectedId, setSelectedId] = useState<string | null>(null)
  const map = useRef<MapHandle>(null)
  const [mapStyle, setMapStyle] = useMapStyle()
  const [engine, setEngine] = useState<Engine>('cesium')
  const left = usePanelWidth('panel-left', 240, 180, 520)
  const right = usePanelWidth('panel-right', 264, 200, 520)

  useEffect(() => {
    const t = setInterval(() => setAssets((a) => stepAssets(a, 1)), 1000)
    return () => clearInterval(t)
  }, [])

  const selected = assets.find((a) => a.id === selectedId) ?? null

  return (
    <div className="app">
      <TopBar />
      <main
        className="app__main"
        style={{ '--left': `${left.width}px`, '--right': `${right.width}px` } as CSSProperties}
      >
        <div className="app__map">
          <Suspense fallback={null}>
          {engine === 'cesium' ? (
            <MapView
              ref={map}
              assets={assets}
              selectedId={selectedId}
              onSelect={setSelectedId}
              mapStyle={mapStyle}
            />
          ) : (
            <ThreeMapView assets={assets} selectedId={selectedId} onSelect={setSelectedId} />
          )}
          </Suspense>
        </div>
        <div className="app__map-controls">
          <button className="btn" aria-pressed={engine === 'cesium'} onClick={() => setEngine('cesium')}>Cesium</button>
          <button className="btn" aria-pressed={engine === 'three'} onClick={() => setEngine('three')}>Three.js (beta)</button>
          <span className="app__map-controls-divider" />
          {engine === 'cesium' && (
            <>
              <MapStylePicker value={mapStyle} onChange={setMapStyle} />
              <span className="app__map-controls-divider" />
              <button className="btn btn--icon" aria-label="Zoom in" onClick={() => map.current?.zoomIn()}>+</button>
              <button className="btn btn--icon" aria-label="Zoom out" onClick={() => map.current?.zoomOut()}>−</button>
              <button className="btn" onClick={() => map.current?.reset()}>Reset View</button>
            </>
          )}
        </div>
        <div className={`overlay overlay--left${left.width === 0 ? ' overlay--collapsed' : ''}`}>
          <AssetPanel assets={assets} selectedId={selectedId} onSelect={setSelectedId} />
        </div>
        <div className={`overlay overlay--right${right.width === 0 ? ' overlay--collapsed' : ''}`}>
          <DetailPanel asset={selected} />
        </div>
        <ResizeHandle side="left" width={left.width} onChange={left.setWidth} onToggle={left.toggle} />
        <ResizeHandle side="right" width={right.width} onChange={right.setWidth} onToggle={right.toggle} />
      </main>
      <StatusBar />
    </div>
  )
}
