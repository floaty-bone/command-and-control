import type { AlertLevel } from '../data/alerts'
import type { ZoneKind } from '../data/zones'
import { ALERT_VAR } from '../lib/tokens'

// The map's zone line styles in miniature (MapView's zoneStyle): keep-in solid, keep-out dashed,
// watch dotted, loiter dash-dot. White like the map, or the alert's colour while it's alerting.
const DASH: Record<ZoneKind, string | undefined> = {
  keepIn: undefined,
  keepOut: '3 2',
  watch: '1 1.6',
  loiter: '4 1.5 1 1.5',
}

export default function ZoneGlyph({ kind, level }: { kind: ZoneKind; level: AlertLevel | null }) {
  return (
    <svg className="zone-glyph" viewBox="0 0 14 14" aria-hidden="true">
      <rect
        x="1.75"
        y="1.75"
        width="10.5"
        height="10.5"
        rx="2.5"
        strokeDasharray={DASH[kind]}
        style={{ stroke: level ? ALERT_VAR[level] : 'var(--text-secondary)' }}
      />
    </svg>
  )
}
