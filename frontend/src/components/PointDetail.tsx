import { useState } from 'react'
import type { Candidate } from '../gen/c2/v1alpha/api_pb'
import BidMeta, { BidHead } from './BidMeta'
import { bidTitle } from '../data/bids'
import type { Point } from '../data/points'
import { ago, type Track } from '../data/tracks'
import { ellipseText, plusMinus } from '../data/uncertainty'
import { DISPOSITION_VAR } from '../lib/tokens'
import { InspectorHead, Prop, RowButton, Section } from './Inspector'

interface Props {
  point: Point
  /** The track made from it, while it exists. */
  track: Track | null
  /** An order is investigating it now. */
  investigating: boolean
  time: number
  /** The assets the node says could go and look, nearest first. */
  capable: Candidate[]
  onSelect: (id: string) => void
  onInvestigate: (assetId: string) => void
  onMakeTrack: () => void
  /** Dismiss it, or take it back. */
  onDismiss: (dismissed: boolean) => void
  /** Say what it is thought to be; only for a mark an operator made. */
  onNote: ((note: string) => void) | null
}

/** The right panel for a selected point: what it is thought to be, where, and the three things to do with it. */
export default function PointDetail({ point: p, track, investigating, time, capable, onSelect, onInvestigate, onMakeTrack, onDismiss, onNote }: Props) {
  const state = p.state === 'dismissed' ? 'Dismissed' : track || p.state === 'tracked' ? 'Tracked' : investigating ? 'Investigating' : 'Open'
  return (
    <aside className="inspector">
      <InspectorHead
        icon={<span className="dot" style={{ background: DISPOSITION_VAR.unknown }} />}
        code
        name={p.name}
        sub={`${p.landingSite ? 'Landing site' : 'Point'} · ${state}`}
      >
        {p.state === 'dismissed' ? (
          <RowButton onClick={() => onDismiss(false)} title="Take it back">
            Undo
          </RowButton>
        ) : (
          <RowButton onClick={() => onDismiss(true)} title="Nothing worth keeping here">
            Dismiss
          </RowButton>
        )}
      </InspectorHead>
      <Section title="Point">
        <Prop label="Note">{onNote ? <NoteField note={p.note} onSet={onNote} /> : <span className="prop-text">{p.note || '—'}</span>}</Prop>
        <Prop label="Marked">
          {p.markedBy}
          <span className="prop-meta">{ago(time, p.at)}</span>
        </Prop>
        <Prop label="Position" mono>{`${p.lat.toFixed(5)}°, ${p.lon.toFixed(5)}°`}</Prop>
        {p.uncertainty && (
          <Prop label="Error">
            <span title={ellipseText(p.uncertainty)}>{plusMinus(p.uncertainty)}</span>
          </Prop>
        )}
        {p.landingSite ? null : track ? (
          <Prop label="Track">
            <button className="prop-link" onClick={() => onSelect(track.id)}>
              {track.name}
            </button>
          </Prop>
        ) : (
          p.state === 'open' && (
            <Prop label="Track" tone="quiet">
              <span className="prop-text">None</span>
              <RowButton onClick={onMakeTrack} title="Make a track here">
                Make track
              </RowButton>
            </Prop>
          )
        )}
      </Section>
      {/* Who could go and look, nearest first, as the node judges it. */}
      {p.state === 'open' && !track && !p.landingSite && capable.length > 0 && (
        <Section title="Investigate">
          <BidHead list={capable} />
          {capable.map((c) => (
            <button key={c.assetId} className="prop-pick" title={`Investigate with ${c.callsign}${bidTitle(c)}`} onClick={() => onInvestigate(c.assetId)}>
              {c.callsign}
              <BidMeta c={c} />
            </button>
          ))}
        </Section>
      )}
    </aside>
  )
}

/** A mark's note, typed in place: set on Enter or leaving the field, Esc puts it back. */
function NoteField({ note, onSet }: { note: string; onSet: (note: string) => void }) {
  const [draft, setDraft] = useState(note)
  const [was, setWas] = useState(note)
  if (note !== was) {
    setWas(note)
    setDraft(note)
  }
  return (
    <input
      className="prop-number prop-note"
      aria-label="Note"
      placeholder="What is it?"
      maxLength={80}
      value={draft}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={() => draft.trim() !== note && onSet(draft.trim())}
      onKeyDown={(e) => {
        if (e.key === 'Enter') e.currentTarget.blur()
        if (e.key === 'Escape') {
          setDraft(note)
          const el = e.currentTarget
          requestAnimationFrame(() => el.blur())
        }
      }}
    />
  )
}
