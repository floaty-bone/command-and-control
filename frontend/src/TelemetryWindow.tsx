import Identity from './components/Identity'
import { emergencyOf } from './data/identity'
import { useEffect } from 'react'
import AssetTelemetry from './components/AssetTelemetry'
import { InspectorHead } from './components/Inspector'
import './components/ui.css'
import { HEALTH_DOT, HEALTH_LABEL, healthOf } from './data/health'
import { kindLabel } from './data/assets'
import { useNodePicture } from './lib/useNodePicture'
import { useTelemetry } from './lib/useTelemetry'
import './TelemetryWindow.css'

/**
 * One asset's telemetry as a window of its own (`?view=telemetry&asset=<id>`), for a second screen.
 * A full client of the node, so it stays live whatever the main window is doing; its history starts
 * when it opens, as any window's does.
 */
export default function TelemetryWindow({ assetId }: { assetId: string }) {
  const { time, assets } = useNodePicture()
  const telemetry = useTelemetry(assets)
  const asset = assets.find((a) => a.id === assetId) ?? null

  const title = asset ? `${asset.callsign} · Telemetry` : 'Telemetry'
  useEffect(() => {
    document.title = title
  }, [title])

  if (!asset) {
    return (
      <div className="telewin">
        <p className="inspector__empty">Waiting for the asset…</p>
      </div>
    )
  }
  const health = healthOf(asset)
  return (
    <div className="telewin">
      <aside className="inspector">
        <InspectorHead icon={<span className={`dot dot--${HEALTH_DOT[health]}`} />} name={asset.callsign} sub={`${kindLabel(asset)} · ${HEALTH_LABEL[health]}`} />
        <AssetTelemetry asset={asset} samples={telemetry.get(asset.id) ?? []} time={time} />
        <Identity transponder={asset.transponder} altIds={asset.altIds} emergency={emergencyOf(asset)} open />
      </aside>
    </div>
  )
}
