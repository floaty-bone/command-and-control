# Item 8 — Missions: log

What was built for this item and how it was checked; fixes and findings under Notes, oldest first. The status at a
glance is in [PROGRESS.md](../../PROGRESS.md), the design in the plan beside this file.

Tasking for real operations: orders that wait for the link, who did what, teams, orders for later, rules. See
[MISSIONS_PLAN.md](MISSIONS_PLAN.md).

| Step | What | Status | Commit |
| ---- | ---- | ------ | ------ |
| 1 | Orders that wait for the link | ✅ | `277d678`, `b7fc758` |
| 2 | Who did what: the audit trail | ✅ | `87e4f0e`, `01d4ddb` |
| 3 | Teams | ✅ | `98c9ac1` |
| 4 | Orders to a team | ✅ | `2d34900` |
| 5 | Orders for later | ✅ | `90b138e`, `78dc0a3`, `4c20cbd` |
| 6 | Rules: the picture gives routine orders | ✅ | `6eea52e`, `9bfe231` |

Teams in the asset list: right-click the space under the rows for New Team; drag an asset onto a team (or any of
its members) to put it in, or onto the assets in no team (or the space under the list) to take it out. The team
that would take it is lit as it is dragged.

Removing a team or a zone: Delete (or Backspace) on the selected one, the right-click menu, or the panel's trash
tool. Each asks once in a small popover where it was asked for, saying what goes with it (a team's members back
to the list, its running order kept by each member, rules that named it falling back to the nearest; a zone's
alerts and rules); Enter confirms, Esc keeps it. An empty team nothing names goes at once.

Renaming and members: a team's or zone's name is changed where it is read, in the right panel's header, or in its
row in the list (F2, or the menu's Rename…). A team's panel lists its members with a faded Add asset row under
them; an asset can also be dragged from the list onto Members.

## Notes

- **Fixed: the Tasks header read 511 with one order running.** It counted every task the node had ever held, while
  the rail badge and top bar counted live ones. It now counts live ones too, like Alerts, and the panel lists the
  live orders and then only the 20 latest finished. **Since done (item 8 step 1):** the node kept every task forever, and each
  client was sent all of them on connecting; finished tasks are now dropped after an hour.
