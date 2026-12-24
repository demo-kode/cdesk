# Get started with cdesk

Use cdesk to run Codex or Claude Code from a folder of Git repositories. A lead agent can delegate work to subtasks, and you can review the combined changes in PrePR.

## 1. Install cdesk

### Windows x64

Download the **cdesk x64 MSI** from [GitHub Releases](https://github.com/demo-kode/cdesk/releases) and double-click it. The alpha installer is unsigned. It installs to `%LOCALAPPDATA%\Programs\cdesk` and adds that directory to your user PATH. Open a new Windows Terminal session and run `cdesk --version`. Restart Terminal if an open window still has the old PATH.

Install [Git for Windows](https://git-scm.com/downloads/win) if `git --version` fails. To remove the application, use **Settings → Apps → Installed apps → cdesk → Uninstall**.

### Debian or Ubuntu amd64

**Signed APT repository** · [Debian and Ubuntu amd64](https://demo-kode.github.io/cdesk/)

Run these commands once to add the [cdesk package source](https://demo-kode.github.io/cdesk/cdesk-archive-keyring.deb) and install the current version. This channel includes alpha releases.

~~~sh
curl -fsSLO https://demo-kode.github.io/cdesk/cdesk-archive-keyring.deb &&
echo '8526161cae4a249f6ee51d093710a16c77320be67f200c7680e3eaa6ab22794e  cdesk-archive-keyring.deb' | sha256sum -c - &&
sudo apt-get install ./cdesk-archive-keyring.deb &&
sudo apt-get update &&
sudo apt-get install cdesk
~~~

The setup package adds a key scoped to this source and an APT preference that only allows `cdesk` from it. The [public key](https://demo-kode.github.io/cdesk/cdesk.gpg) fingerprint is `7968CD44B864DE8C844A946E30F7AFEDBD20CC30`.

APT installs Git as a dependency. Run `cdesk --version` to verify the installation. Future versions appear in normal APT updates. To update just cdesk, run `sudo apt-get update && sudo apt-get install --only-upgrade cdesk`.

If you prefer a single version, download the **amd64 .deb** from [GitHub Releases](https://github.com/demo-kode/cdesk/releases). Check its SHA-256 hash against `SHA256SUMS` from that release and run `sudo apt-get install ./cdesk_*_amd64.deb` in a folder with only that version.

To uninstall, run `sudo apt-get remove cdesk`. To remove the APT source, preference and key, run `sudo apt-get purge cdesk-archive-keyring`.

## 2. Configure the terminal

cdesk uses **Alt+Enter** to send and **Ctrl+V** to paste text and images. The following optional setup can change these shortcuts across all profiles of Windows Terminal or GNOME Terminal. It backs up changed bindings. Run setup in your normal desktop session as your own user.

| Terminal | Inspect first | Apply | Start with live font switching |
|---|---|---|---|
| Windows Terminal | `cdesk --check-terminal` | `cdesk --setup-terminal` | `cdesk.cmd` |
| GNOME Terminal | `cdesk-setup --check` | `cdesk-setup` | `cdesk-gnome` |
| GNOME Console | `cdesk-setup --check` | Uses built-in shortcuts | `cdesk` uses the terminal font |

Keep the backup path. See [Windows rollback](GUIDE.md#windows) or [Linux rollback](GUIDE.md#linux). If you keep your existing terminal bindings, make sure your terminal passes the two shortcuts to cdesk.

## 3. Connect one agent

Install [Codex](https://developers.openai.com/codex/cli/) or [Claude Code](https://code.claude.com/docs/en/setup) and check `codex --version` or `claude --version`. You need access to just one provider. cdesk can reuse an existing CLI login.

Open a terminal in a trusted folder containing your Git clones and run `cdesk`. Each repository needs at least one commit. Agents can run commands, discover repositories under this folder and send task content to configured providers.

1. Select your CLI in **Agent setup**. Press **Enter** to check it. If cdesk can't find it, press **e** and enter the full executable path.
2. Press **Enter** to sign in if prompted. Review the model and effort, then press **Enter** to save.
3. Press **n**, describe a real task and name the repository if helpful. Press **Alt+Enter** to send. Review any provider approval prompts.

Add a second CLI later under **Esc → Subscriptions & API keys**. Press **m** to assign models.

## 4. Review the work

Press **r** for a PrePR snapshot. **Right** moves into code. Press **Enter** on a line to comment and **Alt+Enter** to send. **Shift+R** refreshes the snapshot. **Alt+B** returns to the task board.

Edits live in separate Git worktrees, so the original checkout can stay clean. When you're ready, read [Submit from PrePR](GUIDE.md#submit-from-prepr) before using **Ctrl+S**. A local submission squashes task changes into one commit per selected repository.

Choose **Esc → Exit** on the board. Run `cdesk` from the same absolute folder to resume. Press **Alt+R** to reopen the saved review.

## Troubleshooting

- **Empty board** — check the launch folder. Each folder has its own workspace.
- **Repository missing** — check that it has a `.git` directory and `git log -1` succeeds. Uncommitted edits in the original checkout stay there.
- **Codex login link error** — cdesk needs file-based credential storage and file symlink support. On Windows check Developer Mode. See [how sign-in works](GUIDE.md#data-and-compatibility).
- **Older installation starts** — check `where.exe cdesk` on Windows or `type -a cdesk` on Linux for older copies earlier on PATH.

Uninstalling cdesk leaves your task data and terminal customizations in place. The workspace layout is stored in `.cdesk-rust/workspace.json`. Full task state and settings live in `%LOCALAPPDATA%\cdesk-rust` or `$XDG_STATE_HOME/cdesk-rust` (usually `~/.local/state/cdesk-rust`). Keep these files private.
