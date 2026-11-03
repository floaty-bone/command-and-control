import { ALT_ID_LABEL, icao, squawk, type AltId, type Transponder } from '../data/identity'
import { Prop, Section } from './Inspector'

/**
 * Who it is beyond its name (IDENTITY_PLAN step 1): its transponder's codes, then every other name it goes by.
 * Nothing when it has neither. Folded unless `open`: an operator looks it up, rather than reads it every time.
 */
export default function Identity({ transponder: t, altIds = [], open }: { transponder?: Transponder; altIds?: AltId[]; open?: boolean }) {
  if (!t && !altIds.length) return null
  return (
    <Section title="Identity" closed={!open}>
      {t?.mode3 !== undefined && <Prop label="Mode 3/A">{squawk(t.mode3)}</Prop>}
      {t?.mode5 && <Prop label="Mode 5">Platform {t.mode5.platformId}</Prop>}
      {t?.modeS && (
        <Prop label="Mode S">
          {icao(t.modeS.address)}
          {t.modeS.flightId && ` · ${t.modeS.flightId}`}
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
