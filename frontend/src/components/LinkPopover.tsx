import { useEffect, useRef } from 'react'
import type { Link, Peer } from '../lib/useNodePicture'

/** A link setting, as the harness applies it to every node in the mesh. */
export interface Impairment {
  loss: number
  latencyMs: number
  rateBytesPerS: number
  cut: boolean
}

const PRESETS: { label: string; value: Impairment }[] = [
  { label: 'Good', value: { loss: 0, latencyMs: 0, rateBytesPerS: 0, cut: false } },
  { label: 'Lossy', value: { loss: 0.2, latencyMs: 300, rateBytesPerS: 0, cut: false } },
  { label: 'Radio', value: { loss: 0, latencyMs: 150, rateBytesPerS: 1200, cut: false } },
  { label: 'Cut', value: { loss: 0, latencyMs: 0, rateBytesPerS: 0, cut: true } },
]

const ROLE_LABEL: Record<string, string> = { asset: 'Asset', operator: 'Operator', gateway: 'Gateway' }

const same = (a: Impairment, b: Impairment) =>
  a.cut === b.cut && a.latencyMs === b.latencyMs && a.rateBytesPerS === b.rateBytesPerS && Math.abs(a.loss - b.loss) < 0.001

/** What the link is doing, in a few words. */
function describe(link: Link): string {
  const i = link.impairment
  if (i.cut) return 'Nothing crosses the link'
  const parts: string[] = []
  if (i.rateBytesPerS > 0) parts.push(`${((i.rateBytesPerS * 8) / 1000).toFixed(1)} kbps`)
  if (i.latencyMs > 0) parts.push(`${i.latencyMs} ms`)
  if (i.loss > 0) parts.push(`${Math.round(i.loss * 100)}% loss`)
  if (link.positionIntervalMs > 0) parts.push(`positions every ${Math.round(link.positionIntervalMs / 1000)} s`)
  else if (link.queued > 0) parts.push(`${link.queued} queued`)
  if (parts.length === 0) parts.push('Full speed')
  parts.push(link.syncing > 0 ? `Syncing ${link.syncing}` : 'In sync')
  if (link.rejected > 0) parts.push(`${link.rejected} rejected`)
  return parts.join(' · ')
}

interface Props {
  peers: Peer[]
  link: Link
  /** Sets the whole mesh's link, or one node's when `node` is given. */
  onSet: (impairment: Impairment, node?: string) => void
  onClose: () => void
}

/** The mesh link, behind the node badge: who is reachable, and a test harness to degrade the link. */
export default function LinkPopover({ peers, link, onSet, onClose }: Props) {
  const ref = useRef<HTMLDivElement>(null)

  useEffect(() => {
    const away = (e: PointerEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node)) onClose()
    }
    const key = (e: KeyboardEvent) => e.key === 'Escape' && onClose()
    // Next tick, so the click that opened it doesn't close it.
    const t = setTimeout(() => window.addEventListener('pointerdown', away))
    window.addEventListener('keydown', key)
    return () => {
      clearTimeout(t)
      window.removeEventListener('pointerdown', away)
      window.removeEventListener('keydown', key)
    }
  }, [onClose])

  return (
    <div className="link-popover" ref={ref} role="dialog" aria-label="Link">
      <ul className="link-popover__peers">
        {peers.map((p) => {
          const cut = link.cutNodes.includes(p.id)
          return (
            <li key={p.id}>
              <span className={`dot ${p.up ? 'dot--active' : p.revoked ? '' : 'dot--pending'}`} />
              <span>{p.id}</span>
              {/* The role its certificate gives it, not what it claims. */}
              <span className="link-popover__muted">{ROLE_LABEL[p.role] ?? p.role}</span>
              <span
                className="link-popover__muted link-popover__status"
                title={p.bridgeRejected > 0 ? 'TAK events dropped: malformed, oversized, or neither a position nor an edit' : undefined}
              >
                {p.revoked ? 'Revoked' : cut ? 'Cut off' : !p.up ? 'Unreachable' : p.via ? `Via ${p.via}` : 'Reachable'}
                {p.bridgeRejected > 0 && ` · ${p.bridgeRejected} TAK dropped`}
              </span>
              {/* Cut one node off on its own, to split the mesh, and put it back. */}
              {!p.revoked && (
                <button className="link-popover__action" onClick={() => onSet(cut ? PRESETS[0].value : PRESETS[3].value, p.id)}>
                  {cut ? 'Reconnect' : 'Cut'}
                </button>
              )}
            </li>
          )
        })}
      </ul>
      <div className="segmented segmented--fill" role="group" aria-label="Link quality">
        {PRESETS.map((p) => (
          <button key={p.label} className="btn" aria-pressed={same(link.impairment, p.value)} onClick={() => onSet(p.value)}>
            {p.label}
          </button>
        ))}
      </div>
      <div className="link-popover__muted">{describe(link)}</div>
      {link.scopeKm > 0 && (
        <div className="link-popover__muted">Showing positions within {link.scopeKm} km of this node's area</div>
      )}
    </div>
  )
}
