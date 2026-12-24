# Get started with cdesk

Use cdesk to run Codex or Claude Code from a folder of Git repositories. A lead agent can delegate work to subtasks, and you can review the combined changes in PrePR.

## 1. Install cdesk

### Windows x64

Download the **cdesk x64 MSI** from the release page and double-click it. It installs to `%LOCALAPPDATA%\Programs\cdesk` and adds that directory to your user PATH. Open a new Windows Terminal session and run `cdesk --version`. Restart Terminal if an open window still has the old PATH.

Install [Git for Windows](https://git-scm.com/downloads/win) if `git --version` fails. To remove the application, use **Settings → Apps → Installed apps → cdesk → Uninstall**.

### Debian or Ubuntu amd64

For automatic upgrades, download the **cdesk-archive-keyring.deb** linked from the release page. Verify the published checksum before installing it. This one-time package adds the cdesk GitHub Pages source and its signing key. In the download folder run

~~~sh
sudo apt-get install ./cdesk-archive-keyring.deb
sudo apt-get update
sudo apt-get install cdesk
~~~

If you only have the application `.deb`, install it directly. In a folder containing just one version of the application run

~~~sh
sudo apt-get install ./cdesk_*_amd64.deb
~~~

Both methods install Git as a dependency. A direct installation alone won't add a repository. Run `cdesk --version`. To uninstall, use `sudo apt-get remove cdesk`. If you installed the source package, `sudo apt-get purge cdesk-archive-keyring` also removes its source and signing key.

## 2. Configure the terminal

cdesk uses **Alt+Enter** to send and **Ctrl+V** to paste text and images. The following optional setup can change these shortcuts across all profiles of Windows Terminal or GNOME Terminal. It backs up changed bindings. Run setup in your normal desktop session as your own user.

| Terminal | Inspect first | Apply | Start with live font switching |
|---|---|---|---|
| Windows Terminal | `cdesk --check-terminal` | `cdesk --setup-terminal` | `cdesk.cmd` |
| GNOME Terminal | `cdesk-setup --check` | `cdesk-setup` | `cdesk-gnome` |
| GNOME Console | `cdesk-setup --check` | Uses built-in shortcuts | `cdesk` uses the terminal font |

Keep the backup path. See [Windows rollback](README.md#windows) or [Linux rollback](README.md#linux). If you keep your existing terminal bindings, make sure your terminal passes the two shortcuts to cdesk.

## 3. Connect one agent

Install [Codex](https://developers.openai.com/codex/cli/) or [Claude Code](https://code.claude.com/docs/en/setup) and check `codex --version` or `claude --version`. You need access to just one provider. cdesk can reuse an existing CLI login.

Open a terminal in a trusted folder containing your Git clones and run `cdesk`. Each repository needs at least one commit. Agents can run commands, discover repositories under this folder and send task content to configured providers.

1. Select your CLI in **Agent setup**. Press **Enter** to check it. If cdesk can't find it, press **e** and enter the full executable path.
2. Press **Enter** to sign in if prompted. Review the model and effort, then press **Enter** to save.
3. Press **n**, describe a real task and name the repository if helpful. Press **Alt+Enter** to send. Review any provider approval prompts.

Add a second CLI later under **Esc → Subscriptions & API keys**. Press **m** to assign models.

## 4. Review the work

Press **r** for a PrePR snapshot. **Right** moves into code. Press **Enter** on a line to comment and **Alt+Enter** to send. **Shift+R** refreshes the snapshot. **Alt+B** returns to the task board.

Edits live in separate Git worktrees, so the original checkout can stay clean. When you're ready, read [Submit from PrePR](README.md#submit-from-prepr) before using **Ctrl+S**. A local submission squashes task changes into one commit per selected repository.

Choose **Esc → Exit** on the board. Run `cdesk` from the same absolute folder to resume. Press **Alt+R** to reopen the saved review.

## Troubleshooting

- **Empty board** — check the launch folder. Each folder has its own workspace.
- **Repository missing** — check that it has a `.git` directory and `git log -1` succeeds. Uncommitted edits in the original checkout stay there.
- **Codex login link error** — cdesk needs file-based credential storage and file symlink support. On Windows check Developer Mode. See [how sign-in works](README.md#data-and-compatibility).
- **Older installation starts** — check `where.exe cdesk` on Windows or `type -a cdesk` on Linux for older copies earlier on PATH.

Uninstalling cdesk leaves your task data and terminal customizations in place. The workspace layout is stored in `.cdesk-rust/workspace.json`. Full task state and settings live in `%LOCALAPPDATA%\cdesk-rust` or `$XDG_STATE_HOME/cdesk-rust` (usually `~/.local/state/cdesk-rust`). Keep these files private.
