# cdesk Rust harness

The board maintains one conversation per agent. It runs the configured CLI in the task’s work folder. The CLI calls cdesk’s local MCP server to discover checkouts and attach shared Git worktrees. A second agent on the task gets the same directories. A new task gets fresh worktrees.

## Routing

- **n → F3** sets a task override before the first run. **Enter** selects a model and returns to the draft. **F4** cycles effort. **Alt+Enter** creates the task with the override already applied to the initial request.
- **v → Model override** applies to every agent in the task, including PrePR. Choose **Use Settings** to inherit the global choice again.
- **Esc → Models** or **m** opens Models. Set **Agent Override** for all tasks without a task override, including their reviews. Choose **Disabled** to return to the saved routes.
- Press **Enter** to browse models grouped by provider. **Up/Down** moves through the list. **Tab** and **Shift+Tab** jump between groups. **Enter** chooses a model and **Esc** cancels browsing. On the menu row **Left / Right** changes effort. Changes save automatically and apply to the next run.
- An override runs the chosen model directly without lead routing, specialist calls or fallback. An unavailable model stops the run. Existing runs keep their model until they finish.
- In **Esc → Subscriptions & API keys**, **A** enables or disables the selected provider for the harness. Only the CLI chosen at first setup starts enabled. **Right** opens the provider’s model list. Move with **Up/Down**, **Page Up/Down**, **Home** or **End**, then press **Space** or **Enter** to toggle a model. **Left** or **Esc** returns to the provider list.
- Every model picker shows only checked models. **A** controls whether the harness can choose the provider automatically. A provider with the harness disabled still offers checked models for Agent Override, task overrides and PrePR Review. Unchecking a model leaves existing explicit assignments in place. Recheck it in Subscriptions to select it again.
- Unchecked model names are saved separately for each connection, even when a model disappears from the catalog. New models start checked. **R** refreshes the catalog. Harness changes apply to the next run.
- With automatic routing, the lead can ask for several helpers in parallel or request them in sequence. The harness selects the model and effort for each assignment. The lead verifies results and finishes the task.
- Automatic operations try the preferred model, then other configured roles and enabled CLI logins. If the preferred model is excluded, remaining checked models on that connection can serve as fallbacks. A paid API connection still needs a configured role. Selection checks the executable, credentials, tool support, effort, estimated prompt size and any recent quota reset signal.
- A new connection requires approval per task. A fallback requires confirmation even for an already approved connection. Failed requests are never retried on another provider automatically.
- For an unconfigured Codex login, cdesk can read the CLI configuration and model catalog before asking for permission. No task contents are sent during that lookup. If the provider supplies a preferred model and effort, the prompt names them and cdesk requests those values. Missing information stays visible as “Provider decides” or “Not specified”. Select explicit values under **m** to control the next run.
- Approval and input dialogs identify the task, agent, model and effort. **Y** approves and **N** declines. A custom reply to an approval also declines it. For questions with choices, press the displayed letter, or press **O** for Other and send with **Alt+Enter**. **Enter** opens a free-form reply when no choices were offered. Press **Esc** in the reply box to return to the question.
- A new run uses the latest saved settings. An active run retains its original settings. A change of connection starts a new provider thread. Worktrees and plans stay in place.
- **Enter** on a line in PrePR opens the composer below the diff. **Alt+Enter** sends a comment, file note or follow-up directly to the task’s review agent. It uses the task override first, then Agent Override, then the Review model. **Shift+A** opens its conversation.

## Delegation

The main agent coordinates the task. Its prompt encourages parallel investigations, independent tests, review and edits to disjoint files. It handles small or tightly coupled work directly. A batch shares the task worktrees and repository catalog. Each helper has its own CLI session, public messages, context meter, approvals and controls. Only the lead can recruit helpers. cdesk disables native delegation tools for these CLI runs.

**Settings → Harness subtasks** saves a limit from zero to eight, initially three. Zero disables delegation. The limit bounds automatic subtask rows in a task and assignments in a single lead run, including sequential batches. Lowering it leaves existing conversations intact. Monitors count toward the same limit. The lead, manual subtasks added with **u** and PrePR have separate rows. A model override bypasses delegation.

The lead returns `CDESK_SPECIALIST` followed by a JSON array of assignments. Each has a short one-word name, operation, goal and optional check or evidence. A single object also works. Only the Fix, Plan, Review, Test and Monitor routes are available. Model IDs in assignments have no effect. Review helpers use the Review model subject to the harness permissions. They inspect changes independently of PrePR discussions.

Before each turn that can delegate, the lead gets a compact list of existing subtasks, their operations, availability and up to 96 bytes of their last assignment or public update. The board refreshes it between batches. Manual subtasks appear for coordination only. PrePR stays separate.

For related work the lead can select an available specialist by adding `"reuse":"Audit"` to an assignment. Its operation must match. The existing sidebar name and conversation stay together, even if the proposed name differs. Without a preference, cdesk favors an exact name within the operation, then the most recently active available specialist for that operation. A change of provider starts a new provider conversation.

For unrelated work or an independent second opinion, the lead can request `"fresh":true`. cdesk creates a row when space permits. At the limit it recycles the least recently active available row, retaining its visible history and starting a fresh provider session. Working, paused and waiting subtasks keep their slots.

Each subtask writes its own handoff in the same response. The summary covers the conclusion, evidence, blockers, uncertainty and required next step. A detailed response uses `## Summary` and `## Full report` headings. The lead receives the complete summary and a relative link to the original Markdown in the task’s `.cdesk-reports/` folder, outside repository checkouts. The user can Ctrl+click the link or open the subtask’s conversation. Short answers pass through in full. If either section is missing or saving fails, the lead receives the complete reply.

On startup, cdesk checks older clipped handoffs against saved public replies in the same task. It restores an exact, unambiguous match without a model call. User directions sent to the lead during a foreground batch accompany its next turn. To steer a subtask directly, select its row and send a message.

### Background monitoring

A simple instruction such as **monitor the build** starts a Monitor subtask directly. For multi-step requests the lead delegates a Monitor with a target and a stop condition. Its run owns a separate session and repository catalog. Select its row for a grouped log of public readings. New task context uses only the latest reading. The lead stays available.

When the monitor finishes, cdesk posts its handoff in the lead’s conversation using the same summary and report format. With `"wait":true` the lead also resumes for a dependent step once it is free. Successful results wait for other requested dependencies. A blocked monitor launched by the lead reports back even without `"wait":true`. The lead can address that blocker while other monitors continue. Active turns and pending questions take priority. Stopped monitors, cancelled work and declined approvals do not trigger a continuation.

## PrePR discussions

Each numbered thread keeps its own messages and authors. The agent sees the code line and the conversation, including follow-ups. Other answered threads provide context only. Replies appear below the matching code line. **d** opens the full history. An explicit reply to an outdated thread asks about the original code and cannot automatically resolve it.

Each task runs one reviewer at a time. Comments submitted during a turn queue for that task. The next turn includes only the latest unanswered messages you submitted, with their thread history. Resolving a queued thread removes it from consideration. cdesk retries missing replies once. If you close cdesk with pending messages, the comments stay saved. Use **Shift+F** to retry unanswered current threads after reopening.

The agent answers questions, asks for clarification or reports a blocker in the thread. These replies leave the decision to you. For a requested code change, the agent should run relevant checks and commit only its edits locally, one commit per repository for the round. It reports the checks and commit ID. cdesk checks that the cited commit is a new branch tip that touched the reviewed file, that the file has no further tracked edits and that the published diff changed for that file. It records the reply, snapshot and resolution together. Results that cannot be verified, including fixes entirely in another file, stay open for manual review. cdesk does not independently rerun the reported checks.

If you add a follow-up or resolve a thread during a run, its earlier response cannot change that thread. A concurrent snapshot refresh prevents automatic resolution against the older snapshot. Publishing here saves a local task snapshot. PrePR does not request a push.

## Shared task context

For a task with several agents, cdesk maintains `tasks/<task-id>/context.json` in its local data directory, alongside the task’s `work` folder. The file holds the task title and up to 24 agents, most recently updated first. Each entry contains a name, status and up to 144 bytes from the most recent public message or monitoring reading. Agent notes, attachments, private reasoning and draft text stay out of this snapshot. Keep sensitive information out of titles and public updates.

On a new conversation, cdesk includes the goal and recent teammate updates. When a conversation resumes, cdesk sends only changes that agent has yet to receive. Each update has a 768-byte limit. Additional entries can follow on later turns. This also applies to the task’s PrePR agent. No background model runs are needed. The board supplies this context directly, so editing the snapshot file has no effect on prompts.

## Interaction

**Enter** opens the composer. **Alt+Enter** starts, replies or steers. The Codex transport addresses a steering request to the current turn. Public messages and designated monitoring readings enter the transcript. Tool chatter and reasoning events are excluded. **Shift+N** appends private agent notes. Ask the agent to read notes or start a message with `/notes` to send them.

Agents can finish a report with `NEEDS_INPUT` on its own line, followed by the question and one choice per line (`A)`, `B)`, `C)`). For the lead and runs you start directly, cdesk opens a dialog with those choices and **Other**. Earlier lists stay in the report.

For a run started by the lead, an unanswered question or runtime failure ends the assignment as **Blocked** and returns its partial findings, question, choices or error to the lead. This includes native CLI requests for information. cdesk supplies no invented answer. The lead uses the existing context and permitted checks first, and can ask you about any remaining decision. You can still start a direct conversation on the same row. Provider, command, network and file permission requests continue to use the approval dialog.

The Codex transport uses workspace-write and on-request approvals. A permission request is limited to the turn. The Claude transport uses Claude Code’s acceptEdits mode and its own permission behavior. Commands and network access remain subject to the installed CLI and operating system. The task directory is a working convention and the app does not provide a separate operating-system sandbox.

An agent can request a push of a clean, committed task branch by ending its answer with `NEEDS_INPUT` and then `CDESK_PUSH <repo>` on the following line. cdesk displays the destination and commit, then rechecks the proposal before a confirmed push. Declining leaves the branch local. This flow does not intercept commands independently run in a shell.

**PrePR → Submit** opens with **Ctrl+S**. Drafting uses the task override, Agent Override or Review model in that order. Choosing a model authorizes it to draft the message without a separate prompt. This permission applies only to drafting. If the provider chooses the model, PrePR still asks before using a connection the task has yet to approve.

One request sends the task title and selected diff excerpts from the saved snapshot, capped at 24 KB of patch text across repositories. Agent transcripts stay private. If you decline, the request times out or the response is invalid, the local draft stays editable. The editor preserves your changes when the model replies.

Drafting cannot approve submission. **Alt+Enter** previews the squash, branch, destination and message per repository. **Y** approves that proposal. cdesk rechecks the snapshot, branch tip, index, working tree and destination before writing. Local commit, push, PR and draft PR are separate choices.

## Storage

cdesk searches only the launch folder or the folder specified by `--workspace FOLDER` for repositories. It writes a Git-ignored layout summary to `.cdesk-rust/workspace.json` under that root. The local user data directory contains the task manifests, worktrees, conversations, templates, settings and review database. Linux uses Secret Service for saved keys and Windows uses user-scoped DPAPI. CLI subscriptions use the CLI’s own login. Treat the state directory and snapshot database as private source material.
