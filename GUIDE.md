# cdesk user guide

A native terminal workspace for running coding agents and reviewing changes across repositories. The Rust preview includes the terminal UI and SQLite. You can run it without Python or a terminal multiplexer.

**[Install cdesk and connect your first agent](GETTING_STARTED.md)**

## Install

| Platform | Package | Terminal setup |
|---|---|---|
| Windows x64 | Run the MSI, then open a fresh Windows Terminal session | `cdesk --setup-terminal` |
| Debian or Ubuntu amd64 | [Add the cdesk APT source once](GETTING_STARTED.md#debian-or-ubuntu-amd64), then run `sudo apt-get update` and `sudo apt-get install cdesk` | `cdesk-setup` |

Terminal setup is optional and can change **Ctrl+V** and **Alt+Enter** across profiles. Run it as your desktop user. Launch `cdesk` from the folder containing your repositories.

### Color scheme and font

Open **Esc → Settings**. Use **Up / Down** to move between **Color scheme** and **Font**. **Left / Right** cycles through choices and **1–6** picks one directly. The screen updates as you choose. Both preferences save automatically across workspaces.

The default pairs **Phosphor** with **Departure Mono**, the pixel font from the Cobalt preview. Mix any scheme (Phosphor, Amber, Cobalt, Dusk, Newsprint or Midnight) with any font (Departure Mono, IBM Plex Mono, VT323, JetBrains Mono, Space Mono or Fira Mono). Midnight with Fira Mono restores the previous look.

Use `cdesk.cmd` on Windows or `cdesk-gnome` on GNOME Terminal for live font changes. APT installs the bundled fonts system-wide. On Windows the terminal setup registers fonts for your account. The package includes the font licenses. The terminal shares the font across tabs using the **cdesk-contrast** profile. Other terminals, including GNOME Console, use their own font and show cdesk color changes immediately.

### First launch from a work folder

Open a terminal in the folder containing your repositories and run `cdesk`.

1. In **Agent setup**, select [Codex](https://developers.openai.com/codex/cli/) or [Claude Code](https://code.claude.com/docs/en/setup) with the arrow keys. cdesk detects installed CLIs. If yours is missing, Ctrl+click the installation link, then press **Enter** to check again. Use **e** to enter a full executable path if needed.
2. Press **Enter** to check sign-in and read the model list. If you need to sign in, press **Enter** again to run the CLI’s own login in this terminal. cdesk checks again when you return.
3. Review the model and press **Enter** to use the CLI for all six roles, including PrePR. Only this connection is enabled for automatic routing. Press **n** for a task or **m** to choose different models and reasoning effort. Setup sends no test prompt.

**Esc** defers setup. Press **Enter** on the empty board to return. To verify or edit a CLI later, open **Esc → Subscriptions & API keys**, select a CLI and press **Enter**. Rechecking an existing connection keeps model assignments and routing preferences.

The executable path, model catalog, routing preferences and shortcuts are saved once per user in `settings.json` under `%LOCALAPPDATA%\cdesk-rust` (Windows) or `${XDG_STATE_HOME:-~/.local/state}/cdesk-rust` (Linux). `CDESK_HOME` overrides that directory. Your CLI manages sign-in. The workspace’s `.cdesk-rust/workspace.json` contains its layout, with no credentials or connection settings.

### Windows

The MSI installs per user under `%LOCALAPPDATA%\Programs\cdesk`. To configure Windows Terminal, open it once and run `cdesk --setup-terminal`.

Setup adds the cdesk-contrast profile and [unbinds the two shortcuts](https://learn.microsoft.com/en-us/windows/terminal/customize-settings/key-bindings#unbind-keys-disable-keybindings) **across all profiles** in the selected Terminal edition. Other terminal apps will handle Ctrl+V and Alt+Enter themselves. Standard Windows Terminal paste remains on Ctrl+Shift+V. Setup prints the settings file it selects, preferring Stable when multiple editions have settings.

Before changing existing bindings, setup saves the original file next to it as `settings.json.cdesk-<id>.bak`. To undo, copy the original entries for those two keys from the backup into the current settings. This preserves unrelated edits made since installation.

### Linux

Run `cdesk-setup` inside your GNOME desktop session. Clipboard support uses `wl-clipboard` on Wayland and `xclip` on X11. Use `cdesk` in your current terminal or `cdesk-gnome` to open a dedicated GNOME Terminal profile with a block cursor and live font switching. GNOME Console uses its built-in shortcuts and font.

GNOME Terminal shortcut changes apply across its profiles. Setup only changes actions occupying Ctrl+V or Alt+Enter. It moves paste to Ctrl+Shift+V and fullscreen to F11 when available. Other conflicting bindings are disabled. The installer prints the backup path if it changes any shortcuts. Use `cdesk-setup --restore-keys PATH_TO_BACKUP` to restore them. The restore skips shortcuts you subsequently edited.

## Local voice input

Select an agent or open a text field and press **F8**. Wait for the microphone meter, speak, then press **F8** again. The transcript goes into the draft at the original cursor or selection. Edit it before sending with **Alt+Enter**. **Esc** discards the recording or cancels transcription and keeps the draft. API key fields disable dictation.

**Esc → Settings → Voice input → Enter** opens a scratch field for testing without sending anything. **Keyboard shortcuts → Dictate** changes the key across editors. Choose F5–F12, optionally with Shift.

On first use cdesk downloads the 465 MiB multilingual [Whisper Small model](https://huggingface.co/ggerganov/whisper.cpp/blob/main/ggml-small.bin) and checks its SHA-256. Press **F8** again when ready. The model lives in `voice/ggml-small.bin` under the per-user cdesk directory.

Each recording uses the system microphone for up to two minutes. The local CPU helper picks English or French from the opening speech and transcribes in that language. Start another recording to change languages. Audio stays in memory. The microphone closes before transcription and the model unloads after three idle minutes. Only draft text that you choose to send goes to the agent.

The packaged x86-64 helper requires AVX2. The Linux helper targets glibc 2.28 or newer with desktop audio. If the meter stays flat, check the default input device and microphone permissions.

## Reading the top bar

**CPU**, **MEM** and **GPU** show recent activity as solid columns. Taller columns mean higher usage. **TOK** and **WK** fill from left to right with a shaded edge and change color at 85% used.

**TOK** shows how much of the selected agent’s context window is full. The bar fills from left to right. **60k/80k** means about 20,000 tokens remain. The reading can fall when the provider compacts a conversation.

cdesk uses the window reported by the CLI, then the selected model’s catalog entry if available.

**WK** shows the percentage of the selected agent’s provider-wide weekly allowance used. Codex and Claude Code can supply a seven-day reading during a run. With the built-in Codex subscription enabled, cdesk also checks the account in the background when the last reading is over five minutes old. This check sends no task content and starts no model turn. Missing and expired readings appear as **--**.

## Start a board

Open a terminal in the folder containing your repositories and run `cdesk`.

Each launch folder has its own board. cdesk searches that folder for repositories and creates `.cdesk-rust/workspace.json` there on startup. Launch from the same folder again to resume its board.

To open a different board, launch cdesk from that folder or use `cdesk --workspace FOLDER`. **Esc → Workspaces** lets you save or apply a template. Settings, connections and templates are shared across folders.

Install Git and log into the CLI you want to use. Open **Esc → Subscriptions & API keys** and select a connection with **Up/Down**. **E** edits the executable and **R** refreshes the model list. For API connections, **K** stores a key and **U** edits the URL. **N** adds an OpenAI Responses-compatible endpoint.

Press **Right** to browse models, **Up/Down** to move and **Space** or **Enter** to toggle the selected model. If the list is empty, **Right** requests it from the provider. Press **Left** or **Esc** to return to the provider list, where **A** enables or disables the whole connection for the harness and **R** refreshes the models.

Only checked models appear in the model pickers, including Agent Override, task overrides and PrePR’s Review model. **A** controls automatic routing separately. You can still choose checked models manually when the provider is disabled for the harness. Changes save automatically, preserve existing assignments and leave active runs alone. New models start checked.

The Anthropic connection uses Claude Code. Saved keys are bound to their connection. Linux key storage uses `secret-tool`. Alternatively, set `OPENAI_API_KEY` or `ANTHROPIC_API_KEY` for those API connections.

Create a project with **o** or start directly with **n**. Describe the task and send with **Alt+Enter**. A new provider asks for approval. The agent should discover the relevant repositories and attach only the worktrees it needs. Choose a trusted folder and verify the checks in **g** and **r**. See [the harness guide](harness.md) for model routing, tool permissions and review feedback.

| Board key | Action |
|---|---|
| Tab, Shift+Tab, 1–9, 0 | Select a project |
| Up, Down | Select an agent |
| o, Shift+O | Create or edit a project |
| n, u, Shift+F2 | New task, new subtask, edit the selected row |
| F2 in a task, project or agent form | Cycle colors, including None |
| F3, F4 in a new task | Choose a model, then cycle its effort before starting |
| F3 in an agent form | Cycle symbols, including None |
| v → Task color | Press Enter to cycle the current task’s color |
| Enter, Alt+Enter | Type beneath the conversation, then send or steer. Enter adds a line while typing. Esc cancels |
| Ctrl+V | Paste text into any field, or attach images to a message |
| Page Up / Page Down while typing | Scroll the conversation without moving the caret |
| Shift+N | Inspect or append notes |
| m | Open Models, also available from the Esc menu. Agent Override sets one model for all tasks, including PrePR |
| Left / Right in Models | Change and save reasoning effort immediately |
| Enter in Models | Browse models. Tab and Shift+Tab jump between providers. Enter selects and saves. Esc goes back |
| p, g, t | Plan, Git history, foreground task shell |
| r | Snapshot the selected task in PrePR, even while its agents work |
| Alt+B, Alt+R | Return to Tasks or the selected task’s saved PrePR |
| v | Project and task actions |
| z | Show or hide completed and cancelled tasks alongside active work |
| Delete, Shift+U | Remove from board, restore last removal |
| ? | Open keyboard shortcuts |
| Esc | Go back or open the main menu |
| Ctrl+C | Copy selected text. With no selection, cancel the editor or exit the board |
| Ctrl+click | Open a web link, source location or attachment |

Project tabs show one dot per running agent. Zero is blank, one through eight use ⠁ ⠃ ⠇ ⠏ ⠟ ⠿ ⡿ ⣿ and nine or more use `*`. Change the display in **Esc → Settings → Project badges**. Use **Activity marker** in the same menu to select a spinner.

Use either **Left Alt+Enter** or **Right Alt+Enter** to send or save. Text fields also accept **Ctrl+Alt+Enter** for keyboards that report Right Alt as AltGr. In a multiline draft, **Enter** inserts a newline.

Use **Esc → Settings → Keyboard shortcuts** to remap actions. **Tab** switches between board and PrePR bindings. To restore a section, select its last row and confirm. Other sections keep their custom keys. Use **+** and **-** for font size in a foreground Windows Terminal titled cdesk. On Linux use your terminal’s font shortcuts.

## Selecting text and opening links

Your messages have a blue **You** label and a shaded background. Agent replies start with the agent’s name in green. When a message extends above the conversation, the speaker stays visible at the top. Selecting text across messages copies the body text without the speaker labels.

Read messages and review replies with **bold**, *italic* or ***both*** using Markdown. Wrap words in `**double asterisks**` or `*single asterisks*`. Underscores work too. Drafts and code keep the literal markers. Selecting and copying a rendered phrase copies its visible text.

Markdown headings appear in bold light blue. The reader hides the heading markers and keeps the original Markdown in the editor.

Markdown tables align to the available space. Long cells wrap within their column. In a narrow pane, each record stacks its labels and values.

Drag over text and press **Ctrl+C** to copy it to the system clipboard. **Esc** clears the selection. In PrePR, start on the code to copy one side of the diff without its line numbers. A drag covers visible rows. Scroll to the section you want first.

In a text field, use **Shift+arrows**, **Shift+Home** or **Shift+End** to extend a selection. **Ctrl+A** selects the entire field, including text outside the viewport. Typing or pasting replaces the selection. Masked API keys cannot be copied.

**Ctrl+click** a light blue link to open it. Conversations and inline review replies show Markdown link titles. Hover to highlight a link and preview its destination in the footer. Terminals with pointer shape support also show a hand. Local HTML pages, images and PDFs open in their default desktop apps. This works for task files, workspace files and newly attached documents. Source code stays in the line-numbered preview. On Linux, cdesk uses `xdg-open`.

On Windows, **Ctrl+click** an `.exe` link in a task to see the program name and full local path. Press **Y** to run it from its build folder, **F** to show it in Explorer or **Esc** to cancel. Only run programs you trust. Your draft stays open. Links to archives such as ZIP and TAR.GZ show the file in Explorer. On Linux, archive and Windows executable links open the containing folder. Attachments keep their preview behavior.

Use the arrow keys, Page Up, Page Down or the mouse wheel to read the file. **Esc** returns to the conversation and keeps your draft. The read-only viewer looks in the task’s worktrees first, then in the workspace. It supports UTF-8 text files up to 2 MiB.

## Dropping files and pasting text

Drop one or more files from your file manager onto the terminal. Select an agent first, or drop them into a task description, message or PrePR comment. Wait for the attachment labels, check the draft, then press **Alt+Enter** to send. Backspace after a label or Delete before it removes the staged copy.

Terminals can deliver drops as quoted paths, file URLs or a burst of keystrokes. A terminal paste containing only existing absolute file paths can look identical to a drop. Use cdesk’s **Ctrl+V** to paste a plain-text path literally. If the terminal does not forward drops, copy the files in the file manager and use **Ctrl+V**.

**Ctrl+V** pastes at the block caret in every text field. Single-line fields scroll horizontally and turn embedded line breaks and tabs into spaces. Multiline fields keep line breaks, tabs and indentation. Pasting leaves the text in the editor for you to check.

For messages, you can also paste screenshots or copied files. Repeat to mix files and text in one draft. Pasting with an agent selected on the board opens the message editor.

Your terminal must pass **Ctrl+V** through to cdesk for images. If only text arrives, run the [terminal check](#install) for your platform. Portable launches skip shortcut setup.

Images appear as compact local links such as **[Image #1]**. Other files have a numbered label with a shortened filename. Ctrl+click a text attachment to preview the staged copy. When you send, the CLI receives images as image inputs and other files as references to their local copies. Its permissions and available tools determine what it can read. In-turn tool questions and approval dialogs only accept text.

**Sharing within a task** starts when you send with **Alt+Enter**. The lead, subtasks, monitors and PrePR can open sent files in `./.cdesk-attachments/` from the task’s working directory. You can paste into any of their conversations. These local copies sit outside the repository checkouts. Only the direct recipient gets the image automatically. Other agents can read relevant files on demand using their configured provider. Unsent drafts stay out of the folder. When you resume an older task, cdesk restores available files from its sent messages.

Text keeps indentation, tabs, line breaks, Markdown and trailing spaces. Tabs display at four-column stops. Windows line endings become LF. Fonts, rich-text styling and HTML layout are not imported.

Submitted copies stay in the local cdesk data folder under `attachments` for history. Templates exclude attachments. cdesk recognizes PNG, JPEG, GIF and WebP images and converts Windows bitmap screenshots to PNG. One message can include up to 16 files totaling 32 MiB. Provider and model limits can be lower.

## Working with multiple agents

Press **u** to add a subtask beneath the lead. Name it, press **Enter**, then type the assignment and send with **Alt+Enter**. Each subtask has its own agent. On its first turn it gets the task title and a short update from its teammates. On later turns it gets only changes since its last update. Each task has its own [shared context](harness.md#shared-task-context).

If an agent asks a question after a progress report, the report stays in the conversation. The question opens in the usual choice dialog. Press the letter beside an answer or **O** to write your own. After **Esc**, select the waiting agent and press **Enter** to reopen it.

## Harness subtasks

The lead divides independent work into subtasks. Each appears indented below the lead with a short name, its own status, model and effort. Select a subtask to see its conversation. Press **Enter** to steer it.

The lead sees which subtasks are available and what they last worked on. For example, a follow-up review called **Verify** can continue **Audit** under its original name, with its conversation intact on the same provider. Ask the lead for an independent second opinion if you want a fresh conversation. Subtasks you created with **u** stay under your control.

For detailed findings, the subtask writes a short summary for the lead and keeps the full answer in its own conversation. **Ctrl+click** **Full report** in the lead’s conversation to open the saved Markdown. The lead can read the same file when it needs evidence. If a summary or file is missing, cdesk forwards the whole answer.

When a subtask started by the lead fails or needs information, its row shows **Blocked**. The lead receives the findings and missing details, tries to resolve them, and asks you only for decisions it still needs. A run you start directly can ask you questions. Requests for provider or command permissions still require your approval.

Ask the lead to monitor a build. A separate subtask runs on the Monitor route. Select it to see readings together in a **Monitor log**. Keep talking to the lead while it runs. The lead receives a brief final result and can resume dependent work automatically.

Use **Esc → Settings → Harness subtasks** and **Left / Right** to set the maximum per task. The default is three, including automatic monitors. Zero turns delegation off. Manually created subtasks and PrePR are separate.

**m → Models** controls which model and effort handle Fix, Plan, Review, Test and Monitor assignments. A task or global override runs directly.

## Choosing a model

While writing a new task with **n**, press **F3** to browse checked models grouped by provider. Use **Up/Down** to choose a model or **Tab** to jump to the next provider. Press **Enter** to return to the draft with your selection. **F4** cycles the selected model’s effort. The draft shows the model and effort that will handle your first message. Only **Alt+Enter** starts the task.

**Esc** in the picker keeps your previous choice. Select **Use Settings** to inherit the global override or automatic routing.

- **v → Model override** sets a model for the selected task. All its agents and PrePR use that model. Select **Use Settings** to clear the task choice.
- **Esc → Models → Agent Override** sets one model for all tasks without their own override. **m** opens the same Models page. Choose **Disabled** to clear the global override. The Effort column stays blank until you select a model.
- With neither override set, the harness selects models by operation and PrePR uses the Review row.

Press **Enter** to open the grouped list. **Up/Down** moves through models across providers. **Tab** and **Shift+Tab** jump between groups, and **Ctrl+R** refreshes the highlighted provider. Press **Enter** to select a model. Back on its menu row, **Left / Right** changes effort. Both choices save automatically. Overrides take effect on the next run. Steering an existing run keeps its current model.

An override runs the selected model directly, without lead routing, specialist calls or automatic provider fallback. Connection approvals still apply. Old per-agent pins do not become task or global overrides automatically.

## Connection recovery

**Reconnecting** means the provider CLI is handling a dropped connection. **Retry 8s** shows the time before cdesk tries again. You can send another message while waiting. Choose **v → Pause** to stop retries for the task. These indicators also appear in PrePR discussions.

cdesk retries temporary network failures up to eight times with delays from two seconds to one minute, using the same provider and model selection. If the CLI rejected the request before starting, cdesk keeps the original prompt and attachments. For accepted turns it reopens the same conversation and asks the agent to verify progress before continuing. Unconfirmed delivery, an outstanding tool call, or an approval in the turn stops automatic retries. Check the last action before sending a follow-up. Sign-in, billing and permission errors require attention.

**Quiet 1m** means the CLI has sent no progress for a minute. After ten minutes of silence cdesk stops the turn and keeps its conversation. **Tool 1m** means a tool is still open. A quiet build or monitor can keep running.

## Project and task actions

Press **v** on the board and **Home** to jump to **New project**. **Edit project** changes the current tab’s name and color. **Remove project** asks for confirmation and leaves worktrees on disk. If the last removal was a project, **Restore project** brings it and its tasks back. The menu also works when the board is empty.

Press **v** on an agent to manage the whole task. **Pause** stops active agents. **Resume** asks those agents to continue their conversations. **Complete** marks finished work done once agents stop. **Cancel** asks for confirmation before stopping agents and marking a task cancelled. Both outcomes keep the messages, branches and worktrees.

Press **z** to include completed and cancelled tasks in the sidebar. Select one with the arrow keys and choose **v → Reopen**. cdesk automatically recreates missing worktrees from the saved local branches before returning the task to active work. Existing checkouts and local edits stay in place. Agents wait for your next message.

Use **v → Remove clean worktrees** on a finished task to free disk space while keeping its branches. If a branch or repository is unavailable when you reopen the task, cdesk keeps the task in history and shows the error. Fix the issue and choose **Reopen** again. The retry only recreates worktrees that are still missing.

When opening an older board, cdesk ignores the former archive flag. Unfinished tasks reappear on the board and finished tasks remain accessible with **z**. The previous shortcut for showing completed tasks now controls task history.

## Review

Press **r** on any agent to capture the changes currently on disk across that task’s worktrees. Agents keep working. PrePR stays on the saved files, including files you open later. **Shift+R** takes another snapshot, and **Alt+R** reopens the last saved one. If you open PrePR before the first edit, use **Shift+R** once there are changes.

Repositories are read in parallel. A snapshot covers a short interval, so edits across repositories may be captured at slightly different times. If a concurrent save or commit interrupts a read during a run, cdesk retries that repository once. A failed capture leaves the previous review available.

The review list hides tests initially. **Right** moves from the file list into code and **Left** moves back. In split view, the arrows move through Files, Old and New in screen order, skipping empty sides. **Up / Down** moves through files or lines in the selected column. Use **[** and **]** to change files, **t** to toggle tests, **1**, **2**, **3** for side by side, unified or raw views. **Page Up / Page Down** expands up to 20 lines in the chosen direction. **v** marks a file viewed.

Press **Enter** on a line to start a discussion or continue the newest open thread on that side. The composer opens below the code. **Enter** adds a newline, **Ctrl+V** pastes text or images, **Esc** cancels and **Alt+Enter** sends directly to PrePR. The reply appears beneath the line. Use **c** for a separate thread on a line that already has one, or **Shift+C** for a whole-file note.

On refresh, unresolved comments and replies follow unchanged lines to their new positions on the same side of the diff. File notes follow the file. If a line changes, disappears or cannot be matched reliably, **d** shows the thread as **Outdated** with its original line. Removed files keep their threads there too. You can still reply or resolve the thread. **Enter** on a current thread jumps to its line. Resolved comments stay in history.

If the reviewer is busy, messages show **Queued** and send automatically on the next turn. You can switch projects while waiting. Open **d** for full threads, including older replies. Scroll with **Page Up / Page Down**, press **a** to reply, **Alt+Enter** to send or **x** to resolve or reopen. Answers, clarification requests and blockers stay open. **Shift+F** remains available for manually retrying unsent threads or sending general feedback.

The agent can request resolution for an edit it made. cdesk checks the new local commit and the file against the reviewed snapshot, then publishes the updated task snapshot and closes just the verified threads. A new snapshot waits for an active draft before replacing the diff. Refreshing, marking viewed or finishing a run never resolves a thread by itself. Only unchanged files retain their viewed marks. **Shift+A** opens the review agent’s full conversation.

**e** opens the current worktree file in `VISUAL` or `EDITOR`, defaulting to nvim on Windows and vi on Linux. It may have changed since the snapshot. Use **Alt+B**, then **v → Complete** to finish a task.

## Submit from PrePR

Press **Ctrl+S** in the file list or code view to open Submit. All changed repositories start selected. Use **Up / Down** and **Space** to change the selection. The unviewed count includes hidden tests. Open discussions stay open. Review these counts before continuing.

| Key | What happens after confirmation |
|---|---|
| A | Make one local squash commit per selected repository |
| B | Commit and push the task branches to origin |
| C | Commit, push and open a GitHub pull request per repository |
| D | Commit, push and open a draft GitHub pull request per repository |

The editor opens immediately with a local draft. If you chose a Review model or set an override, PrePR sends it the task title and excerpts of the selected diffs to refine untouched drafts without asking again. If the provider chooses the model and the task has yet to approve that connection, press **Y** to use it or **N** to keep the local draft.

Edit the first line and the short bullets below it. For a task named `#1234 Fix stale results`, a typical message might read

```text
[#1234] Fix stale results - cancel old queries

- Cancel pending requests
- Test rapid input
```

Without a ticket number, the title starts with the task name. Use **Tab / Shift+Tab** to switch repositories. The commit and its PR share the edited text. Press **Alt+Enter** to preview all selected messages and destinations, **N** to edit again or **Y** to submit. After success, **Esc** returns to PrePR. **C** completes the task if you submitted all repositories.

Wait for the task’s agents to finish before submitting. If files have changed, use **Shift+R** to review the latest snapshot. Submitting combines agent commits and the reviewed working changes into one commit on each selected task branch. The original checkout stays on its branch. cdesk saves the previous tip under `refs/cdesk/before-submit/<task-branch>/<old-commit>`. It uses Git’s `commit-tree` without running commit hooks.

Pushes use the configured origin and never force-push. PRs require a github.com origin and an authenticated GitHub CLI (`gh`). Check the result for commit IDs, pushes and PR links. If a later operation fails, earlier successful operations remain in place.

## Data and compatibility

Codex agents, specialists and PrePR use a separate session folder and index under `~/.codex/cdesk` (or the `cdesk` subfolder of your existing `CODEX_HOME`). New conversations stay out of desktop Recents. cdesk applies these settings only to the Codex processes it launches.

Sign in once with your regular Codex CLI. For a file-based login, cdesk links the existing login, its lock and your configuration file. Codex handles credential refresh. This requires file symlinks (Developer Mode on Windows). If sharing fails, cdesk reports an error and keeps your histories separate. API endpoints and custom CLI wrappers get separate profiles under the cdesk data directory without a link to your subscription.

When upgrading from a build that used desktop history, preserve each existing cdesk session log in the same dated subdirectory under the private profile’s `sessions` folder. Verify that the private copy resumes before archiving the desktop entry. cdesk leaves desktop chats alone at startup.

This release starts separately from the Python board. It does not migrate or overwrite its active agents, worktrees, credentials or reviews. Pick a new task when trying the real Rust board. Avoid assigning the same active work to both boards. The new user directory defaults to `%LOCALAPPDATA%\cdesk-rust` on Windows and `$XDG_STATE_HOME/cdesk-rust` or `~/.local/state/cdesk-rust` on Linux. Override it with `CDESK_HOME`. The Git-ignored workspace file contains a layout summary. The full state stays in the user directory and is keyed by the workspace’s absolute path. Copying the layout file alone does not transfer a board.

Task and PrePR views share a native terminal process. Opening a foreground shell or editor temporarily suspends interaction with the board. The review database is local. This preview does not provide the previous external PrePR server, watcher, phone preview or legacy tmux pane management. Model lists, reasoning effort and approval support depend on the CLI and endpoint. In-flight provider settings take effect on the next run. Historical cost reporting and price-based fallback ranking are outside this preview.

## Build and verify

Use a recent stable Rust toolchain with edition 2024, a C compiler and Git. No GUI toolkit or server is needed. For optional voice support also build the [native helper](PACKAGING.md#build-from-a-clean-release-commit).

```sh
cargo build --locked --release --bin cdesk
cargo test --locked --release --features fixtures
cargo clippy --locked --release --all-targets --features fixtures -- -D warnings
bash tests/install-linux.sh
cargo run --locked --release --example benchmark
cargo run --locked --release --example benchmark -- --modified
cargo run --locked --release --features fixtures --example paint -- PATH_TO_REVIEWS_SQLITE SNAPSHOT_ID
```

The CLI fixtures run offline and only build with the fixtures feature. The synthetic benchmark uses a disposable Git repo with 1,855 files. The mixed case has 1,402 deletions, 305 additions and 148 moves. The alternate case modifies all 1,855 files. Capture, SQLite publication, metadata loading and file selection with histogram diff are timed separately. The paint example measures a 194×51 Ratatui test terminal including layout, highlighting and cell updates. Its timing excludes physical terminal latency.

## License

Copyright © 2026 demo-kode. cdesk is free software under the [GNU General Public License, version 3 only](LICENSE). It comes without warranty. The [third-party notices](THIRD-PARTY.txt), [Prompt Terminal attribution](PROMPT-TERMINAL-LICENSE.txt) and bundled font licenses cover their respective components.

Each public binary release should include its matching source archive, build scripts and dependency sources. See [packaging](PACKAGING.md) for build and publication instructions.
