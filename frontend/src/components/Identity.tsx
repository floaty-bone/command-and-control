import { ALT_ID_LABEL, icao, IFF_FORGET_S, IFF_FRESH_S, SQUAWK_MEANING, squawk, type AltId, type Emergency, type Transponder } from '../data/identity'
import { ago } from '../data/tracks'
import { Prop, Section } from './Inspector'

const REPLY_LABEL = { correct: 'Valid', incorrect: 'Failed', none: 'No reply' } as const

/**
 * Who it is beyond its name (IDENTITY_PLAN): its transponder's codes, then every other name it goes by. An asset's
 * are its own; a track's are what an interrogator last heard, with who asked and how long ago. Nothing when it has
 * neither. Folded unless `open`: an operator looks it up, rather than reads it every time.
 */
export default function Identity({
  transponder: t,
  altIds = [],
  open,
  time,
  nameOf = (id) => id,
  emergency,
}: {
  transponder?: Transponder
  altIds?: AltId[]
  /** In an emergency (IDENTITY_PLAN step 4): said first, and open whatever the fold. */
  emergency?: Emergency | null
  open?: boolean
  /** Simulation clock, for how old a reply is: only a track's need it. */
  time?: number
  /** The callsign of the asset that asked. */
  nameOf?: (id: string) => string
}) {
  if (!t && !altIds.length && !emergency) return null
  const age = t?.asked && time !== undefined ? time - t.asked.at : undefined
  // Past five minutes the verdict means nothing; the codes stay.
  const reply = age !== undefined && age > IFF_FORGET_S ? undefined : t?.mode5?.reply
  return (
    <Section title="Identity" closed={!open && !emergency}>
      {emergency && (
        <Prop label="Emergency" tone="alarm">
          {emergency.code !== undefined ? `${squawk(emergency.code)} · ${SQUAWK_MEANING[emergency.code]}` : emergency.declared ? 'Declared' : 'Reported'}
        </Prop>
      )}
      {t?.mode5 && (t.asked ? (
        <Prop label="Mode 5" tone={reply === 'incorrect' ? 'warn' : !reply || reply === 'none' ? 'quiet' : undefined}>
          {reply ? REPLY_LABEL[reply] : '—'}
          {reply === 'correct' && ` · platform ${t.mode5.platformId}`}
        </Prop>
      ) : (
        <Prop label="Mode 5">Platform {t.mode5.platformId}</Prop>
      ))}
      {t?.mode3 !== undefined ? <Prop label="Mode 3/A" tone={SQUAWK_MEANING[t.mode3] ? 'alarm' : undefined}>{squawk(t.mode3)}</Prop> : t?.asked && <Prop label="Mode 3/A" tone="quiet">No reply</Prop>}
      {t?.modeS && <Prop label="Mode S">{icao(t.modeS.address)}</Prop>}
      {t?.modeS?.flightId && <Prop label="Flight ID">{t.modeS.flightId}</Prop>}
      {t?.asked && age !== undefined && (
        <Prop label="Asked" tone={age > IFF_FRESH_S ? 'quiet' : undefined}>
          {nameOf(t.asked.by)} · {ago(time!, t.asked.at)}
        </Prop>
      )}
      {altIds.map((a) => (
        <Prop key={`${a.type}-${a.id}`} label={ALT_ID_LABEL[a.type]}>
          {a.id}
        </Prop>
      ))}
    </Section>
  )
}
