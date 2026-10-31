import type { AlertLevel } from '../data/alerts'
import type { ZoneKind } from '../data/zones'
import { ALERT_VAR } from '../lib/tokens'

// The map's zone line styles in miniature (MapView's zoneStyle): keep-in solid, keep-out dashed,
// watch dotted, loiter dash-dot. White like the map, or the alert's colour while it's alerting.
const DASH: Record<ZoneKind, string | undefined> = {
  keepIn: undefined,
  keepOut: '2 1',
  watch: '1 1',
  loiter: '3 1 1 1',
}

export default function ZoneGlyph({ kind, level }: { kind: ZoneKind; level: AlertLevel | null }) {
  // A 1px square on half-pixel edges, so it lands on whole pixels like the rest of the indicators.
  return (
    <svg className="zone-glyph" viewBox="0 0 12 12" aria-hidden="true">
      <rect
        x="1.5"
        y="1.5"
        width="9"
        height="9"
        strokeDasharray={DASH[kind]}
        style={{ stroke: level ? ALERT_VAR[level] : 'var(--text-secondary)' }}
      />
    </svg>
  )
}
