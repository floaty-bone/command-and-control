# Giving orders

An order (a task) tells one asset, or a team, what to do. Orders are signed by your node, acknowledged by the asset's
node and expire at a deadline. They are never merged or overwritten: each one is a record in the audit trail every
operator shares.

## The orders

What an asset can be given depends on its vehicle type; the menus only offer what it can do.

| Order | Needs | Runs until |
| --- | --- | --- |
| **Move to** | A point | It gets there |
| **Orbit** | A point | Stopped. The radius is the vehicle type's |
| **Search** | A zone | The zone is covered, in back-and-forth legs |
| **Investigate** | A track | Stopped |
| **Engage** | A track that isn't ours | Stopped. Offered only to assets able to, and shown as destructive |
| **Hold** | Nothing | Stopped. For ground vehicles and aircraft that can hover |
| **Return to base** | Nothing | It is home |

## Giving one

1. Right-click the asset (on the map or in **Assets**), or use **Retask** in its inspector.
2. Pick the order. If it needs a point, the map says *Click where GOLF-7 should go*: click it. If it needs a track,
   right-click the track instead and choose **Investigate** or **Engage**, then the asset.
3. The asset's node plans the route through terrain, weather and zones, and the order appears in **Tasks**.

To stop an order, right-click the asset and choose **Stop *order***, or stop it from **Tasks**.

### When an order asks to be confirmed

An order may be stopped for confirmation before it is sent, for example when the asset doesn't yet hold the terrain
along its route. The reason is shown with the choice to give it anyway.

## Orders that wait for the link

An order to an asset that can't be heard is held as **Pending** and delivered as soon as it is heard. If the deadline
passes first, it ends **Not delivered**. Nothing is lost or sent twice.

## Scheduled orders

An order can be set to start later, end at a set time, or run until done (*Starts*, *Ends*, *When done*). A scheduled
order is listed in **Tasks**; right-click it to **Start Now**, **Change Time…** or **Stop** it.

## Teams

A team takes one order for all its members, and the order is split between them.

- Right-click an asset → **Team** → **New Team…**, or use **+** in the Assets panel.
- Add or remove members from each asset's **Team** menu (*Take out of …*).
- Right-click the team to order it, **Rename…** it or **Disband Team…**.

## If the link is lost

Each armed asset's flight controller knows what to do on its own if its node goes quiet. Set it from the asset's
context menu, **If link lost**:

| Choice | The aircraft |
| --- | --- |
| **Loiter** | Circles where it is |
| **Return home** | Flies home |
| **Land** | Lands |
| **Fly its route alone** | Carries on along its planned route |

While it flies a contingency it takes no new orders. When the link is back, right-click it and choose **Resume**.
