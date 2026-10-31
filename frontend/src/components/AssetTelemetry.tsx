import { useLayoutEffect, useState, type ReactNode } from 'react'
import { CONTINGENCY_ACTIVITY, CONTINGENCY_LABEL, drainRate, formatRuntime, POWER_LABEL, runtimeS, type Asset } from '../data/assets'
import { componentsOf, HEALTH_LABEL, healthOf } from '../data/health'
import { SENSOR_STATE_LABEL, sensorOf } from '../data/sensors'
import { ago } from '../data/tracks'
import { bandOf, type Reading } from '../data/vehicleTelemetry'
import { climbRate, reportInterval, spanLabel, windowStart, type Sample } from '../lib/useTelemetry'
import EngineDial from './EngineDial'
import FlightDisplay from './FlightDisplay'
import { Prop, Section } from './Inspector'
import { Compass, Meter, PowerBar, ReadingGauge, SignalBars, Sparkline } from './Telemetry'
import VideoTile from './VideoTile'

/** The widest a primary dial is drawn, with its readout beside it. */
const DIAL_MAX_W = 150

/** Height of a chart's plot, in pixels. */
const PLOT_H = 28

/**
 * An asset's telemetry in full, the Telemetry tab of its panel: each figure with its last ten minutes
 * as a chart, and the readings the Overview leaves out (climb, use rate, how often it reports).
 */
export default function AssetTelemetry({ asset, samples, time, trail }: { asset: Asset; samples: readonly Sample[]; time: number; trail?: string | null }) {
  const offline = healthOf(asset) === 'offline'
  const from = windowStart(samples, time)
  const series = (pick: (s: Sample) => number) => samples.map((s) => ({ t: s.t, v: pick(s) }))
  const climb = climbRate(samples)
  const interval = reportInterval(samples)
  const sensor = asset.source ? null : sensorOf(asset)
  const ap = asset.autopilot
  const window = <span className="tele__window">{spanLabel(time - from)}</span>

  return (
    <>
      {/* The flight picture first, as a cockpit puts it in front of the pilot. */}
      {asset.telemetry && <FlightPicture asset={asset} />}
      {/* Then the engine's or motors' primary gauges, as the engine display sits beside the flight display. */}
      {asset.telemetry && <PrimaryGauges readings={asset.telemetry.readings} />}
      {/* What its camera sees, as a ground station shows it beside the instruments. */}
      {asset.video && (
        <Section title="Video">
          <VideoTile key={asset.id} video={asset.video} name={asset.callsign} />
        </Section>
      )}
      <Section title="Flight" tools={window}>
        <Chart label="Altitude" value={`${Math.round(asset.alt)} m`} points={series((s) => s.alt)} from={from} to={time} unit="m" />
        <Chart label="Speed" value={`${Math.round(asset.speed)} kn`} points={series((s) => s.speed)} from={from} to={time} unit="kn" />
        {/* The heading on a dial, with the figures that go with where it is going beside it. */}
        <div className="tele__nav">
          <Compass deg={asset.heading} />
          <div className="tele__nav-props">
            <Prop label="Heading">{Math.round(asset.heading)}°</Prop>
            <Prop label="Climb">{climb === null ? '—' : `${climb > 0 ? '+' : ''}${Math.round(climb)} m/min`}</Prop>
          </div>
        </div>
        <Prop label="Position">{`${asset.lat.toFixed(5)}°, ${asset.lon.toFixed(5)}°`}</Prop>
        {/* How far back its trail on the map reaches; "Unavailable" with no gateway. */}
        {trail && (
          <Prop label="Trail" tone={trail === 'Unavailable' ? 'quiet' : undefined}>
            {trail}
          </Prop>
        )}
      </Section>

      {!asset.source && (
        <Section title="Power">
          <Chart
            label={POWER_LABEL[asset.power]}
            mark={<PowerBar source={asset.power} pct={asset.battery} stale={offline} />}
            value={`${Math.round(asset.battery)}%`}
            points={series((s) => s.level)}
            from={from}
            to={time}
            min={0}
            max={100}
            unit="%"
          />
          {/* Projected from a reading we stopped receiving, an endurance would be a guess stated as a figure. */}
          <Prop label="Endurance" tone={offline ? 'quiet' : undefined}>
            {offline ? '—' : formatRuntime(runtimeS(asset))}
          </Prop>
          <Prop label="Use">{`${(drainRate(asset) * 60).toFixed(2)}% / min`}</Prop>
        </Section>
      )}

      <Section title="Link">
        <Prop label="Last heard" tone={offline ? 'warn' : undefined}>
          <SignalBars age={time - asset.lastHeard} offline={offline} />
          {ago(time, asset.lastHeard)}
        </Prop>
        <Prop label="Reports">{interval === null ? '—' : `Every ${interval < 10 ? interval.toFixed(1) : Math.round(interval)} s`}</Prop>
        <Prop label="Received">{`${samples.length} in ${spanLabel(time - from).replace('Last ', '')}`}</Prop>
        <Prop label="Datalink" tone={offline ? 'warn' : undefined}>
          {offline ? HEALTH_LABEL.offline : 'Online'}
        </Prop>
      </Section>

      {/* Every component's state, healthy or not: the panel shows only the ones with a problem. */}
      <Section title="Health">
        {componentsOf(asset).map((c) => (
          <Prop key={c.id} label={c.name} tone={c.health === 'healthy' ? undefined : 'warn'}>
            {c.health === 'healthy' ? HEALTH_LABEL.healthy : c.message}
          </Prop>
        ))}
      </Section>

      {ap && (
        <Section title="Autopilot">
          <Prop label="Controller" tone={ap.connected ? undefined : 'warn'}>
            {ap.connected ? 'Connected' : 'No contact'}
          </Prop>
          <Prop label="Flying" tone={ap.contingency ? 'warn' : undefined}>
            {ap.contingency ? CONTINGENCY_ACTIVITY[ap.contingency] : 'Orders'}
          </Prop>
          <Prop label="If link lost">{ap.armed ? CONTINGENCY_LABEL[ap.armed] : '—'}</Prop>
        </Section>
      )}

      {sensor && (
        <Section title="Sensor">
          <Prop label={sensor.name} tone={sensor.state === 'operational' ? undefined : 'warn'}>
            {SENSOR_STATE_LABEL[sensor.state]}
          </Prop>
          <Prop label="Range" tone={sensor.state === 'off' ? 'quiet' : undefined}>
            <Meter value={sensor.state === 'off' ? 0 : sensor.rangeM} max={asset.sensorRange} warn={sensor.state === 'degraded'} />
            {`${(sensor.rangeM / 1000).toFixed(1)} of ${(asset.sensorRange / 1000).toFixed(1)} km`}
          </Prop>
        </Section>
      )}

      {/* Every reading, by system; the deep detail (electrical, air data) folded until asked for. */}
      {asset.telemetry && <ReadingGroups readings={asset.telemetry.readings} />}
    </>
  )
}

/**
 * The systems shown only on request: the deep detail an operator almost never needs. Every other
 * group is open, so the telemetry is all there at a glance.
 */
const DEEP_DETAIL = new Set(['Electrical', 'Air data'])

/** The readings by group, in the order the vehicle sends them; the deep detail starts folded. */
function ReadingGroups({ readings }: { readings: Reading[] }) {
  // The primary gauges' system already has a section of its own above; its full list is its detail.
  const primary = new Set(readings.filter((r) => r.primary).map((r) => r.group))
  const groups = new Map<string, Reading[]>()
  for (const r of readings) groups.set(r.group, [...(groups.get(r.group) ?? []), r])
  return (
    <>
      {[...groups].map(([group, rows]) => {
        const warning = rows.filter((r) => bandOf(r) === 'warning').length
        const caution = rows.filter((r) => bandOf(r) === 'caution').length
        const flag = warning ? (
          <span className="tele__flag tele__flag--warning">{warning} warning</span>
        ) : caution ? (
          <span className="tele__flag">{caution} caution</span>
        ) : null
        return (
          <Section key={group} title={primary.has(group) ? `${group} detail` : group} tools={flag} closed={DEEP_DETAIL.has(group)}>
            {rows.map((r) => (
              <Prop key={r.id} label={r.name}>
                <span className={`reading reading--${bandOf(r)}`}>
                  <ReadingGauge reading={r} />
                  <span className="reading__value">
                    {format(r)}
                    <span className="reading__unit">{r.unit}</span>
                  </span>
                </span>
              </Prop>
            ))}
          </Section>
        )
      })}
    </>
  )
}

/** A reading's figure to the precision its gauge reads: two decimals on a narrow scale, whole numbers on a wide one. */
function format(r: Reading): string {
  const span = r.max - r.min
  const text =
    span <= 10 ? r.value.toFixed(r.unit === 'V' || r.unit === 'ips' ? 2 : 1) : span <= 60 && r.unit === 'V' ? r.value.toFixed(1) : Math.round(r.value).toString()
  // A true minus, the width of a figure, rather than a hyphen.
  return text.replace('-', '−')
}

/** The flight display across the panel, at an instrument's proportions, laid out at the width it has. */
function FlightPicture({ asset }: { asset: Asset }) {
  const [box, width] = useWidth()
  return (
    <div className="tele__pfd" ref={box}>
      {width > 0 && asset.telemetry && (
        <FlightDisplay attitude={asset.telemetry.attitude} speed={asset.speed} alt={asset.alt} heading={asset.heading} width={width} />
      )}
    </div>
  )
}

/** The readings marked primary, as dials two to a row, under their system's name. */
function PrimaryGauges({ readings }: { readings: Reading[] }) {
  const [box, width] = useWidth()
  const primary = readings.filter((r) => r.primary)
  if (!primary.length) return null
  // Two dials to a row: the row's width less its 12px sides and the 8px gap between them, and no wider
  // than a dial reads well at, so a wide panel or window doesn't stretch them.
  const each = Math.min(DIAL_MAX_W, Math.floor((width - 24 - 8) / 2))
  return (
    <Section title={primary[0].group}>
      <div className="tele__dials" ref={box}>
        {width > 0 && primary.map((r) => <EngineDial key={r.id} reading={r} width={each} />)}
      </div>
    </Section>
  )
}

/** One figure and its history: label, range and value on a line, the chart under them. */
function Chart({
  label,
  value,
  mark,
  points,
  from,
  to,
  min,
  max,
  unit,
}: {
  label: string
  value: string
  mark?: ReactNode
  points: { t: number; v: number }[]
  from: number
  to: number
  min?: number
  max?: number
  unit: string
}) {
  const [plot, width] = useWidth()
  const shown = points.filter((p) => p.t >= from).map((p) => p.v)
  // The range the line spans, so its shape can be read as figures: "5,640 – 5,800 m".
  const lo = Math.min(...shown)
  const hi = Math.max(...shown)
  const range =
    shown.length > 1 && min === undefined && Math.round(lo) !== Math.round(hi)
      ? `${Math.round(lo).toLocaleString()} – ${Math.round(hi).toLocaleString()} ${unit}`
      : null
  return (
    <div className="tchart">
      <div className="tchart__head">
        <span className="tchart__label">{label}</span>
        {range && <span className="tchart__range">{range}</span>}
        <span className="tchart__value">
          {mark}
          {value}
        </span>
      </div>
      <div className="tchart__plot" ref={plot}>
        {width > 0 && <Sparkline className="spark--chart" points={points} from={from} to={to} width={width} height={PLOT_H} min={min} max={max} />}
        {shown.length < 2 && <span className="tchart__empty">Collecting…</span>}
      </div>
    </div>
  )
}

/**
 * An element's width in whole pixels, kept up to date as the panel is resized. Takes the element by
 * callback ref, so a new one (a folded section opened again) is measured afresh.
 */
function useWidth(): [(el: HTMLElement | null) => void, number] {
  const [el, setEl] = useState<HTMLElement | null>(null)
  const [width, setWidth] = useState(0)
  useLayoutEffect(() => {
    if (!el) return
    const measure = () => setWidth(Math.floor(el.clientWidth))
    measure()
    const observer = new ResizeObserver(measure)
    observer.observe(el)
    return () => observer.disconnect()
  }, [el])
  return [setEl, width]
}
