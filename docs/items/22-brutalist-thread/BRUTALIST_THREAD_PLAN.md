# Item 22 plan: the brutalist thread

**The problem asked (2026-11-21):** carry the company's design language and its brutalist philosophy further into
the C2: Teenage Engineering's sober side, keeping a sober professional software feel. **The store is not copied.**
store-1 is one expression of the language, made a little fancier for merch. The C2 is another, made for long hours of
work. The principles are taken from it, and each C2 element is designed from them in its own terms. Fonts, icons and
controls are in scope (the user's example: the weather altitude slider), with assets and tracks first. The Ableton
Live philosophy stays.

**Sources read:** the brand guide (`store-1/design/Brand Visual Identity & Design System…docx`), `store-1/app/styles/
app.css` and its brutalist pass (fbf2af3), as expressions of the language.

## The principles

The principles below come from the language. The C2 element each one shapes is designed fresh.

1. **Construction is shown.** Structure is drawn with rules, not implied with boxes, gaps or shadows. Cells share one
   line. A heavier rule marks a chapter, a hairline marks a row.
2. **An instrument, not an app.** Every control reads as a part of a machine: a key, a lamp, a scale, a gauge.
   State is shown by fill (lit or dark), never by glow or by lifting off the surface.
3. **Two voices.** A Swiss grotesk speaks names and words. A typewriter mono speaks codes, figures and labels:
   anything that is read as data, not as language.
4. **State steps.** A change is immediate. It inverts, snaps or clicks, and nothing fades, eases or glides.
5. **Scales are read, not decorated.** Numbers sit on ticks, and the current value is the one fully drawn. Everything
   else stays quiet until it is needed.
6. **Restraint (the sober side).** Nothing is added for character. If a rule, mark or figure carries no information
   for the operator, it is not drawn. The store's warmth (cream, display faces, colour bars, dot matrix, the red
   accent, flourishes) stays with the store.

**Faces:** Geist and Geist Mono (item 21) already are the two voices of principle 3. They are drawn for screens and
are not the store's print faces. Kept, with no change proposed.

## Steps

Every step keeps the layout, the 11px text, the row heights and the quiet greys. Nothing gets bigger or brighter.

| # | Step | Principles | What the operator sees |
| - | ---- | ---------- | ---------------------- |
| 1 | Data in the data voice ✅ | 3 | Identifiers of assets and tracks (callsigns, `TRK-040`, `SIG-004`, `POI-048`, task ids) are set in the mono in the tables, the inspector, the hover card and the map tag. So are coordinates and the fields that take numbers. Names a person typed (teams, zones) stay in the sans. |
| 2 | The inspector, constructed ✅ | 1, 3 | An asset's or track's inspector header becomes one line of data in mono capitals, for example `TRK-040 · UAV · UNKNOWN · SIM`. Rows are drawn like a form: a hairline between rows and a hairline between the label and value columns, with figures aligned. Section bands sit under a heavier rule. |
| 3 | The altitude and time scales as instruments ✅ | 2, 5 | The weather altitude slider becomes a vertical scale: tick marks with the preset heights (SFC, 500 … FL300) as small mono figures, the shown height drawn full length and at full brightness, the rest short and dim, and the selected asset's height a short bright mark. Drag, click and the keys work as now. The time scale along the map's bottom follows the same reading: hours on ticks, now and the shown hour fully drawn. |
| 4 | Readouts on asset and track rows ✅ | 2 | The battery becomes a segmented gauge of square cells, lit or dark. Lamps stay square. The data tick and the favourite star are redrawn as parts in the icon grammar. |
| 5 | Controls that step ✅ | 2, 4 | Buttons read as keys (a hairline edge, a hard inversion on hover, a short press). Checkboxes are square boxes that fill when on. Scrollbars are a square cap in a flat track. Chevrons snap. Every `transition` on hover, selection and open goes. The selected row keeps its neutral fill (CLAUDE.md). |
| 6 | Asset and track marks on the map, redrawn (reverted) | 1, 2, 4, 6 | An overhaul of the marks (`MarkerOverlay`), designed below. Sizes, colours, the disposition frames' shapes and the NATO symbol mode are unchanged. |

### Step 6 in detail: the marks

Today each mark is a lit line with a whiter core, a tight glow in its colour, a faint tint inside and a soft dark
shade under it (map-look). Assets are a ring with a white centre dot and a heading tick. Tracks are their
disposition's frame. A threat is a glowing red dot, and high value is a star on a soft dark disc.

Redrawn as instrument marks:

- **One line weight, flat.** Every frame is a single 1.5px line in its colour, with no glow, no whiter core and no
  inner tint. A 1px edge in the ground's own dark tone stays under the line, hard rather than soft, so a mark still
  reads on light ground and satellite imagery (map-look rejected a black keyline; this one is the ground's colour,
  not black).
- **Assets: a ring with a lamp.** The ring keeps the friendly convention. Its centre is a 2px square lamp, lit in the
  asset's status colour when the asset is reporting and dark (an empty square) when its link is lost, so an asset's
  state reads by fill, like a lamp on a panel. The heading tick is a straight, butt-capped line from the ring.
- **Tracks: the frame, drawn plainly.** Circle, diamond, square and quatrefoil as now, as one flat line. The heading
  tick is the same as an asset's.
- **Stale is construction, not haze.** A track unseen for a while has its frame broken into dashes (last known),
  with no heading tick, instead of fading and blurring. Its ellipse is dashed already.
- **Flags are parts.** Threat is a small solid square in the hostile colour off the frame's top right, with no glow.
  High value is the star drawn in the icon grammar, solid, off the top left, with no dark disc behind it.
- **Kept:** the selection brackets and the solid name tag (the user likes them), with the tag in the mono (step 1).
  Rings, ellipses and the field of view keep the look they have now.

**Choice (user), shown before commit:** a 2× crop of the operating area with many assets and tracks, in the current
look and the redrawn one, on terrain and on satellite. map-look was the user's call ("crisp neon marks"), so the
redrawn marks replace it only on a yes.

### Step 7: the shapes themselves (added 2026-11-21; steps 6 and 7 reverted the same day, the user preferring the neon marks)

The user, after step 6: "when i said change the asset and tracks how they look in the map i said completely the
entire shape. design should match our brutalist, teenage engineering design." Step 6 restyled the old shapes; step 7
replaces them. Every mark is built from squares and straight 1px lines on the pixel grid (centres snapped to a whole
pixel, edges on half-pixels), over the hard dark edge of step 6:

- **Our assets: a solid 9px block** in the asset's colour, a lit key, with a 1px heading line; hollow (an unlit key)
  once its link is lost.
- **Tracks: MIL-STD-2525's four frames squared**, so shape alone still carries disposition: friendly the standard's
  ground rectangle (13×9), hostile and suspicious its diamond, neutral its square (11px), unknown and pending its
  quatrefoil as a stepped cross. Stale: the frame in 2px dashes.
- **Flags: 3px solid squares** off the frame's upper corners, red at the right for threat, white at the left for high
  value.
- **Signals: two nested squares** (an emitter). **Points: an open crosshair**, a registration mark (was a diamond,
  which read as hostile's).
- **The panels match:** `FrameIcon` (the disposition picker and menus) draws the same four frames at 12px, one unit
  to a pixel, and the track inspector's header shows the frame (the NATO symbol only in NATO mode, as the asset's).
- NATO symbol mode is unchanged: it draws the standard's own frames.

Each step is its own commit and can be reverted alone.

## Changes earlier work

- The altitude scale (WEATHER_PLAN step 2) shows the chosen height in the accent. Step 3 draws it fully instead, so
  the accent stays for what is live.
- The map-look memory keeps marks as lit neon outlines with a soft shade, and item 21 step 5 left them alone. The user
  asked for an overhaul of the asset and track marks (2026-11-21). Step 6 replaces that look, shown first.
- CLAUDE.md's "selection: a subtle neutral fill" is kept. Step 5 removes only the fades.

## Later

- The same reading of scales for the other instruments (telemetry, the route's profile) once steps 3 and 4 have been
  seen.
