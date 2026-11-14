# Operator decisions on tracks: flags, merge and split, search and filter

Roadmap item 5 from [LATTICE_BENCHMARK.md](../../reference/LATTICE_BENCHMARK.md#9-suggested-roadmap), covering benchmark rows
**E24** (threat and high-value-target flags), **E34** (operator overrides), **E21** (track correlation and
decorrelation), **E36** (entity search) and **E37** (filtered views).

**Goal:** the operator can say what a track means, not only what side it's on: mark it a threat or a high-value
target, say that two tracks are the same thing (and take it back), and find what matters in a busy picture. Every
decision is a node override with who and when, so it crosses the mesh and survives the sensor's next publish.

It's split into six steps. Each ships something visible and leaves the app working, same as the earlier items.

---

## How Lattice models it (what we're copying)

| Lattice | Here |
| ------- | ---- |
| `targetPriority.threat.isThreat`, `targetPriority.highValueTarget.isHighValueTarget` | `TargetPriority { threat, high_value_target }`, each its own override path so two operators flagging at once don't undo each other |
| Override API with provenance | The node's existing override layer (`store.rs`, `OVERRIDABLE`); the panel says who decided and when |
| `correlation.secondary.primaryEntityId`, `correlation.primary.secondaryEntityIds` | `Correlation { primary_entity_id }` on the secondary, set by override. The primary's list is worked out by whoever reads the picture, so there is one fact and not two to keep in step |
| `correlation.decorrelation`: a manual split outranks automated correlators | A split is a newer override with no primary and `decorrelated_from` naming the old one; suggestions never offer that pair again |
| Correlation type `MANUAL` / `AUTOMATED` | Manual only. The app *suggests* a merge (same kind, close together, moving alike) and the operator confirms. Nothing merges on its own |
| Entity Explorer: searchable by `aliases.name` | One search field over assets, tracks and zones |
| `Statement` filter: "hostile AND air", `WITHIN` a polygon | Search words combine: `hostile uav`, `threat`, or a zone's name for what's inside it. The track list and the map show only what matches |

## Where duplicate tracks come from

Today the simulator fuses perfectly: one contact is always one track. Real pictures aren't like that, and merging
means nothing without duplicates. From step 3, the air picture (the aircraft's turrets) and the ground picture (the
vehicles' cameras) are fused separately, as two sensor networks would be: a contact both see is two tracks, one from
each, until an operator says they're the same.

---

## Steps

### Step 1 — Threat and high-value flags ✅

- Schema: `TargetPriority { bool threat; bool high_value_target; }` on `Entity`; the node accepts overrides of
  `target_priority.threat` and `target_priority.high_value_target`.
- The track panel gets two toggles under Classify, *Threat* and *High value*; the right-click menu has them too.
- A flagged track says so: a small tag in the list row and the panel, and a red tick on its map symbol for a threat.

*Done when:* flagging a track in one browser shows on ops-2 and survives the sim's next publish and a node restart.

*As built:* `TargetPriority` (entity field 23) in `entity.proto`; two entries in the store's `OVERRIDABLE`, so they
ride the existing correction path: signed, replicated as durable records, kept in each node's `corrections` table.
`Track.threat` and `highValue` in `data/tracks.ts`, `THREAT_PATH` and `HIGH_VALUE_PATH` in `convert.ts`. Two
toggles under Classify (red when Threat is on), the same two in the right-click menu with a check, a red dot and a
star beside the name in the list, after the disposition in the hover card, and on the map a red dot off the frame's
top right and a white star off its top left, each on a dark disc. The panel's subtitle leaves the flags out: it
truncated, and the toggles right under it already say.

*Verified:* store test `the_two_flags_are_set_apart` (one operator each, both stand, the sim's republish keeps
them); all node tests pass; the schema round trip carries both flags. In two headless browsers: TRK-003 flagged on
ops-1 showed both marks on ops-1 and ops-2 after the sim had republished it, and Threat cleared on ops-2 cleared on
ops-1 while High value stayed. Both corrections were in all four nodes' databases, which `Store::restore` reads at
start. Screenshots of the list, panel and map mark looked right.

### Step 2 — Who decided ✅

- The panel's Classified row becomes "Hostile · ops-1, 2 min ago", and the flags say who set them, from the
  overrides' provenance. Every decision on a track is accounted for (E34).

*Done when:* a classification made on ops-2 reads as ops-2's on ops-1.

*As built:* `Track.classifiedAt` became `decisions`, who and when per decision (disposition, threat, high value),
read from the entity's overrides. Who is the override's node, or for a TAK or Lattice user the name after the colon
in its integration (`gw-1/tak:VIPER` reads as VIPER). The panel's Classified row reads "ops-2 · 5 s ago", and each
flag that is on gets its own row the same way; a flag that is off has no row.

*Verified:* schema round trip with a classification and a flag decision; in two headless browsers TRK-003
classified Suspicious on ops-2 and flagged Threat on ops-1 read "Classified ops-2 · 5 s ago" and "Threat ops-1 ·
2 s ago" on both. Screenshot of the panel looked right.

### Step 3 — Two pictures, and Merge ✅

- The sim fuses the air and ground pictures separately (above), so duplicates appear.
- Schema: `Correlation { primary_entity_id; decorrelated_from }`; the node accepts the `correlation` override and
  refuses a track merged into itself.
- *Merge with…* in the track panel lists the tracks near it; choosing one makes the other a secondary of this one.
- The picture shows a merged group as one track: the primary's name and disposition, the freshest member's position,
  every member's sensors. Secondaries leave the list and the map.

*Done when:* a contact seen from the air and the ground shows as two tracks, and merging them leaves one, on both
operators.

*As built:* `sense` in `data/tracks.ts` keys tracks by contact and picture (`air` for aircraft, `ground` for the
rest), and each picture has a steady 25 m error in a direction of its own, so the two tracks of one contact sit about
50 m apart instead of exactly on top of each other. `Correlation` is entity field 24, overridden whole on the
secondary; the node refuses a track merged into itself or into a track it doesn't hold. `fuse` builds the picture the
operator sees: `rootOf` follows primaries (a missing primary leaves the secondary standing; a loop from two operators
merging each way settles on the lowest id), and each group shows as its primary with the freshest member's position
and every member's sensors, listing the rest in `members`. App runs everything on screen from `fuse`. The panel's
*Merge with* lists up to four tracks within 1 km, nearest first; the right-click menu has the same as a submenu.
Merging a track that already has members moves them all. The panel's Includes row names the members.

Also fixed here: the sim set its epoch when the process started but only began ticking once it reached the node, so
the minute spent waiting for the cargo build left it that far behind the node's clock for good and every track read
"46 s ago" and stale. It now sets the epoch on connecting.

*Verified:* store test `a_merge_points_one_track_at_another_and_a_split_takes_it_back`; the schema round trip
carries a merge and a split. In two headless browsers TRK-002 (seen by ECHO-5) was offered under TRK-006 (seen by
ALPHA-1) at 50 m, both animals; merging left only TRK-006 on ops-1 and ops-2, with "Includes TRK-002" and "Tracked
by ALPHA-1, ECHO-5", and one symbol on the map where there had been two. After the epoch fix, a fresh run's tracks
read "now".

### Step 4 — Split ✅

- A merged track's panel lists its members ("Includes TRK-007"), each with *Split*. Split is a newer override with
  no primary and `decorrelated_from` set; the secondary comes back as its own track.

*Done when:* merge then split, from two different operators, ends with both seeing the same two tracks.

*As built:* the panel's Includes row became a section: each member with who merged it ("ops-1 · 3 s ago") and a
quiet Split button. Split is a `correlation` override on the member with no primary and `decorrelated_from` set to
the track it left. The right-click menu offers "Split TRK-002" for one member, or a Split submenu for several. A
split track can still be merged again by hand; only suggestions (step 5) leave the pair alone.

*Verified:* in two headless browsers TRK-002 merged into TRK-010 on ops-1; ops-2's panel listed "TRK-002 ops-1 ·
3 s ago Split"; Split on ops-2 brought TRK-002 back on both lists, ops-1's TRK-010 lost its Includes section, and
TRK-002's own panel offered Merge with again. Screenshot of the section looked right.

### Step 5 — Suggested merges ✅

- Two tracks of the same kind within 150 m, heading within 30° of each other, for 5 s or more: the newer track's
  panel says "Probably the same as TRK-004" with a Merge button, and its list row gets a quiet hint.
- Never for a pair an operator has split.

*Done when:* a contact both pictures see is suggested within a few seconds, and after a split it isn't again.

*As built:* `looksSame` and `suggestMerges` in `data/tracks.ts` (same platform, neither from outside, both fresh,
within 150 m, headings within 30° unless both are standing still, never a split pair), held for 5 s by
`useMergeSuggestions`, which keeps when each pair started looking alike in state. The row's second line becomes
"Same as TRK-012?" in the accent; the panel opens with a tinted box, "Probably the same as TRK-012 · 50 m apart", and
a Merge button, and that track leaves the Merge with list below it so it isn't offered twice. Taking it merges the
newer track into the older and keeps the older selected.

*Verified:* in a headless browser, TRK-013 (ECHO-5's) read "Same as TRK-012?" 74 s into a fresh run, when the two
pictures first held the same vehicle; the panel offered the merge at 50 m; Merge left TRK-012 selected, listed alone,
including TRK-013. After Split, 12 s on, both rows read "Vehicle · Unknown" and neither panel offered it again.
Screenshots of the list and panel looked right.

### Step 6 — Search and filter ✅

- A search field at the top of the sidebar. Words match names, kinds, dispositions, `threat`, `high value`, and zone
  names (meaning inside that zone); several words must all match. It searches the open tab's list.
- On the Tracks tab the filter also applies to the map, with "3 of 12 · Clear" so a hidden track is never a
  mystery.
- Docs, benchmark scorecard (E21, E24, E34, E36, E37) and PROGRESS.md.

*Done when:* `hostile uav` leaves only hostile UAV tracks in the list and on the map, and clearing brings them all back.

*As built:* `data/search.ts`: a query is words, each of which must appear in what the row says (name, kind,
disposition or health, `air` or `ground`, flags, source, merged members) or in the names of the zones it's inside.
The Assets, Tracks and Zones tabs have a field under the header with a magnifier and a clear button (Escape clears
too); each tab keeps its own query. Filtering, the header count reads "1 of 5", and a list with no matches says
"Nothing matches “zzz”." The track query also filters the map's tracks, but only while the Tracks list is open, so a
hidden filter never looks like missing tracks. Docs: the benchmark's E21 🟡, E24 ✅, E34 ✅, E36 🟡 and E37 ✅;
ARCHITECTURE.md §4.3 names the overrides we carry.

*Verified:* in a headless browser, after classifying TRK-009 (a UAV) hostile: `hostile uav` → "1 of 5", TRK-009
only, and the map lost the other tracks' symbols; `zzz` → "Nothing matches"; `ground unknown` → the other four;
clearing → all five. On Assets, the field was empty after switching and `air` left ALPHA-1 and BRAVO-2. A zone's
name (`ao`) found the tracks inside it. Screenshots: the magnifier first sat on the text (ui.css's `.field` padding
won on load order); with the doubled class it reads cleanly. All node tests, `npm run build`, the schema round trip,
lint, `buf lint` and `buf breaking` pass.

---

## Out of scope for this item

- Automatic correlation without an operator, and correlation across more than a pair at a time in the UI (a group can
  still grow one merge at a time).
- Target priority numbers and HVT lists (`targetPriority`, `targetMatches`): a yes/no flag only.
- A full filter language with OR and NOT, saved views, or filtering on the node's stream.
