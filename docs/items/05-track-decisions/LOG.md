# Item 5 — Operator decisions on tracks: log

What was built for this item and how it was checked; fixes and findings under Notes, oldest first. The status at a
glance is in [PROGRESS.md](../../PROGRESS.md), the design in the plan beside this file.

Flags, merge and split, search and filter, each a node override with who and when. See
[TRACK_DECISIONS_PLAN.md](TRACK_DECISIONS_PLAN.md).

| Step | What | Status | Commit |
| ---- | ---- | ------ | ------ |
| 1 | Threat and high-value flags | ✅ | `b0a793c` |
| 2 | Who decided | ✅ | `3bdea07` |
| 3 | Two pictures, and Merge | ✅ | `9ec9e27` |
| 4 | Split | ✅ | `174a36d` |
| 5 | Suggested merges | ✅ | `618e6b0` |
| 6 | Search and filter | ✅ | |

## Notes

- **Fixed (item 5 step 3): every track read "50 s ago" and stale.** The sim set its epoch when the process started
  and began ticking only once it reached the node, so the time `npm run dev` spent building the node became a
  permanent lag behind the node's clock. The epoch is now set on connecting.
- **A task aimed at a track that is later merged away** keeps the secondary's id; its line on the map follows the
  merged track (`destination` looks through `members`).
