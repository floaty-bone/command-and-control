import { useEffect, useRef, useState } from 'react'
import type { Asset } from '../data/assets'
import { problemsOf } from '../data/attention'
import { HEALTH_DOT, HEALTH_LABEL, healthOf } from '../data/health'
import { activity, taskFor, type Task } from '../data/tasks'
import { membersOf, TEAM_NAME_MAX, teamHealth, teamOf, type Team } from '../data/teams'
import { InspectorHead, Prop, RowButton, Section, Tool, TrashIcon } from './Inspector'
import Select from './Select'

interface Props {
  team: Team
  teams: Team[]
  assets: Asset[]
  tasks: Task[]
  time: number
  onSelect: (id: string) => void
  onRename: (name: string) => void
  /** The members as they should be now. */
  onSetMembers: (memberIds: string[]) => void
  onDisband: () => void
  /** Set by a context-menu pick or a new team: focus the name, or open the disband confirmation. */
  intent: { type: 'rename' | 'delete'; n: number } | null
}

const typing = (e: KeyboardEvent) => e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement

/**
 * The right panel for a selected team: its members' problems in one place first, as an asset's panel
 * puts its own, then who is in it and what each is doing, each one click from its own panel. Mounted
 * per team and per menu request, like a zone's, so a name draft never carries over.
 */
export default function TeamDetail({ team, teams, assets, tasks, time, onSelect, onRename, onSetMembers, onDisband, intent }: Props) {
  const [name, setName] = useState(team.name)
  const [confirming, setConfirming] = useState(intent?.type === 'delete')
  const nameField = useRef<HTMLInputElement>(null)
  useEffect(() => {
    if (intent?.type !== 'rename') return
    nameField.current?.focus()
    nameField.current?.select()
  }, [intent])
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (typing(e)) return
      if (!confirming && e.key === 'Delete') setConfirming(true)
      else if (confirming && e.key === 'Enter') onDisband()
      else if (confirming && e.key === 'Escape') setConfirming(false)
      else return
      e.preventDefault()
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [confirming, onDisband])

  const members = membersOf(team, assets)
  const health = teamHealth(members)
  // Every member's problems, said with whose they are, warnings first.
  const problems = members
    .flatMap((a) => problemsOf(a, time).map((p) => ({ ...p, who: a.callsign, key: `${a.id}:${p.id}` })))
    .sort((a, b) => (a.level === b.level ? 0 : a.level === 'warning' ? -1 : 1))
  // Assets it could take: any not already in a team. Taking one from another team is the asset's own menu.
  const free = assets.filter((a) => !teamOf(teams, a.id) && !a.source)

  const commit = () => {
    const next = name.trim()
    if (next && next !== team.name) onRename(next)
    else setName(team.name)
  }

  return (
    <aside className="inspector">
      <InspectorHead
        icon={<span className={`dot dot--${HEALTH_DOT[health]}`} />}
        name={team.name}
        sub={`Team · ${members.length} ${members.length === 1 ? 'asset' : 'assets'}`}
      >
        <Tool label="Disband team (Del)" danger pressed={confirming} onClick={() => setConfirming(!confirming)}>
          <TrashIcon />
        </Tool>
      </InspectorHead>
      {confirming && (
        <div className="inspector__strip inspector__strip--danger" role="alertdialog" aria-label="Disband team">
          <span className="inspector__strip-text">
            Disband <strong>{team.name}</strong>? Its assets stay as they are.
          </span>
          <RowButton onClick={() => setConfirming(false)} title="Keep it (Esc)">
            Cancel
          </RowButton>
          <button className="btn prop-button prop-button--danger" title="Disband (Enter)" onClick={onDisband}>
            Disband
          </button>
        </div>
      )}

      {problems.length > 0 && (
        <div className="attention" role="status">
          {problems.map((p) => (
            <div key={p.key} className={`attention__row attention__row--${p.level}`}>
              <span className="attention__mark" />
              <span className="attention__what">
                {p.who} <span className="attention__sub">{p.what}</span>
              </span>
              <span className="attention__detail">{p.detail}</span>
            </div>
          ))}
        </div>
      )}

      <Section title="Team">
        <Prop label="Name">
          <input
            id="team-name"
            ref={nameField}
            className="field"
            aria-label="Name"
            value={name}
            maxLength={TEAM_NAME_MAX}
            spellCheck={false}
            onChange={(e) => setName(e.target.value)}
            onBlur={commit}
            onKeyDown={(e) => {
              if (e.key === 'Enter') e.currentTarget.blur()
              if (e.key === 'Escape') {
                setName(team.name)
                e.currentTarget.blur()
              }
            }}
          />
        </Prop>
        <Prop label="Health">{HEALTH_LABEL[health]}</Prop>
      </Section>

      <Section title="Members">
        {members.length ? (
          members.map((a) => {
            const h = healthOf(a)
            return (
              <div key={a.id} className="team-member">
                <button className="prop-pick team-member__pick" onClick={() => onSelect(a.id)}>
                  <span className={`dot dot--${HEALTH_DOT[h]}`} />
                  {a.callsign}
                  <span className="prop-meta">{h === 'offline' ? HEALTH_LABEL.offline : activity(a, taskFor(tasks, a.id))}</span>
                </button>
                <button
                  className="team-member__remove"
                  aria-label={`Take ${a.callsign} out of ${team.name}`}
                  title="Take out of the team"
                  onClick={() => onSetMembers(team.memberIds.filter((id) => id !== a.id))}
                >
                  <svg width="8" height="8" viewBox="0 0 8 8" aria-hidden="true">
                    <path d="M1 1l6 6M7 1L1 7" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" />
                  </svg>
                </button>
              </div>
            )
          })
        ) : (
          <p className="prop-empty">No assets yet</p>
        )}
        {free.length > 0 && (
          <Prop label="Add">
            <Select
              id="team-add"
              value=""
              options={[{ value: '', label: 'Asset…' }, ...free.map((a) => ({ value: a.id, label: a.callsign }))]}
              onChange={(id) => id && onSetMembers([...team.memberIds, id])}
            />
          </Prop>
        )}
      </Section>
    </aside>
  )
}
