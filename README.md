<h1 align="center">
  <img src="docs/images/cdesk.png" width="88" alt=""><br>
  cdesk
</h1>

<p align="center">
  <strong>A terminal harness for Codex and Claude Code</strong><br>
  Use both on the same task with your existing subscriptions. Review changes across repos in one place.
</p>

<p align="center">
  <a href="https://github.com/demo-kode/cdesk/releases">Downloads</a> ·
  <a href="GETTING_STARTED.md">Install</a> ·
  <a href="GUIDE.md">User guide</a> ·
  <a href="harness.md">Model routing</a> ·
  <a href="GUIDE.md#build-and-verify">Build</a>
</p>

[![Task board with four projects, a lead agent, and three subtasks working on resumable uploads](docs/images/board.png)](docs/images/board.png)

## One task, two repositories

To add support for resumable uploads, Codex updates `sync-cli` while Claude changes `storage-api`. A third agent tests what happens when the connection drops.

- **Git worktrees** keep parallel tasks isolated. The lead finds the repos it needs and creates a worktree in each. Subtasks share the worktrees and a short progress summary.
- **Model routing** assigns a model and reasoning effort to each role. The lead can delegate up to three subtasks by default. Override routing to use one model for the whole task.
- **Live conversations** let you steer any agent mid-run. A monitor can watch a build while you keep working with the lead.

## Review while agents work

Press `r` to open **PrePR**, a snapshot of changes across the task’s repositories. Press `Enter` on a line and `Alt+Enter` to send a comment to the review agent.

[![PrePR showing a change to the upload offset and an inline discussion about older servers](docs/images/prepr.png)](docs/images/prepr.png)

Refresh with `Shift+R`. Unresolved comments follow moved lines. PrePR flags comments on changed or deleted lines as outdated.

Once the agents finish, press `Ctrl+S`. Edit the draft, then squash changes into one commit per repo. You can also push or open pull requests.

## Get started

You need Git and either [Codex](https://developers.openai.com/codex/cli/) or [Claude Code](https://code.claude.com/docs/en/setup).

- **Windows x64** — [Install the MSI](GETTING_STARTED.md#windows-x64).
- **Debian or Ubuntu amd64** — [Set up the signed APT repository once](GETTING_STARTED.md#debian-or-ubuntu-amd64), then run `sudo apt-get install cdesk`.

Open a terminal in a trusted folder containing your Git repositories.

~~~sh
cd ~/repos
cdesk
~~~

Choose your CLI and sign in if prompted. Press `n`, describe the task, and send with `Alt+Enter`. Launch from the same folder to resume.

Agents can run commands and send code to the providers you enable.

---

Rust · [GPLv3](LICENSE) · © 2026 demo-kode
