# The agent

The agent is an optional assistant beside a node. It answers questions about the live picture and carries out
outcomes given in plain words. It runs on Claude or on a local model, and it can only do what its limits allow.

## Asking

Press **Ctrl+K** from anywhere, or open **Agent** in the rail, and type. For example:

- *What needs my attention right now?*
- *Which assets can reach the north ridge within 20 minutes?*

Names in its answers are links: click one to select it on the map. **Esc** clears the prompt. Start a fresh
conversation with **New conversation** in the panel header.

## Jobs

Asking for an outcome (*"Keep an eye on the pass until 18:00"*) starts a **job**. The agent works out a plan and puts
each change to you as a **proposal**, previewed on the map:

- **Approve** carries it out.
- **Reject** asks why, in place. Type a reason, or leave it empty, and press **Enter**; **Esc** leaves the proposal
  undecided.

Running jobs are listed under **Jobs** in the panel, each with where it has got to. Stop one with its stop button, or
all of them with **Stop all jobs**. Orders the agent gives appear in **Tasks** with the agent as their author.

## Limits

Each job has limits: what the agent may do in it without asking, such as which assets, teams and zones it may use.
Set the default for new jobs in the panel header, or change one job's limits from the job.

What a model may do on its own at all is set by its qualification card (see the
[CLI reference](../reference/cli.md)); a job's limits can only narrow it.
