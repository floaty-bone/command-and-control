# The picture

Everything the mesh knows, drawn on one map and listed in the panels.

## What is on it

| Thing | What it is | Where to find it |
| --- | --- | --- |
| **Asset** | One of our own vehicles or sensors. Drawn in blue with an altitude stem to the ground | Rail → **Assets** |
| **Track** | Something observed that isn't ours: an aircraft, a vehicle, a person | Rail → **Tracks** |
| **Signal** | A detected emission, located from bearings, drawn with its uncertainty | Rail → **Tracks** |
| **Point** | A point of interest marked for attention | Rail → **Tracks** |
| **Zone** | An area with limits in height and time | Rail → **Zones**; see [Zones and rules](zones.md) |

Each has an owner: the node that publishes it. Corrections by anyone else (a classification, a merge) are kept as
overrides that record who made them and when, and they survive the owner's next update.

## Assets

The **Assets** table lists every asset with its state, its current order and its data. Select one to open its
inspector: live video for a camera asset, retasking, the current order and its route, diverts, performance, identity
and activity.

An asset's flight controller is shown separately from its node. *No contact* means the asset's node can't hear its
flight controller.

To watch one asset's telemetry on a second screen, open it in its own window: see
[The mesh and lost links](mesh.md#a-second-screen).

## Tracks

Tracks are drawn as NATO symbols, framed by disposition. A track unseen for a few seconds goes **stale**: it stays at
its last known position, dimmed, and is dropped if it stays unseen.

Right-click a track to:

- **Classify** it: Friendly, Assumed Friendly, Neutral, Suspicious, Hostile, Unknown or Pending.
- Flag it as a **Threat** or **High value**. A threat can be given a reach in km, drawn as a ring around it on every
  screen.
- **Merge with** a nearby track that is the same object, or **Split** a merged track again.
- Send an asset to **Investigate** it, or to **Engage** it. Engage is only offered against something that isn't ours,
  and only to assets able to.

Right-click empty map and choose **Add Track** to place one by hand.

## Identity and flags

Any asset or track can be:

- **Starred** (press **S** with it selected), to keep it at hand.
- Marked as an **Exercise**, or have an **Emergency** declared on it, from its context menu.

Transponder codes, IFF and alternate IDs are shown in the inspector under identity.

## The map

| Control | Does |
| --- | --- |
| *Terrain* / *Satellite* | Switch the basemap. Terrain is Copernicus GLO-30 and keeps working without the internet; imagery needs it |
| Layers button | Adds airports, flight weather (METAR/TAF, SIGMETs, G-AIRMETs, PIREPs, storm cells, lightning) and weather fields |
| Map settings | Brightness and symbol style |

Right-click empty map to **Copy Coordinates** of that point, **Mark Point** or **Mark Landing Site**.

## Weather

With a weather field on, a strip along the foot of the map sets the time and the level shown. **[** and **]** step an
hour back or on (three hours with Shift), and **Home** comes back to now. A sounding can be opened anywhere on the map.
