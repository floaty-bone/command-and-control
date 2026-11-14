# Item 2 — Zones and breach alerts: log

What was built for this item and how it was checked; fixes and findings under Notes, oldest first. The status at a
glance is in [PROGRESS.md](../../PROGRESS.md), the design in the plan beside this file.

| Step | What | Status | Commit |
| ---- | ---- | ------ | ------ |
| 1 | Zone model, seeded zones (AO, NO-GO, ROAD), drawn on the terrain | ✅ | `1926a35` |
| 2 | Containment and the alert engine (headless) | ✅ | `32fe7fa` |
| 3 | Alerts in the UI (rail tab, badge, acknowledge, zone highlight, top bar) | ✅ | `5a9f473` |
| 4 | Zones tab and zone details (rename, re-type, contents, delete) | ✅ | `97005fc` |
| 5 | Drawing new zones (polygon, circle) | ✅ | `f3bacf7` |
| 6 | Persistence and polish (localStorage, tasking guard, scorecard) | ✅ | `4d0e604` |

## Notes

- **Ground-clamped polylines don't draw** with this terrain provider plus vertical exaggeration, so zone outlines
  are terrain-sampled polylines instead (see ZONES_PLAN step 1). The old spikes came from `globe.getHeight`, which
  reads hundreds of metres wrong on upsampled tiles; heights now come from `TerrariumTerrainProvider.heightAt`.
- **Zone drawing no longer freezes on zoom or pan.** Two causes, both in `ZoneDrawer`: the draft
  line was an entity fed by a non-constant `CallbackProperty`, so a few thousand draped points
  rebuilt their vertex buffer *every frame* the camera moved; and `tileLoadProgressEvent`
  re-draped every placed edge each time pending hit zero, which while zooming is many times a
  second. Now the line is written only when the draft changes, split into placed edges (solid,
  dense, rare) and a rubber band (dashed, coarse, per mouse move), with terrain re-drapes debounced
  350 ms after loading settles *and* the camera stops. Drape spacing widens to fit a fixed sample
  budget, so a 60 km draft costs what a 600 m one does.
- **Fixed: a small draft circle drew nothing.** Draft geometry sat exactly on the sampled ground and
  the terrain swallowed it; it is now lifted 8 m like the finished zone outlines. Only long edges
  crossing valleys had been visible, which is why it looked like a circle-only bug.
- **Zones can be drawn by coordinate.** A draft panel over the map lists every node with editable
  5-decimal lat/lon, numbered to match the map, with add/remove, live area, perimeter and the
  selected node's leg bearing and length; circles take a typed radius in metres. Typed edits go
  through the same crossing check as clicks, so the panel can't make a shape the map would refuse.
  See docs/items/02-zones/ZONE_DRAFT_PLAN.md.
