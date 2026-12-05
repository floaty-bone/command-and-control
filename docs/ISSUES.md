# Known issues

Known problems are tracked as GitHub issues labelled
[`known-issue`](https://github.com/floaty-bone/command-and-control/issues?q=is%3Aissue+label%3Aknown-issue). Each
says what's wrong, where it showed, and what fixing it involves. Features and ideas are not issues: those are in
[FUTURE.md](FUTURE.md).

To report a new one, [open an issue](https://github.com/floaty-bone/command-and-control/issues/new/choose). When one
is fixed, record the fix in its item's `LOG.md` and close the issue from the commit (`Fixes #12`) and remove its row below.

This page keeps the titles the code's comments refer to ("ISSUES.md, …"), each with its issue:

| Issue | Title | Labels |
| --- | --- | --- |
| [#7](https://github.com/floaty-bone/command-and-control/issues/7) | `sim:reach` can't pass on a slow connection | simulator, failing test |
| [#8](https://github.com/floaty-bone/command-and-control/issues/8) | `sim:check` fails while the weather dev switch is off | simulator, planner, failing test |
| [#9](https://github.com/floaty-bone/command-and-control/issues/9) | `sim:fleet` fails its far point while the fuel dev switch is off | simulator, planner, failing test |
| [#10](https://github.com/floaty-bone/command-and-control/issues/10) | The exact search runs out in wind over ocean-crossing routes | planner |
| [#11](https://github.com/floaty-bone/command-and-control/issues/11) | `bench:route` has no references | planner, simulator |
| [#12](https://github.com/floaty-bone/command-and-control/issues/12) | The browser reaches the internet for the rest of the map | console |
| [#13](https://github.com/floaty-bone/command-and-control/issues/13) | Dark slivers on tile edges over the sea | console, bug |
| [#14](https://github.com/floaty-bone/command-and-control/issues/14) | Diverts offer airports, which none of our assets uses | planner, bug |
| [#15](https://github.com/floaty-bone/command-and-control/issues/15) | A signal's fix is a little overconfident | node, bug |
| [#16](https://github.com/floaty-bone/command-and-control/issues/16) | The coastline is stair-stepped | console, bug |
| [#17](https://github.com/floaty-bone/command-and-control/issues/17) | The demo's aircraft start above their own ceilings in the High Atlas | simulator, bug |
| [#18](https://github.com/floaty-bone/command-and-control/issues/18) | `sim:sources` expects a METAR to live 15 minutes | simulator, failing test |
| [#19](https://github.com/floaty-bone/command-and-control/issues/19) | The planner flies through ground it doesn't hold | planner, bug |
| [#20](https://github.com/floaty-bone/command-and-control/issues/20) | A square's kept pieces were gone once, and it loaded from scratch | node, bug |
| [#21](https://github.com/floaty-bone/command-and-control/issues/21) | An order reaches the operator only after its asset's node has worked it through | node |
| [#22](https://github.com/floaty-bone/command-and-control/issues/22) | A long route's plan runs past its budget | planner |
| [#23](https://github.com/floaty-bone/command-and-control/issues/23) | `the_next_edition_takes_over_at_its_time` fails | node, failing test |
| [#24](https://github.com/floaty-bone/command-and-control/issues/24) | `one_node_cut_off_in_a_mesh_of_three_rejoins_and_all_agree` fails | node, failing test |
| [#25](https://github.com/floaty-bone/command-and-control/issues/25) | `check:schema` and `check:picture` fail | console, failing test |
| [#26](https://github.com/floaty-bone/command-and-control/issues/26) | The Rust code is not `rustfmt`-formatted | tech debt |
