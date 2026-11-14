# Item 11 — The sensor picture: log

What was built for this item and how it was checked; fixes and findings under Notes, oldest first. The status at a
glance is in [PROGRESS.md](../../PROGRESS.md), the design in the plan beside this file.

What the sensors know, shown as they know it: how sure a position is, what each asset carries, how far it reaches,
the emitters heard but not seen, and the points a sensor marks. Closes benchmark gaps E5, E6, E14, E17 and E18.
Every step is designed in [SENSOR_PICTURE_PLAN.md](SENSOR_PICTURE_PLAN.md), decided with the user 2026-11-02 (the assets' roles).

| Step | What | Status | Commit |
| ---- | ---- | ------ | ------ |
| 1 | Location uncertainty: each track carries an error ellipse from its sensor, growing with age and shrinking with hits; drawn on the map, and suggested merges use the overlap | ✅ | `eef6c3d` |
| 2 | Fuel and munitions: fuel stays in `PowerState`; a supplies component of munitions by type; Engage fires once and spends them, the node refuses an asset with none, and running low is a problem | ✅ | `c583b76` |
| 3 | Range rings: the selected asset's weapon reach and where it can go and still get home; a track's threat range, set by an operator, on every screen; the node refuses orders it can't get back from | ✅ | `a75254f` |
| 4 | Signals of interest: simulated emitters, an RF sensor on some assets, and each detection a line of bearing from the asset, with its frequency and strength | ✅ | `2a04f27` |
| 5 | Fixes from bearings: two or more lines crossing make a located signal, with its ellipse from step 1, that can become a track | ✅ | `1a00e4a` |
| 6 | Points of interest: a sensor or an operator marks a point (seen, not yet a track); it can be investigated, made a track or dismissed. Map cleaned up after a browser check: bearings and error ellipses for the selected item only, tracks as small solid marks | ✅ Qwen3.5 4B re-qualified: 13 of 15, Look | `bfc3613`, `90ca94d`, `5780f03` |
