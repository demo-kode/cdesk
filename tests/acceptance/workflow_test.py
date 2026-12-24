"""Interact only via the terminal. Monitor commits and worktrees as independent assertions."""

import json
import os
import shutil
import sys
import tempfile
from pathlib import Path
from terminal_test import WIN, Terminal, git, prepare
import shlex

app = shutil.which("cdesk")
assert app
os.environ["TEST_APP"] = app


def exercise(provider, cli=False):
    base = Path(tempfile.mkdtemp()) / "session"
    if WIN and not cli and provider == "codex":
        # A revision range must not be tested as a path exceeding MAX_PATH.
        sample = base / "state/tasks/0123456789abcdef/work/hello"
        base = base / ("x" * max(1, 182 - len(str(sample))))
    root, repo = prepare(base)
    os.environ["TEST_LOG"] = str(base / "peer.log")
    os.environ["CDESK_HOME"] = str(base / "state")
    if not cli:
        peer = Path(__file__).resolve().with_name("protocol_peer.py")
        wrapper = base / ("peer.cmd" if WIN else "peer")
        if WIN:
            wrapper.write_text('@echo off\n"' + sys.executable + '" -u "' + str(peer) + '" %*\n')
        else:
            wrapper.write_text(
                "#!/bin/sh\nexec "
                + shlex.quote(sys.executable)
                + " -u "
                + shlex.quote(str(peer))
                + ' "$@"\n'
            )
            wrapper.chmod(0o755)
        os.environ["PATH"] = str(base) + os.pathsep + os.environ["PATH"]
    ui = Terminal(root, app)
    try:
        ui.wait("Choose an agent CLI")
        ui.send(b"\x1b[H" if provider == "codex" else b"\x1b[F")
        if cli:
            ui.wait("Found")
            ui.send("\r")
            ui.wait("Press Enter to sign in", timeout=26)
            print("PASS", provider, "real CLI detected signed out, sign-in offered")
            return
        ui.send("e")
        ui.send("\x01")
        ui.send("peer")
        ui.send("\r")
        ui.wait("Check your CLI sign-in")
        ui.send("\r")
        ui.wait("Signed in", timeout=32)
        ui.send("\r")
        ui.wait("New task")
        cfg = json.loads((base / "state/settings.json").read_text())
        assert cfg["setup_complete"] and sum(int(x["auto"]) for x in cfg["providers"]) == 1
        assert cfg["providers"][int(provider == "claude")]["auto"]
        ui.send("n")
        ui.wait("Describe the task")
        ui.send("Test clean room in hello", 0.5)
        ui.send("\x1b\r")
        ui.wait(
            "Allow " + ("Codex" if provider == "codex" else "Claude Code") + " to lead this task?"
        )
        ui.send("y")
        assert ui.wait("WORKTREE READY", "Stopped", "Failed", timeout=28) == "WORKTREE READY"
        ui.wait("Done")
        paths = list((base / "state/tasks").glob("*/work/hello/README.md"))
        assert len(paths) == 1 and paths[0].read_text().strip() == "Hello from cdesk"
        assert (repo / "README.md").read_text() == "Initial line\n" and not git(
            repo, "status", "--porcelain"
        )
        print(
            "PASS",
            provider,
            "protocol peer, real repo discovery, task branch and isolated worktree",
            flush=True,
        )
        ui.send("r")
        assert ui.wait("Tests hidden", "Invalid checkout") == "Tests hidden"
        ui.wait("Initial line")
        ui.wait("Hello from cdesk")
        ui.send("\x13")
        ui.wait("Submit task")
        ui.send("a")
        if ui.wait("Local only", "Preview") == "Local only":
            ui.send("n")
        ui.wait("Preview")
        ui.send("\x01")
        ui.send("Verify clean install\r- Update greeting", 0.6)
        ui.send("\x1b\r")
        ui.wait("Confirm submission")
        ui.wait("Squash locally")
        ui.wait("Verify clean install")
        ui.send("y")
        ui.wait("Submitted")
        task = paths[0].parent
        assert git(task, "log", "-1", "--format=%s") == "Verify clean install"
        assert git(task, "log", "-1", "--format=%b") == "- Update greeting"
        assert git(
            task, "for-each-ref", "--format=%(objectname)", "refs/cdesk/before-submit"
        ) == git(repo, "rev-parse", "HEAD")
        assert not git(task, "remote")
        assert (
            not git(task, "status", "--porcelain")
            and git(task, "rev-list", "--count", "HEAD") == "2"
        )
        assert git(repo, "rev-list", "--count", "HEAD") == "1" and not git(
            repo, "status", "--porcelain"
        )
        print(
            "PASS",
            provider,
            "PrePR diff, edit, preview, local squash and original intact",
            flush=True,
        )
        ui.send("\x1b", 0.5)
        ui.send("\x03", 1)
        ui.close()
        ui = Terminal(root, app)
        ui.wait("Done")
        ui.wait("Review saved")
        ui.send("\x1br")
        ui.wait("Tests hidden")
        ui.wait("Hello from cdesk")
        ui.wait("Initial line")
        print("PASS", provider, "saved board, restart and reopened PrePR")
        ui.send("\x03", 1)
    except:
        if (base / "peer.log").is_file():
            print((base / "peer.log").read_text()[-1000:])
        print(ui.view().encode("ascii", "replace").decode(), flush=True)
        raise
    finally:
        ui.close()


if __name__ == "__main__":
    exercise(sys.argv[1], len(sys.argv) > 2)
