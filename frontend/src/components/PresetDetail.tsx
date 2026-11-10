import { AUTO, BUILTIN, changes, choosePreset, presetPlan, withPlan, type RouteTable, type SavedPreset } from '../data/route'
import { InspectorHead, Prop, Section, Tool, TrashIcon } from './Inspector'
import Select from './Select'
import SettingsGrid from './SettingsGrid'

const NAME_MAX = 40

interface Props {
  /** The selected row: a built-in preset's (`route-preset:range`) or a saved one's entity id. */
  id: string
  table: RouteTable
  saved: SavedPreset[]
  /** Publishes a saved preset's new name, base or settings, which every node then sees. */
  onPublish: (p: SavedPreset) => void
  /** Makes an editable copy of this preset, and selects it. */
  onDuplicate: () => void
  onDelete: (x: number, y: number) => void
}

const RouteGlyph = () => (
  <svg className="preset-glyph" width="12" height="12" viewBox="0 0 10 10" aria-hidden="true">
    <path d="M1.5 8.5 4 3l2.5 3.5L8.5 1.5" fill="none" stroke="currentColor" strokeWidth="1" />
  </svg>
)

const CopyIcon = () => (
  <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
    <path d="M4 4h6.5v6.5H4zM2 8V1.5h6.5" fill="none" stroke="currentColor" strokeWidth="1.1" />
  </svg>
)

/**
 * A route preset in the inspector (ROUTE_PLANNING_PLAN step 5.1): its settings grid. A built-in one only reads,
 * and Duplicate makes an editable copy; a saved one is edited where it is read, each change shared at once.
 */
export default function PresetDetail({ id, table, saved, onPublish, onDuplicate, onDelete }: Props) {
  const mine = saved.find((p) => p.id === id)
  const builtin = id.startsWith(BUILTIN) ? id.slice(BUILTIN.length) : null
  const info = table.presets.find((p) => p.id === builtin)
  const duplicate = (
    <Tool label="Duplicate: an editable copy" onClick={onDuplicate}>
      <CopyIcon />
    </Tool>
  )

  if (builtin === AUTO) {
    // Not a preset of values but the rule a new order is planned by (choice 1).
    return (
      <aside className="inspector">
        <InspectorHead icon={<RouteGlyph />} name="Auto" sub="Built-in · every new order" />
        <Section title="Picks">
          <Prop label="In the clear">{table.presets.find((p) => p.id === 'range')?.name ?? 'Range'}</Prop>
          <Prop label="Contested">{table.presets.find((p) => p.id === 'contested')?.name ?? 'Contested'}</Prop>
          <Prop label="When" wrap>
            <span className="prop-text">A marked threat’s reach plus its threat buffer, or a hostile keep-out, lies on the direct line</span>
          </Prop>
        </Section>
      </aside>
    )
  }

  if (info) {
    return (
      <aside className="inspector">
        <InspectorHead icon={<RouteGlyph />} name={info.name} sub="Built-in · read only">
          {duplicate}
        </InspectorHead>
        <Section title="Preset">
          <Prop label="For" wrap>
            <span className="prop-text">{info.meaning}</span>
          </Prop>
        </Section>
        <Section title="Settings">
          <SettingsGrid plan={{ preset: info.id, settings: {}, choices: {} }} table={table} saved={[]} />
        </Section>
      </aside>
    )
  }

  if (!mine) return <aside className="inspector"><p className="inspector__empty">This preset was deleted.</p></aside>
  const plan = presetPlan(mine)
  const n = changes(plan)
  return (
    <aside className="inspector">
      <InspectorHead
        icon={<RouteGlyph />}
        name={mine.name}
        sub={`Saved · ${n} ${n === 1 ? 'setting' : 'settings'} set`}
        rename={{ max: NAME_MAX, onRename: (name) => onPublish({ ...mine, name }) }}
      >
        {duplicate}
        <Tool
          label="Delete preset"
          danger
          onClick={(e) => {
            const r = e.currentTarget.getBoundingClientRect()
            onDelete(r.right - 220, r.bottom + 4)
          }}
        >
          <TrashIcon />
        </Tool>
      </InspectorHead>
      <Section title="Preset">
        <Prop label="Base">
          <Select
            id="preset-base"
            title="The built-in preset it changes: what it doesn't set is that one's"
            value={mine.base}
            options={table.presets.map((p) => ({ value: p.id, label: p.name }))}
            onChange={(base) => onPublish(withPlan(mine, choosePreset(plan, base, table, [])))}
          />
        </Prop>
      </Section>
      <Section title="Settings">
        <SettingsGrid plan={plan} table={table} saved={[]} onChange={(p) => onPublish(withPlan(mine, p))} />
      </Section>
    </aside>
  )
}
