import { ageText, sourceState, stateText, type LayerItem, type Source } from '../data/sources'
import { InspectorHead, Prop, RowButton, Section } from './Inspector'

/** The right panel for an outside source: where it comes from, how it is doing, under which licence. */
export function SourceDetail({ source: s, time, ticked, onToggle }: { source: Source; time: number; ticked: ReadonlySet<string>; onToggle: (key: string) => void }) {
  const st = sourceState(s, time)
  const state = st === 'stale' ? 'Stale' : st === 'ok' ? 'Working' : (stateText(st) ?? '—')
  const every = s.everyS >= 86_400 ? `${s.everyS / 86_400} d` : s.everyS >= 3600 ? `${s.everyS / 3600} h` : `${Math.round(s.everyS / 60)} min`
  return (
    <aside className="inspector">
      <InspectorHead icon={<span className="dot" style={{ background: 'var(--text-tertiary)' }} />} name={s.name} sub={`Source · ${s.group}`} />
      <Section title="Source">
        <Prop label="State" tone={st === 'ok' ? undefined : 'warn'}>
          {state}
          {s.fetchedAt > 0 && <span className="prop-meta">{ageText(time - s.fetchedAt)} ago</span>}
        </Prop>
        {s.error && (
          <Prop label="Why" wrap>
            <span className="prop-text">{s.error}</span>
          </Prop>
        )}
        <Prop label="Items">{s.itemCount.toLocaleString()}</Prop>
        <Prop label="Fetched">{`Every ${every} · ${s.shape === 'live' ? 'live' : 'snapshot'}`}</Prop>
        <Prop label="From" wrap>
          <span className="prop-text" title={s.url}>
            {host(s.url)}
          </span>
          <span className="prop-meta">{s.format}</span>
        </Prop>
        {s.keyEnv && <Prop label="Key">{s.keyEnv}</Prop>}
        <Prop label="Licence" wrap>
          <span className="prop-text">{s.licence}</span>
        </Prop>
        <Prop label="Credit" wrap>
          <span className="prop-text">{s.attribution}</span>
        </Prop>
      </Section>
      <Section title="Layers">
        {s.layers.map((l) => (
          <Prop key={l.key} label={l.name}>
            <span className="prop-text">{l.count.toLocaleString()}</span>
            <RowButton onClick={() => onToggle(l.key)} title={ticked.has(l.key) ? 'Stop drawing it' : 'Draw it on the map'}>
              {ticked.has(l.key) ? 'Hide' : 'Show'}
            </RowButton>
          </Prop>
        ))}
      </Section>
    </aside>
  )
}

/** The right panel for one item of an outside layer: what the source says it is, and what can be made of it. */
export function FeatureDetail({
  item,
  source,
  time,
  onSelect,
  onMarkPoint,
  onZoneAround,
}: {
  item: LayerItem
  source: Source | null
  time: number
  onSelect: (id: string) => void
  onMarkPoint: () => void
  onZoneAround: () => void
}) {
  const layer = source?.layers.find((l) => l.key === item.layer)
  const [lat, lon] = item.coords[0] ?? [0, 0]
  return (
    <aside className="inspector">
      <InspectorHead
        icon={<span className="dot" style={{ background: 'var(--text-tertiary)' }} />}
        name={item.name || layer?.name || item.kind}
        sub={layer ? `${layer.name} · ${source?.name}` : (source?.name ?? 'Outside source')}
      >
        <RowButton onClick={onMarkPoint} title="Mark a point of interest here">
          Mark
        </RowButton>
        <RowButton onClick={onZoneAround} title="Draw a keep-out zone round it">
          Zone
        </RowButton>
      </InspectorHead>
      <Section title={layer?.name ?? 'Item'}>
        {item.tags.map(([k, v]) => (
          <Prop key={k} label={k} wrap>
            {/^https?:\/\//.test(v) ? (
              <a className="prop-link" href={v} target="_blank" rel="noreferrer noopener">
                {host(v)}
              </a>
            ) : (
              <span className="prop-text">{v}</span>
            )}
          </Prop>
        ))}
        <Prop label="Position">{`${lat.toFixed(5)}°, ${lon.toFixed(5)}°`}</Prop>
        {item.at > 0 && (
          <Prop label="Seen">
            {ageText(time - item.at) === 'now' ? 'Now' : `${ageText(time - item.at)} ago`}
          </Prop>
        )}
        {source && (
          <Prop label="Source">
            <button className="prop-link" onClick={() => onSelect(source.id)}>
              {source.attribution || source.name}
            </button>
            <span className="prop-meta">{source.licence}</span>
          </Prop>
        )}
      </Section>
    </aside>
  )
}

function host(url: string): string {
  try {
    return new URL(url).host
  } catch {
    return url
  }
}
