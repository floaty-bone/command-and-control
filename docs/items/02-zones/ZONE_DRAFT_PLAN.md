# Zone drawing: the draft tool

Making the zone tool hold up while the camera moves, and giving it exact coordinates.

## What was wrong

**It froze on every zoom and pan while sketching.** Two causes, both in `ZoneDrawer`:

1. The draft line was a Cesium **entity** whose positions came from a `CallbackProperty(…, false)`.
   A non-constant property is re-read every frame, and `Polyline.positions` marks its collection
   dirty on assignment whether or not the value changed — so a draped ring of a few thousand
   points rebuilt and re-uploaded its vertex buffer on every single frame the camera moved.
2. `tileLoadProgressEvent` invalidated the drape cache each time the pending count hit zero, which
   while zooming is many times a second. Every one of those re-sampled every placed edge.

**It had no way to say where a corner actually goes.** Everything came from clicking on terrain,
so a zone could not be drawn from a grid reference or a brief.

## Steps

1. **Draft drawn as primitives, updated only when it changes.** `PolylineCollection` +
   `PointPrimitiveCollection` written from an explicit `sync()`, called on mutation rather than
   per frame. ✅
2. **Terrain re-drape debounced and bounded.** Re-drape only once tile loading has settled and the
   camera is idle; spacing adapts so the whole ring stays inside a fixed sample budget. ✅
3. **The draft is addressable.** `ZoneDrawer` publishes its nodes (`DraftState`) and takes edits by
   index: move, insert, remove, and for a circle a centre and a radius. ✅
4. **Coordinate editor panel.** Numbered node list, lat/lon as editable 5-decimal fields, leg
   bearing and length, live area and perimeter, Finish / Cancel. ✅
5. **Professional feel.** Node numbers on the map, the selected node highlighted both ways, invalid
   edits refused in place rather than silently snapping. ✅
6. **Verify in the browser** — sketch while zooming, type a coordinate, finish. ✅

## Notes

- A corner's *height* is always the terrain's; typed coordinates place a node on the ground under
  them, which is also what makes a typed node behave exactly like a clicked one.
- The crossing check (`edgesCross`) runs on typed edits too, so the panel cannot produce a shape
  the map would refuse.
