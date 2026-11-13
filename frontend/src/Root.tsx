import { lazy, Suspense } from 'react'
import BusyCursor from './components/BusyCursor'

const App = lazy(() => import('./App.tsx'))
const TelemetryWindow = lazy(() => import('./TelemetryWindow.tsx'))

/**
 * What this window shows: the whole app, or one view of it on its own (`?view=telemetry&asset=<id>`,
 * an asset's telemetry for a second screen). Each is loaded only when asked for, so a telemetry window
 * doesn't load the map.
 */
export default function Root() {
  const params = new URLSearchParams(location.search)
  const asset = params.get('asset')
  return (
    <>
      <BusyCursor />
      <Suspense>{params.get('view') === 'telemetry' && asset ? <TelemetryWindow assetId={asset} /> : <App />}</Suspense>
    </>
  )
}
