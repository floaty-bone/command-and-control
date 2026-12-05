import type { AlertLevel } from '../data/alerts'
import type { ZoneKind } from '../data/zones'
import { ALERT_VAR, ZONE_KIND_COLOR } from '../lib/tokens'

// The map's zone in miniature: a faint square of the kind's colour with a hairline edge (MapView's zones), the edge
// in the alert's colour while it's alerting.
export default function ZoneGlyph({ kind, level }: { kind: ZoneKind; level: AlertLevel | null }) {
  // A 1px square on half-pixel edges, so it lands on whole pixels like the rest of the indicators.
  return (
    <svg className="zone-glyph" viewBox="0 0 12 12" aria-hidden="true">
      <rect
        x="1.5"
        y="1.5"
        width="9"
        height="9"
        style={{ stroke: level ? ALERT_VAR[level] : ZONE_KIND_COLOR[kind], fill: ZONE_KIND_COLOR[kind], fillOpacity: 0.15 }}
      />
    </svg>
  )
}
