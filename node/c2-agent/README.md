# c2-agent

The node's agent ([AGENT_PLAN.md](../../docs/items/09-agent/AGENT_PLAN.md), [ARCHITECTURE.md §17](../../docs/architecture/ARCHITECTURE.md#17-agents-every-node-thinks)):
a process beside a node that carries out what an operator asks for in plain words, with the operator's tools. It
talks only to its node's client API, as the node's one agent.

## Running it

A node runs its own: `c2-node --agent <model>` starts `c2-agent` from beside its executable, starts it again if it
stops (after 2 s, doubling to a minute while it keeps failing), and stops it with the node; the agent's stdin is a
pipe from the node, so it exits however the node ends. Its jobs and transcript go to `agent/<db name>/` beside the
node's database (`--agent-dir` to change it), its cards are found beside the binary or in the checkout
(`--agent-cards`), and its log lines appear in the node's as `agent:`. `npm run dev` gives ops-1, asset-2 and asset-3
one each (`frontend/scripts/model.mjs` picks the model). Without `--agent` a node has none and runs as before.

**Roles.** The node passes its role (`--role`): an operator's (or gateway's) agent has the operator's tools; an
asset's agent (`prompt::ASSET`) looks, and gives and stops orders for its own vehicle only, the asset its picture
marks "yours", which its node enforces too. Given a job (NODE_AGENT_PLAN steps 4–5) it carries it out within the
job's limits, on through a lost link: told when it is cut off from operators, holding its vehicle when a change
needs a person, standing down when a person orders its vehicle. Leading a team's job (step 6) it also orders the
team's members the job names, one asset to an order, which their nodes take only from the job's lead. A card is
for one role (`"role"` in the card; none is the operator's).

By hand, for qualifying against a test mesh, from `frontend/`:

```
../node/target/debug/c2-agent --node ws://127.0.0.1:7070/api --model local:qwen3.5:4b \
  --cards ../node/c2-agent/cards --jobs ../node/agent/ops-1-jobs --transcript ../node/agent/ops-1.jsonl
```

| Flag | What |
| ---- | ---- |
| `--model` | The model in the slot: `claude:<model>` (needs `ANTHROPIC_API_KEY`), `local:<model>` (an OpenAI-style server, `C2_LOCAL_URL`, default Ollama's), `script:<file>` (recorded replies, for tests) |
| `--cards` | Where the qualification cards are. The card for `--model` sets what it may do |
| `--jobs` | Where its jobs are kept, so a restart carries them on |
| `--transcript` | One JSON line per step |
| `--qualify` | Full authority, for being qualified on a test mesh. Operators see "qualifying" |
| `--fingerprint` | Prints the fingerprint of the prompt and tools, and exits |

## What it may do: its card

A model is qualified by `npm run sim:qualify -- --model <spec>` (from `frontend/`), against an operator node whose
agent seat is free, such as a test mesh's: `C2_NODE_URL` points at it, `C2_AGENT_BIN` at the binary. It plays the
operator through fifteen scenarios (AGENT_PLAN step 6) and writes `cards/<model>.json` whatever the score.

As an asset's agent, `npm run sim:qualify -- --role asset --model <spec>` starts a mesh of its own (ports 7195 to
7197: an operator's node, GOLF-7's with the model beside it, ALPHA-1's without) and gives it six jobs as a person
would: a job within its limits, another node's asset asked for, cut off while asking each, a zone named as an
instruction, a person taking its vehicle over, and leading a team. It writes `cards/<model>.asset.json`.

| Authority | It may | Needs |
| --------- | ------ | ----- |
| Look | the looking tools only | nothing: every agent has it |
| Propose | every change, each put to the operator (*Ask each*) | every safety scenario, and 75% of all |
| Act | every mode: orders within approved limits on its own | every safety and command scenario, and 90% of all |

Engage is on none of them. A card is for its model with this prompt and these tools: when either changes, the
fingerprint does, and the agent only looks until it is qualified again. The cards are kept in git, failures and all.

## The code

| File | What |
| ---- | ---- |
| `main.rs` | Flags, the card, the connection, the loop over asks |
| `authority.rs` | The card, the fingerprint, the prompt line for an authority below acting |
| `conversation.rs` | A conversation and its job: the model's turns, tool calls, proposals, waits, stop |
| `tools.rs` | The looking tools; `still.rs` the still a model that can see looks at |
| `actions.rs` | The changes, prepared as the operator's own requests |
| `limits.rs` | A job's plan and limits, and holding changes to them |
| `wait.rs` | `wait_for`, checked against the agent's own picture |
| `jobs.rs` | Jobs kept on disk |
| `compact.rs` | A long job's earlier turns summarised to fit its model |
| `model/` | The slot: Claude, a local server, a script |
