import { ageText, fetcherText, isOld, madeAt, runName, sizeText, sourceState, stateText, tierText, type LayerItem, type Source } from '../data/sources'
import type { HeldData } from '../data/onboard'
import { clockTime } from '../data/when'
import { InspectorHead, Prop, RowButton, Section } from './Inspector'

/** The right panel for an outside source: where it comes from, how it is doing, under which licence. */
export function SourceDetail({
  source: s,
  time,
  ticked,
  onToggle,
  held,
  selfNode,
  onOnboard,
}: {
  source: Source
  time: number
  ticked: ReadonlySet<string>
  onToggle: (key: string) => void
  /** What every node holds on board, by node id. */
  held: ReadonlyMap<string, HeldData>
  /** The node this page is on: its count of copies is the one shown. */
  selfNode: string
  /** Switches it on or off on board, for every node. */
  onOnboard: (on: boolean) => void
}) {
  const st = sourceState(s, time)
  const old = isOld(s, time)
  const tier = tierText(s)
  const state = st === 'stale' ? 'Stale' : st === 'ok' ? (old ? (s.tier === 'perishable' ? 'Old' : 'Out of date') : 'Working') : (stateText(st) ?? '—')
  // How old its newest data is: a model's run, else its last fetch.
  const made = madeAt(s)
  const every = s.everyS >= 86_400 ? `${s.everyS / 86_400} d` : s.everyS >= 3600 ? `${s.everyS / 3600} h` : `${Math.round(s.everyS / 60)} min`
  return (
    <aside className="inspector">
      <InspectorHead icon={<span className="dot" style={{ background: 'var(--text-tertiary)' }} />} name={s.name} sub={`Source · ${s.group}`} />
      <Section title="Source">
        {tier && (
          <Prop label="Tier">
            {tier.tier}
            {tier.rule && <span className="prop-meta">{tier.rule}</span>}
          </Prop>
        )}
        {s.edition && (
          <Prop label="Edition" wrap>
            <span className="prop-text" title={`Revision ${s.edition.revision}, signed by ${s.edition.madeBy}: ${s.edition.sheets} sheets, made from ${s.edition.inputs} published files`}>
              {`${s.edition.version} r${s.edition.revision}`}
            </span>
            <span className="prop-meta">{`signed ${s.edition.madeBy}`}</span>
          </Prop>
        )}
        <Prop label="State" tone={st === 'ok' && !old ? undefined : 'warn'}>
          {state}
          {made > 0 && <span className="prop-meta">{ageText(time - made) === 'now' ? 'now' : `${ageText(time - made)} ago`}</span>}
        </Prop>
        {s.error && (
          <Prop label="Why" wrap>
            <span className="prop-text">{s.error}</span>
          </Prop>
        )}
        {s.shape !== 'grid' && <Prop label="Items">{s.itemCount.toLocaleString()}</Prop>}
        <Prop label="Fetched">{s.terrain ? 'Once a square' : `Every ${every} · ${s.shape === 'live' ? 'live' : s.shape === 'grid' ? 'each run' : 'snapshot'}`}</Prop>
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
      {s.weather && <RunSection source={s} time={time} />}
      {s.terrain && (
        <Section title="Terrain">
          <Prop label="Squares">
            {`${s.terrain.squares.toLocaleString()} × 0.25°`}
            <span className="prop-meta">{`${Math.round(s.terrain.spacingDeg * 3600)}″ · ${Math.round(s.terrain.spacingDeg * 111_000)} m`}</span>
          </Prop>
          <Prop label="Size">{sizeText(s.terrain.bytes)}</Prop>
          {s.terrain.store?.regions.map((r) => (
            <Prop key={r.name} label="Held" wrap>
              <span className="prop-text">{r.name}</span>
              <span className="prop-meta">{`${r.held.toLocaleString()} / ${r.wanted.toLocaleString()} tiles · ${sizeText(r.bytes)}`}</span>
            </Prop>
          ))}
          {s.terrain.store && (
            <Prop label="Elsewhere">
              {`${s.terrain.store.otherTiles.toLocaleString()} tiles`}
              {s.terrain.store.otherTiles > 0 && <span className="prop-meta">{sizeText(s.terrain.store.otherBytes)}</span>}
            </Prop>
          )}
        </Section>
      )}
      <OnBoardSection source={s} time={time} held={held} selfNode={selfNode} onOnboard={onOnboard} />
      {s.layers.length > 0 && (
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
      )}
    </aside>
  )
}

/**
 * Who holds it on board (WEATHER_PLAN.md step 3): the roles its file names, the switch that turns it off for every
 * node, which node fetches it and which hold it.
 */
function OnBoardSection({ source: s, time, held, selfNode, onOnboard }: { source: Source; time: number; held: ReadonlyMap<string, HeldData>; selfNode: string; onOnboard: (on: boolean) => void }) {
  const fetch = fetcherText(s, time, (t) => clockTime(t, time).slice(0, -3))
  // Whole copies of what this page's node holds for, as it counts them (MESH_DATA_PLAN.md step 5).
  const mine = held.get(selfNode)?.sources.find((x) => x.sourceId === s.id)
  const copies = mine?.critical && mine.copies ? mine.copies : null
  const holders = [...held.values()]
    .filter((h) => h.sources.some((x) => x.sourceId === s.id && x.held > 0))
    .map((h) => h.node)
    .sort()
  const next = [...held.values()]
    .flatMap((h) => h.sources.filter((x) => x.sourceId === s.id && x.nextEdition).map((x) => ({ node: h.node, s: x })))
    .sort((a, b) => a.node.localeCompare(b.node))
  const roles = s.onboard.includes('asset') ? (s.onboard.includes('operator') ? 'Assets · operators' : 'Assets') : 'Operators, as they look'
  return (
    <Section title="On board">
      <Prop label="Held by" tone={s.onboardOff ? 'quiet' : undefined}>
        {s.onboardOff ? 'Off' : roles}
        {s.onboard.length > 0 && (
          <RowButton onClick={() => onOnboard(s.onboardOff)} title={s.onboardOff ? 'Hold it on board again, on every node' : 'Stop holding it on board, on every node: what is held goes at its next run'}>
            {s.onboardOff ? 'On' : 'Off'}
          </RowButton>
        )}
      </Prop>
      {fetch && (
        <Prop label="Fetched by" tone={fetch.cutOff ? 'quiet' : undefined}>
          {s.fetcher}
          {fetch.meta && <span className="prop-meta">{fetch.meta}</span>}
        </Prop>
      )}
      {copies && mine && mine.held > 0 && (
        <Prop label="Copies" tone={copies.length < 2 ? 'warn' : undefined}>
          <span title={`Nodes holding every square ${selfNode} holds for, of the edition in force: assets' nodes aren't counted`}>
            {copies.length}
          </span>
          {copies.length > 0 && <span className="prop-meta">{copies.join(', ')}</span>}
        </Prop>
      )}
      {holders.length > 0 && (
        <Prop label="Nodes" wrap>
          <span className="prop-text">{holders.join(' · ')}</span>
        </Prop>
      )}
      {next.map(({ node, s: h }) => (
        // CRITICAL_DATA_PLAN.md step 4: a node loading the next edition keeps the one in force until it holds it whole.
        <Prop key={node} label="Next" wrap>
          <span className="prop-text" title={`${node} keeps ${h.edition || 'the edition in force'} until it holds this one whole and it takes effect`}>
            {h.nextEdition}
          </span>
          <span className="prop-meta">{`loading ${h.nextPercent}% · ${node}`}</span>
        </Prop>
      ))}
    </Section>
  )
}

/** A model's run as the gateway holds it: which, how far ahead, over how much of the world, and how big. */
function RunSection({ source: s, time }: { source: Source; time: number }) {
  const w = s.weather!
  const squares = new Set(w.tiles.filter((t) => !t.overview).map((t) => `${t.lat0},${t.lon0}`)).size
  const last = w.steps.length ? w.steps[w.steps.length - 1] : 0
  const gap = w.steps.length > 1 ? w.steps[1] - w.steps[0] : 0
  return (
    <Section title="Run">
      <Prop label="Run">
        {`${w.model} ${runName(w.runMs)}`}
        <span className="prop-meta">{`${ageText(time - w.runAt)} ago`}</span>
      </Prop>
      <Prop label="Ahead">
        {`To +${last} h`}
        <span className="prop-meta">{w.pending > 0 ? `${w.pending} h to come` : gap === 1 ? 'hourly first' : gap ? `every ${gap} h` : ''}</span>
      </Prop>
      <Prop label="Covers">
        {`${squares} × 5°`}
        <span className="prop-meta">{w.tiles.some((t) => t.overview) ? '+ world at 1°' : ''}</span>
      </Prop>
      <Prop label="Levels" wrap>
        <span className="prop-text">{`${w.levels.join(' · ')} hPa`}</span>
      </Prop>
      <Prop label="Fields" wrap>
        <span className="prop-text">{w.fields.join(' · ')}</span>
      </Prop>
      <Prop label="Size">
        {sizeText(w.bytes)}
        <span className="prop-meta">{`${w.tiles.length} tiles`}</span>
      </Prop>
    </Section>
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
        <Prop label="Position" mono>{`${lat.toFixed(5)}°, ${lon.toFixed(5)}°`}</Prop>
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
