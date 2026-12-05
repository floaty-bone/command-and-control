# Zones and rules

A zone is an area with limits in height and time. Routes are planned around keep-outs, kept inside keep-ins, and
watch zones raise an alert when something enters them.

## Kinds

| Kind | Effect |
| --- | --- |
| **Keep-out** | Routes are planned around it. Marked **Hostile**, it is held by the other side and a route through it is planned as contested |
| **Keep-in** | Routes stay inside it |
| **Watch** | Alerts when something enters it |
| **Loiter** | An area to wait in |

## Drawing one

1. In **Zones**, press **+** (or right-click the map and choose **New Zone**).
2. Pick the shape, **polygon** or **circle**, in the draft panel.
3. Click on the map to place corners. **Backspace** takes back the last corner, **Enter** finishes, **Esc** gives up.
   For a circle, click the centre and set the radius.

The draft panel shows each corner's exact latitude and longitude, which can be typed in directly.

## Limits

In the zone's inspector:

- **Kind**, and **Hostile** for a keep-out.
- **Floor** and **Ceiling** in metres. The floor is measured from the ground and the ceiling from sea level by default;
  each can be flipped. With none set, the zone runs from the ground up without limit. A floor above the ceiling is
  refused, with the reason.
- **Times**: windows when it is in force. The inspector says *In force*, *Not in force* or *Expired*.

Right-click a zone to **Rename…** it, change its kind, or **Delete Zone…**. **F2** renames and **Delete** deletes the
selected zone.

## Rules

A rule answers a zone on its own: when something enters, it sends an asset to investigate. Add one in the zone's
inspector and set:

- **Who** goes: the **Nearest** asset, or a named asset or team.
- Whether it fires only for **hostile** tracks, and only for **airborne** ones.
- Whether it is **enabled**.

The inspector lists what each rule has sent, newest first, each one click from the asset it sent.
