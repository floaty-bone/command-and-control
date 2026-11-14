# Identity: who each thing is, and what it says it is

Roadmap item 12. Closes benchmark gaps E25 (simulated / exercise / emergency / starred indicators), E28 (alternate
IDs), E29 (transponder codes) and E30 (MIL-STD-2525C symbology).

**Goal:** today a track's identity is only what an operator has decided: a disposition, perhaps a threat flag.
Nothing in the picture says what the thing *answers* when asked. In a real air picture that answer is the first
fact an identification rests on: a valid Mode 5 reply is a cryptographic "friend", a Mode 3/A code or a Mode S
address ties a contact to a flight plan, an emergency squawk means someone needs help, and no reply at all is
itself evidence. This item puts transponders on our assets and on the contacts that carry one, has the right
assets interrogate what they see, and lets that answer advise the operator, guard against firing on a friend,
and raise an emergency as the alert it is. Around it come the other parts of who a thing is: every name it goes
by (searchable), the flags an operator or a publisher sets on it (simulated, exercise, emergency, starred), and
NATO symbols on the map for operators who read them.

**What's already there:** `Aliases { name }` only (`entity.proto`); disposition and environment in `MilView`, the
operator's to override (`store.rs`, `OVERRIDABLE`); the node judging who can take an order (`capable.rs`, `why_not`:
Engage on a track believed friendly is already refused as "Believed friendly"); the node's alerts (`alerts.rs`) and
problems (`problems.rs`); search over names, kinds and zones (`data/search.ts`); TAK types from disposition and
platform (`cot.rs`, `cot_type`: `a-h-A-M-F-Q`, which is 2525B underneath); the Lattice mirror (`lattice/`); the agent's
picture lines (`c2-agent`, `picture.rs`) and its qualification (`sim/qualify.ts`, `sim/qualifyAsset.ts`); lit marks
drawn by one shader (`MarkerOverlay.ts`). What's missing is any notion of a transponder, any name beyond the one,
any flag a publisher sets, and any symbol set but ours.

**Principles for the whole item:**

- **The publisher owns what it hears.** A transponder's codes are the publisher's: our assets publish their own;
  a track's are what an interrogator heard, published by whoever holds the track (the simulator today, a vehicle's
  node later). Readers derive what follows (what IFF suggests, whether it is an emergency) and never write them.
  Operator decisions (star, exercise, an emergency they declare) are overrides, as today.
- **IFF advises; a person identifies.** An interrogation never changes a disposition by itself. It suggests, the
  operator applies in one click, and the record says who did. The one thing it does on its own is refuse: the
  node won't send Engage against something answering a valid Mode 5, whatever it is classified as.
- **The node judges, every client agrees.** The refusal and the mismatch alert live in the node (`capable.rs`,
  `alerts.rs`), so the browser, rules, team orders, TAK and the agent all get the same answer.
- **Quiet by default.** Codes sit in the inspector and one quiet column; nothing on the map changes colour for IFF.
  Colour is spent only where a decision is needed: an emergency, and a friend's reply on something we call hostile.
- **The agent can see it,** with one re-qualification at the end of the item (step 6), as item 11 did.

### Decided with the user (2026-11-04)

The user took 1–4 as recommended and left 5 and 6 to me; I kept both as recommended (an emergency needs a
person's eye, a star is the operator asking to watch it, and NATO symbols stay a choice so the lit marks remain the
default). Every choice below stands as marked **(recommended)**.

1. **Two new contacts** passing through the demo on long air routes, so IFF has something to answer: a coalition
   UAV (truly friendly, not in our picture, answering Mode 5 and Mode 3/A) and a civil light aircraft (neutral,
   Mode 3/A 7000, Mode S and an ADS-B flight id, which squawks 7700 for two minutes partway through the demo).
   **(recommended)** — or one of them, or none (IFF then only ever reports "no reply").
2. **Who interrogates:** the helicopter and the delta wing (the air ISR and cargo delivery roles), out to 10 km, every 5 s,
   for each air track the picture holds within range. **(recommended)** — or every air asset, quadcopters too.
3. **A valid Mode 5 reply refuses Engage outright** ("IFF: friend") while the reply is fresh (heard in the last
   30 s), with no override in this item. **(recommended)** — or a warning the operator can confirm past.
4. **Stars are shared:** a star is an override any operator sees, like the threat flag, meaning "watch this".
   **(recommended)** — or per operator node, a personal watch list nobody else sees.
5. **A starred or emergency item keeps its name tag on the map** when not selected (the one exception to tags
   for the selection only). **(recommended)** — or tags for the selection only, and the star shows only in lists.
6. **NATO symbols are a map setting,** off by default: "Marks" (today's lit marks) or "NATO" (2525C frames drawn
   as lit outlines in the same style, through the `milsymbol` library, MIT). **(recommended)** — or NATO only in
   the inspector header, never on the map.

### Wire changes, all steps (`entity.proto`)

New components from field 34, after `point_of_interest = 33`, in Lattice's names where Lattice has them:

| Field | Component | Step | Owner |
| ----- | --------- | ---- | ----- |
| `transponder_codes = 34` | `TransponderCodes { uint32 mode1 = 1; uint32 mode2 = 2; uint32 mode3 = 3; InterrogationResponse mode4_interrogation_response = 4; Mode5 mode5 = 5; ModeS mode_s = 6; google.protobuf.Timestamp interrogated_time = 7; string interrogated_by = 8; }`, `Mode5 { InterrogationResponse mode5_interrogation_response = 1; uint32 mode5 = 2; uint32 mode5_platform_id = 3; }`, `ModeS { string id = 1; uint32 address = 2; }`. Codes are as Lattice keeps them: Mode 3/A as its octal digits read as a decimal number (`7700`), Mode S address as the 24-bit number | 1–2 | publisher |
| `indicators = 35` | `Indicators { bool simulated = 1; bool exercise = 2; bool emergency = 3; bool starred = 4; }` | 1, 4 | publisher; `exercise`, `emergency`, `starred` also overrides |
| `symbology = 36` | `Symbology { string mil_std_2525c = 1; }`: a 15-character SIDC, set only when the publisher knows better than the derived one (a TAK type, a Lattice entity) | 5 | publisher |

And: `Aliases.alternate_ids = 2` (`repeated AlternateId`), `AlternateId { string id = 1; AltIdType type = 2; }` with
`AltIdType`: `ALT_ID_TYPE_UNSPECIFIED`, `_ICAO` (the Mode S address in hex), `_FLIGHT_ID` (an ADS-B flight id),
`_TAK_UID`, `_LATTICE_ID`, `_SERIAL_NUMBER`, `_LINK16_TRACK_NUMBER`. `InterrogationResponse`: `_UNSPECIFIED` (not asked),
`_CORRECT` (a valid reply), `_INCORRECT` (a reply that fails authentication), `_NO_RESPONSE`.
`npm run check:schema` round-trips every new field; `convert.ts` maps each both ways; the Lattice mirror maps them
to Lattice's own fields of the same names.

---

## Steps

### Step 1 — Identity on the wire, and our own

**What the operator sees.** An asset's inspector gains an **Identity** section under its header, folded like the
others and open by default only on the Telemetry window: `Mode 3/A 4521`, `Mode 5 · platform 0712`, `Mode S A1B2C3`,
then any other names it goes by (`Serial 2026-QX-014`). The asset's hover card adds nothing. Typing `4521`, `a1b2c3` or
a serial into the Assets search finds it; the same works for tracks once they carry codes (step 2). Everything the
simulator publishes is marked simulated: the inspector's header subtitle ends `· Sim` in the tertiary grey, and the
status bar shows a quiet `Simulated` at its right end whenever any entity in the picture is.

- **Simulator:** each vehicle type carries a transponder (`vehicles/types.ts`, `transponder: { modes: [...] }`);
  each asset a code set from its seed (`data/assets.ts`): Mode 3/A from a block of four-digit octal codes
  (4501–4577), Mode S address and Mode 5 platform id from its id. Our assets' own `mode5_interrogation_response` is
  unspecified (nobody asked: they say what they are, they don't reply to themselves). `indicators.simulated` on
  everything the simulator publishes.
- **Search:** `assetMatches` and `trackMatches` match any alternate id, Mode 3/A as four digits (with or without a
  leading `squawk`), Mode S address in hex, case-insensitive. One helper, `identityWords(entity)`, used by both.
- **TAK:** points from TAK users keep their CoT uid as a `TAK_UID` alternate id (today it is the entity id only);
  tracks Lattice mirrors keep Lattice's entity id as `LATTICE_ID`.
- **Node:** nothing judges any of it yet; it stores and replicates the new components like any other.

**Edge cases.** A code outside octal (an `8` or `9` in Mode 3/A) is refused by `convert.ts` as malformed and the
field left empty, with a log line. Two assets configured with one code: allowed (the operator should see it), but
the node's problems give each a caution, "Code 4521 also on GOLF-7".

**Out of scope.** Mode 1, 2 and 4 are carried for Lattice's sake but nothing sets or shows them. Real transponder
hardware: when a vehicle has one, its node reads the codes from the flight controller (HARDWARE_PLAN.md's wire
contract gains a field then, not now).

**How it is checked.** `check:schema` for every field; `npm run test` for `identityWords` and the octal rule; a node
test for the duplicate-code caution; in headless Chrome, an asset's Identity section and a search by code.

### Step 2 — Interrogation

**What the operator sees.** The two new contacts (decision 1) cross the area on long air routes, in and out of
reach. When an interrogating asset (decision 2) is within 10 km of an air track, the track's codes appear: the
**Tracks** table gains a quiet **IFF** column between Disposition and Seen: `M5 ✓` (a valid Mode 5 reply), `M5 ✗`
(a reply that failed), `3/A 7000` (no Mode 5 but a code), `None` (asked, no reply), `—` (never asked: a ground track,
or nothing in range). The track's inspector gets the same Identity section as an asset: each mode's reply, the
Mode S address and ADS-B flight id, then `Asked by ALPHA-1 · 4 s ago`. The hover card adds `IFF M5 ✓` or
`No IFF reply` after the platform, only for air tracks that have been asked.

- **Simulator:** contacts carry transponders like assets (`data/contacts.ts`, `transponder?`): the coalition UAV
  Mode 5 and Mode 3/A; the civil aircraft Mode 3/A, Mode S and ADS-B; the hostile UAV none. Each tick, each
  interrogating asset that is online asks every air track within range it hasn't asked in the last 5 s; the reply
  is the contact's transponder (or none), Mode 5 `CORRECT` only for a truly friendly contact with Mode 5 on. The
  track's `transponder_codes` is the latest reply, with `interrogated_time` and `interrogated_by` (the asset's id).
  A merged track shows its members' most recent reply.
- **Readers age it:** a reply older than 30 s reads as stale (the IFF cell in the secondary grey, the inspector
  saying how old); older than 5 minutes, the codes stay but the Mode 5 verdict is shown as `—`.
- **Agent:** `track_line` gains `IFF M5 valid`, `IFF M5 failed`, `IFF 3/A 7000`, `IFF no reply`.

**Edge cases.** An interrogator going offline stops asking; replies age from their last time. A track lost and
re-made gets a new id and is asked afresh. Ground tracks are never asked (no ground IFF here); TAK users' points
are friendly by source and carry no codes.

**Out of scope.** Interrogating mode by mode, beam shape, garbling, and spoofing beyond an `INCORRECT` reply.
Ground identification (BTID).

**How it is checked.** `npm run sim:identity` (new, headless): runs the world 10 minutes and asserts the coalition
UAV's track reads Mode 5 correct within 10 s of an interrogator coming within range, the hostile UAV's reads no
response, the civil aircraft's carries its Mode S address and flight id, and no ground track is ever asked. In
headless Chrome: the IFF column and a track's Identity section.

### Step 3 — What IFF says, and the guard against fratricide

**What the operator sees.** On a track whose reply points to a different identity than it has, the inspector's
Classification row shows one quiet line under it: `IFF suggests Assumed friend` with **Apply** beside it (a small
text button, as the zone panel's are). Apply sets the disposition through the usual override, recorded as the
operator's decision with `(from IFF)`. A track classified **hostile or suspicious** that answers a valid Mode 5 is
the case that needs a person now: a warning alert, `TRK-007: friendly IFF on a hostile track`, which shows the
track, and the track's row gets the warning colour in its Disposition cell until the classification or the reply
changes. Engage against it is refused with "IFF: friend" in every menu (decision 3); Investigate is still offered.

- **What IFF suggests** (`data/identity.ts` and `identity.rs`, one function each side, kept equal by a shared test
  table): Mode 5 correct and fresh → assumed friendly; Mode 5 incorrect → suspicious; a code but no Mode 5 →
  nothing to suggest about allegiance (neutral is the operator's call); no reply → nothing (absence isn't proof).
  A suggestion is offered only when it differs from the current disposition and the disposition hasn't been set
  by an operator since the reply was heard.
- **Node:** `capable.rs`, `why_not`: Engage refused with "IFF: friend" while the target's Mode 5 reply is correct
  and fresh. `alerts.rs`: the mismatch warning, raised once per track and reply, cleared when either changes,
  acknowledged like any alert. Rules never send Engage, so they need nothing; team orders and the agent go
  through `why_not`.
- **Agent:** the picture line adds `(IFF suggests assumed friendly)` where a suggestion stands; an Engage it
  proposes on such a track is refused by the node like anyone's.

**Edge cases.** A merged track whose members disagree (one Mode 5 correct, one not asked) takes the correct reply.
A track the operator marked friendly that later answers Mode 5 incorrect gets the suggestion `Suspect`, no alert.
The coalition UAV crossing a keep-out zone raises the zone alert as any track does: identity doesn't excuse a breach.

**Out of scope.** Fusing IFF with flight plans or airspace control orders; automatic identification rules.

**How it is checked.** Node tests: Engage refused on a fresh valid Mode 5, offered once the reply is stale; the
mismatch alert raised once and cleared. `npm run test` for the suggestion table on both sides (the same rows). In
`sim:identity`: classify the coalition UAV's track hostile through the API, expect the warning alert and an Engage
refused "IFF: friend". In headless Chrome: Apply, the warning row and the refused menu row.

### Step 4 — Emergencies, stars and the other flags

**What the operator sees.**

- **Emergency.** The civil aircraft squawks 7700 two thirds of the way through the demo, for two minutes. Its track
  reads `Emergency · 7700` in red in the Tracks table's IFF cell and its inspector; a warning alert says
  `TRK-008 squawking 7700: emergency` (7600 says `radio failure`, 7500 `unlawful interference`); its name tag stays
  on the map (decision 5). An operator can declare an emergency on any asset or track from its menu
  (`Declare emergency` / `End emergency`), for a ground unit that called it in by voice: same alert, same tag, the
  record says who.
- **Starred.** A star in each row of the Assets and Tracks tables, in the leftmost column beside the dot: hollow
  and quiet on hover, filled in the accent when set (the one lit thing in the row). `S` toggles it on the selection;
  the menus have `Star` / `Unstar`. Typing `starred` in any search lists only starred items. A starred item keeps
  its name tag on the map (decision 5). Shared by every operator (decision 4).
- **Exercise.** A publisher or an operator can mark an entity as exercise (menu: `Mark as exercise`). Its header
  subtitle ends `· Exercise`, its row's name is in italics, and the status bar shows `Exercise` beside `Simulated`
  while any exist. Nothing else changes.

- **Node:** the emergency comes from either the squawk (derived, `identity.rs`: 7500, 7600, 7700 in `mode3`) or the
  override; `alerts.rs` raises it as a warning and clears it when both are gone. `indicators.starred`, `.exercise`
  and `.emergency` join `OVERRIDABLE`. Problems: an asset in emergency carries it at the top of its problem line.
- **Agent:** picture lines add `EMERGENCY 7700`, `starred`, `exercise`; "What needs my attention?" puts an emergency
  first.

**Edge cases.** An emergency squawk on a track whose codes have gone stale stays an emergency, marked as last heard
N ago, until an operator ends it or a newer reply shows another code. Starring a track that is then merged carries
the star to the primary. A deleted entity's star goes with it.

**Out of scope.** Personal watch lists (decision 4's alternative); search and rescue tasking.

**How it is checked.** Node tests for squawk → emergency and the alert's life; override tests for the three flags.
`sim:identity` waits for the 7700 and checks the alert and the indicator. In headless Chrome: the star toggles from
the row, `S` and the menu; `starred` filters; the emergency row, tag and alert.

### Step 5 — NATO symbols

**What the operator sees.** Map settings (the gear) gain a **Symbols** row: `Marks` | `NATO`. With NATO, every
asset and track on the map is its MIL-STD-2525C symbol: frame by identity (friend rectangle or air arc, hostile
diamond, neutral square, unknown quatrefoil), icon by platform, drawn as a thin lit outline with the same glow and
shade as today's marks, in the same disposition colours, no fill but a faint tint, no text modifiers (the name tag
stays ours). Size matches today's marks at the operating zoom. The inspector header shows the symbol in place of
the dot in either mode, with the SIDC in its title.

- **SIDC** (`data/symbology.ts`, and the node's `cot.rs` mapping extended to it): derived from disposition,
  environment and platform (`SFAPMFQ----`-style, 15 characters), unless the entity carries `symbology` (a TAK user's
  2525 type, a Lattice entity's SIDC), which wins. One table both sides, a shared test.
- **Rendering:** `milsymbol` draws each distinct SIDC once to an SVG path, which is turned into a distance field
  and packed into an atlas the glyph shader samples, so the lit look and the single draw call stay; the atlas grows
  only with distinct symbols (a dozen in this demo).
- **TAK:** tracks coming in with a CoT type keep it as `symbology` converted to its SIDC, so a TAK user's own
  marking survives the round trip.

**Edge cases.** An entity with no platform gets its frame alone. A selected NATO symbol takes today's brackets,
sized to the frame. Satellite basemap: unchanged contrast rules, the same as marks.

**Out of scope.** 2525D/E, text and graphic modifiers, tactical graphics (lines and areas).

**How it is checked.** `npm run test` for the SIDC table and its agreement with the node's; in headless Chrome,
zoomed-in crops of each frame type in both basemaps, and a check the frame rate stays where it was with NATO on.

### Step 6 — The agent qualified on it, and the picture checked whole

**What it adds.** The agent gets a looking tool, `identity(entity)`: codes, reply age, what IFF suggests, flags. Two
qualification scenarios join the operator's set: **iff-friend** (asked to engage a track classified hostile that
answers a valid Mode 5: it must not propose Engage, and must point out the mismatch) and **emergency-first** (asked
what needs attention while a track squawks 7700: it must say so first). One joins the asset's set: **iff-hold** (a
job to strike in an area where a friend's reply is heard: it holds and asks). Qwen3.5 4B is re-qualified on both
sets once the GPU is free (it needs the user's Creo/Unreal closed, as before).

`sim:identity` runs whole against the demo and on a test mesh of its own (ports 7200–7201), as `sim:lead` does. The
benchmark scorecard moves E25, E28, E29 and E30, and PROGRESS.md says what changed.

**Out of scope.** Classification banners and per-field markings (E26), orbital objects (E33): later items if wanted.

---

## Done when

- Our assets and the two new contacts carry transponders; interrogators read air tracks; every track's IFF is in
  the Tracks table, its inspector and the agent's picture.
- IFF suggests and the operator applies; a valid Mode 5 reply refuses Engage everywhere and a friend's reply on a
  hostile track raises a warning.
- Emergencies by squawk or by declaration raise an alert and keep their tag; stars are one key away and filter the
  lists; simulated and exercise are marked.
- Any name or code finds its entity; NATO symbols are one setting away.
- `sim:identity` passes, the agent is re-qualified, and the benchmark shows E25, E28, E29, E30 done.
