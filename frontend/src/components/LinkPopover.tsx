import { Fragment, useEffect, useRef, useState } from 'react'
import { LinkClass } from '../gen/c2/v1alpha/api_pb'
import { nodeDetail, type HeldData } from '../data/onboard'
import type { Link, Peer } from '../lib/useNodePicture'

/** A link setting, as the harness applies it to every node in the mesh. */
export interface Impairment {
  loss: number
  latencyMs: number
  rateBytesPerS: number
  cut: boolean
  /** The kind of link (MESH_DATA_PLAN.md step 3); unspecified leaves each node on its own connections' class. */
  linkClass: LinkClass
}

const PRESETS: { label: string; value: Impairment }[] = [
  { label: 'Good', value: { loss: 0, latencyMs: 0, rateBytesPerS: 0, cut: false, linkClass: LinkClass.UNSPECIFIED } },
  { label: 'Lossy', value: { loss: 0.2, latencyMs: 300, rateBytesPerS: 0, cut: false, linkClass: LinkClass.UNSPECIFIED } },
  { label: 'Radio', value: { loss: 0, latencyMs: 150, rateBytesPerS: 1200, cut: false, linkClass: LinkClass.RADIO } },
  { label: 'Cut', value: { loss: 0, latencyMs: 0, rateBytesPerS: 0, cut: true, linkClass: LinkClass.UNSPECIFIED } },
]

/** A link class as the popover says it; satcom and cellular are someone else's network. */
export function className(c: LinkClass): { text: string; outside: boolean } {
  switch (c) {
    case LinkClass.RADIO:
      return { text: 'radio', outside: false }
    case LinkClass.SATCOM:
      return { text: 'satcom (outside network)', outside: true }
    case LinkClass.CELLULAR:
      return { text: 'cellular (outside network)', outside: true }
    default:
      return { text: 'cable', outside: false }
  }
}

const ROLE_LABEL: Record<string, string> = { asset: 'Asset', operator: 'Operator', gateway: 'Gateway' }

const same = (a: Impairment, b: Impairment) =>
  a.cut === b.cut && a.latencyMs === b.latencyMs && a.rateBytesPerS === b.rateBytesPerS && a.linkClass === b.linkClass && Math.abs(a.loss - b.loss) < 0.001

/** What the link is doing, in a few words. */
function describe(link: Link): string {
  const i = link.impairment
  if (i.cut) return 'Nothing crosses the link'
  // This node's own class first: what it may carry follows from it.
  const parts: string[] = [className(link.linkClass).text]
  if (i.rateBytesPerS > 0) parts.push(`${((i.rateBytesPerS * 8) / 1000).toFixed(1)} kbps`)
  if (i.latencyMs > 0) parts.push(`${i.latencyMs} ms`)
  if (i.loss > 0) parts.push(`${Math.round(i.loss * 100)}% loss`)
  if (link.positionIntervalMs > 0) parts.push(`positions every ${Math.round(link.positionIntervalMs / 1000)} s`)
  else if (link.queued > 0) parts.push(`${link.queued} queued`)
  if (parts.length === 1) parts.push('Full speed')
  parts.push(link.syncing > 0 ? `Syncing ${link.syncing}` : 'In sync')
  if (link.rejected > 0) parts.push(`${link.rejected} rejected`)
  return parts.join(' · ')
}

interface Props {
  peers: Peer[]
  link: Link
  /** What each node holds and is, by node id (MESH_DATA_PLAN.md step 4). */
  held: Map<string, HeldData>
  /** Sets the whole mesh's link, or one node's when `node` is given. */
  onSet: (impairment: Impairment, node?: string) => void
  onClose: () => void
}

/** The mesh link, behind the node badge: who is reachable, and a test harness to degrade the link. */
export default function LinkPopover({ peers, link, held, onSet, onClose }: Props) {
  const ref = useRef<HTMLDivElement>(null)
  // The node whose detail line is open: one at a time.
  const [open, setOpen] = useState<string | null>(null)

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
          const h = held.get(p.id)
          const detail = h ? nodeDetail(h) : ''
          return (
            <Fragment key={p.id}>
            <li>
              <span className={`dot ${p.up ? 'dot--active' : p.revoked ? '' : 'dot--pending'}`} />
              {/* What the node is and holds, in a line under it (MESH_DATA_PLAN.md step 4). */}
              <button
                className="link-popover__node"
                aria-expanded={open === p.id}
                disabled={!detail}
                title={detail ? undefined : 'Says nothing of what it holds'}
                onClick={() => setOpen(open === p.id ? null : p.id)}
              >
                {p.id}
              </button>
              {/* The role its certificate gives it, not what it claims. */}
              <span className="link-popover__muted">{ROLE_LABEL[p.role] ?? p.role}</span>
              <span
                className="link-popover__muted link-popover__status"
                title={p.bridgeRejected > 0 ? 'TAK events dropped: malformed, oversized, or neither a position nor an edit' : undefined}
              >
                {p.revoked ? 'Revoked' : cut ? 'Cut off' : !p.up ? 'Unreachable' : p.via ? `Via ${p.via}` : 'Reachable'}
                {p.up && !cut && !p.revoked && (
                  <span className={className(p.linkClass).outside ? 'link-popover__outside' : undefined}> · {className(p.linkClass).text}</span>
                )}
                {p.bridgeRejected > 0 && ` · ${p.bridgeRejected} TAK dropped`}
              </span>
              {/* Cut one node off on its own, to split the mesh, and put it back. */}
              {!p.revoked && (
                <button className="link-popover__action" onClick={() => onSet(cut ? PRESETS[0].value : PRESETS[3].value, p.id)}>
                  {cut ? 'Reconnect' : 'Cut'}
                </button>
              )}
            </li>
            {open === p.id && detail && <li className="link-popover__detail">{detail}</li>}
            </Fragment>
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
