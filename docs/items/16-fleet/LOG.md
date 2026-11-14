# Item 16 — Fleet coordination: log

What was built for this item and how it was checked; fixes and findings under Notes, oldest first. The status at a
glance is in [PROGRESS.md](../../PROGRESS.md), the design in the plan beside this file.

The operator stops picking assets by hand, and our own aircraft stop being planned through each other. A job is
priced by each asset's own route planner (its bid), one node per team decides who goes, several jobs are shared out
across a team, every route reserves its 4D space and a new one avoids it, and in flight a late aircraft or a loss of
separation ahead is resolved at once by the lower priority aircraft's node. Survey: [FLEET_SURVEY.md](FLEET_SURVEY.md).
Plan: [FLEET_PLAN.md](FLEET_PLAN.md); the user took all nine recommendations (2026-11-11).

| Step | What | Status | Commit |
| ---- | ---- | ------ | ------ |
| 1 | The price of a job: bids from each asset's node; weather and fuel limits back on | ⬜ | |
| 2 | Who goes: one order to a team or to anyone, the best bid given, with the runner-up and Swap | ⬜ | |
| 3 | Many jobs across a team: bundles by greedy auction, searches split by what each can do | ⬜ | |
| 4 | Our own routes kept apart: intent volumes, priority, conflicts repaired by re-planning | ⬜ | |
| 5 | In flight: conformance, tactical separation, work handed on | ⬜ | |
| 6 | The agent qualified on it; the team's routes on one time axis | ⬜ | |
