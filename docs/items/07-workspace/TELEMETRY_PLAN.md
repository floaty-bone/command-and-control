# Detailed telemetry

An asset's full telemetry, read the way a glass cockpit reads it: the flight picture first (attitude, speed,
altitude, heading, vertical speed, as a Boeing 737's primary flight display lays them out), the engine's or
motors' primary gauges next (as its EICAS does), and every other system's readings after them, folded until
asked for. It is opened rarely and only on purpose, so it lives in the asset panel's Telemetry tab, and can open
as its own window to sit on another screen of a multi-monitor station.

The look is the glass cockpit's, which happens to be Ableton's: a dark field, thin white symbols, one colour per
meaning. Amber is caution and red is warning, as on an EICAS; nothing else is coloured.

## Design

**What an asset reports.** A new `Telemetry` component on the entity: its `Attitude` (pitch, roll, vertical
speed) and a list of `Reading`s. A reading is one gauge: id, group ("Engine", "Electrical"), name, value, unit, its
scale, and the bands where it turns amber or red. A vehicle sends whatever readings it has; the panel draws any
of them without knowing what they are. Readings marked primary are the ones drawn as dials. Nothing acts on
telemetry: health, alerts and tasking keep reading the components they read today.

**Where it comes from.** The simulator works out plausible readings from each asset's state: bank from turning,
pitch from climbing, an engine's N1 and EGT from its speed, a battery's voltage from its charge. A real vehicle
sends the same message; BRAVO-2's flight controller sends attitude once its firmware reports it.

**Multi-monitor.** A view is something a window can show on its own. The Telemetry tab has a pop-out tool that
opens the asset's telemetry in a new browser window (`?view=telemetry&asset=<id>`), a full client of the node,
movable to any screen. Inside a window the layout stays docked; nothing floats over the map.

## Steps

| Step | What | Status | Commit |
| ---- | ---- | ------ | ------ |
| 1 | `Telemetry` on the wire: attitude and readings, from the simulator | ✅ | `a016e93` |
| 2 | The flight display: attitude, speed and altitude tapes, heading, vertical speed | ✅ | `fdeaa9a` |
| 3 | Primary gauges: N1 and EGT, or motor and battery, as EICAS dials | ✅ | `3d17f56` |
| 4 | Every reading, grouped and folded, with its caution and warning bands | ✅ | `a501cf7` |
| 5 | Telemetry in its own window, for a second screen | ✅ | `4567c4b` |
| 6 | Docs and progress | ✅ | |
