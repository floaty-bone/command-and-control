# Item 21 plan: one design language

**The problem asked (2026-11-21):** give the C2 interface the design language it shares with the brand's other work,
the way Apple's products read as one family: Teenage Engineering's precise, industrial side, never the playful one.
Change the type, the icons and the small geometry; keep the Ableton Live philosophy (dense, flat, quiet, every pixel
intentional) and keep the layout exactly as it is.

**What is taken, and what is not.** The 5:55am store (store-1) is merch and playful on purpose: its cream paper, Avant
Garde display face, dot-matrix clock, VCR colour bars and hard hover inversions stay there. What the two share is the
professional core: a Swiss grotesk with a mono for codes, square geometry, and pictograms drawn from a few exact
shapes. The star emblem is already in the top bar (24f1989).

**Unchanged:** layout, density, 11px regular text, the quiet greys, the blue accent (the store's signal red would read
as the warning red), every alert and disposition colour, the map's terrain colours.

## Steps

| # | Step | What the operator sees |
| - | ---- | ---------------------- |
| 1 | Type | Geist (a screen-drawn Swiss grotesk) for all interface text, Geist Mono for codes and readouts, bundled so they load with the internet cut. Weights, sizes and spacing as before. The map's text (place labels, marker tags, drafts) takes the same faces; the marks are untouched. |
| 2 | Square geometry | Corner radii go to zero on controls, fields, badges, menus and popovers: every edge on the grid, as the panels already are. The one float shadow stays. |
| 3 | Icons | Every interface icon redrawn in one grammar (`icons.tsx`): drawn at the size shown, 1px lines on half-pixels, butt caps and mitred joins, and at most one small solid square for the part that matters (as the rail, aa9df32). The rail's open tab stays lit as an inverted key (aa9df32), the user's choice. |
| 4 | Type roles | The store's two rules, at C2's size: labels that name a place (panel titles, column headers, group bands, inspector sections) as typewriter labels, the mono in capitals at 10px; figures (counts, numeric columns) in the mono. Names and values stay in the sans. Added 2026-11-21 ("pull more from our brutalist side", "a connecting thread with store 1"). |
| 5 | Solid frames | A disposition's frame in the panels is solid in its colour, as the tables' status squares are; a choice not taken stays a grey outline. The map's lit-outline marks are unchanged. |

Each step is its own commit, so any one can be reverted alone.

## Changes earlier work

- The rail's open tab is an inverted key (aa9df32), not CLAUDE.md's subtle selection fill: the user's choice, kept.
- The 3–4px radii the user liked (ui-look) give way to square corners, at the user's request for this item.

## Later

- Wider use of the mono (IDs and coordinates in every table) once the faces have been seen in use.
