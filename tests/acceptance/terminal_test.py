"""Black-box acceptance test. Run only with an empty disposable cdesk profile."""

import os
import sys
import time
import shutil
import subprocess
import tempfile
import threading
import struct
from pathlib import Path
import pyte

WIN = os.name == "nt"
W, H = 122, 37
if WIN:
    import ctypes as c
    import ctypes.wintypes as wt

    k = c.WinDLL("kernel32", use_last_error=True)
    D = wt.DWORD
    Handle = wt.HANDLE
    Word = wt.WORD
    size = c.c_size_t
    ref = c.byref

    class SI(c.Structure):
        _fields_ = [
            ("cb", D),
            ("res", Handle),
            ("desktop", Handle),
            ("title", Handle),
            ("attrs", D * 8),
            ("show", Word),
            ("bytes", Word),
            ("res2", Handle),
            ("stdin", Handle),
            ("stdout", Handle),
            ("stderr", Handle),
            ("list", Handle),
        ]

    class PI(c.Structure):
        _fields_ = [("proc", Handle), ("thr", Handle), ("pid", D), ("tid", D)]

    def check(n):
        if not n:
            raise c.WinError(c.get_last_error())

    def pipe():
        r = Handle()
        w = Handle()
        check(k.CreatePipe(ref(r), ref(w), None, 0))
        return r, w
else:
    import pty
    import fcntl
    import termios
    import signal


class Terminal:
    def __init__(self, root, app):
        self.screen = pyte.Screen(W, H)
        self.stream = pyte.ByteStream(self.screen)
        self.lock = threading.Lock()
        self.dead = False
        if WIN:
            ir, self.i = pipe()
            self.o, ow = pipe()
            self.pc = Handle()
            hr = k.CreatePseudoConsole(W + (H << 16), ir, ow, 0, ref(self.pc))
            assert hr == 0, hr
            k.CloseHandle(ir)
            k.CloseHandle(ow)
            attr_size = size()
            k.InitializeProcThreadAttributeList(None, 1, 0, ref(attr_size))
            attr = c.create_string_buffer(attr_size.value)
            check(k.InitializeProcThreadAttributeList(attr, 1, 0, ref(attr_size)))
            check(
                k.UpdateProcThreadAttribute(
                    attr, 0, 0x20016, self.pc, c.sizeof(self.pc), None, None
                )
            )
            si = SI()
            si.cb = c.sizeof(si)
            si.list = c.addressof(attr)
            pi = PI()
            cmd = c.create_unicode_buffer('"' + str(app) + '"')
            k.GetStdHandle.restype = Handle
            old = {i: k.GetStdHandle(i) for i in [-10, -11, -12]}
            for i in old:
                k.SetStdHandle(i, None)
            try:
                check(
                    k.CreateProcessW(
                        str(app), cmd, None, None, False, 0x80000, None, str(root), ref(si), ref(pi)
                    )
                )
            finally:
                for i, v in old.items():
                    k.SetStdHandle(i, Handle(v))
            k.DeleteProcThreadAttributeList(attr)
            self.proc = Handle(pi.proc)
            k.CloseHandle(Handle(pi.thr))
        else:
            self.pid, self.i = pty.fork()
            if not self.pid:
                os.chdir(root)
                fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", H, W, 0, 0))
                os.execl(str(app), str(app))
        threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        try:
            if WIN:
                buf = c.create_string_buffer(32768)
                n = D()
            while True:
                if WIN:
                    if not k.ReadFile(self.o, buf, len(buf), ref(n), None) or not n.value:
                        break
                    data = buf.raw[: n.value]
                else:
                    data = os.read(self.i, 32768)
                if not data:
                    break
                with self.lock:
                    self.stream.feed(data)
                if b"\x1b[6n" in data:
                    self.send(b"\x1b[1;1R", 0)
        except OSError:
            pass
        finally:
            self.dead = True

    def send(self, data, delay=0.25):
        if isinstance(data, str):
            data = data.encode()
        if WIN:
            n = D()
            check(k.WriteFile(self.i, data, len(data), ref(n), None))
            assert n.value == len(data)
        else:
            os.write(self.i, data)
        time.sleep(delay)

    def view(self):
        with self.lock:
            return "\n".join(x.rstrip() for x in self.screen.display if x.strip())

    def wait(self, *texts, timeout=18):
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            s = self.view()
            for t in texts:
                if t in s:
                    return t
            if self.dead:
                break
            time.sleep(0.1)
        raise AssertionError("Missing " + str(texts))

    def close(self):
        if WIN:
            if k.WaitForSingleObject(self.proc, 100) == 258:
                k.TerminateProcess(self.proc, 1)
            k.ClosePseudoConsole(self.pc)
            for h in [self.proc, self.i, self.o]:
                k.CloseHandle(h)
        else:
            if not os.waitpid(self.pid, os.WNOHANG)[0]:
                os.kill(self.pid, signal.SIGTERM)
                os.waitpid(self.pid, 0)
            os.close(self.i)


def git(path, *args):
    return subprocess.check_output(["git", "-C", str(path), *args], text=True).strip()


def prepare(base):
    base.mkdir(parents=True, exist_ok=False)
    root = base / "work folder"
    repo = root / "hello"
    repo.mkdir(parents=True)
    cfg = base / "gitconfig"
    os.environ.update(
        TERM="xterm-256color",
        COLORTERM="truecolor",
        GIT_CONFIG_GLOBAL=str(cfg),
        GIT_CONFIG_NOSYSTEM="1",
        GIT_TERMINAL_PROMPT="0",
    )
    os.environ.pop("NO_COLOR", None)
    for key in list(os.environ):
        if key in (
            "OPENAI_API_KEY",
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_AUTH_TOKEN",
            "GH_TOKEN",
            "GITHUB_TOKEN",
            "CLAUDE_CODE_OAUTH_TOKEN",
        ):
            os.environ.pop(key, None)
    git(repo, "config", "--global", "user.name", "Acceptance Test")
    git(repo, "config", "--global", "user.email", "acceptance@example.invalid")
    git(repo, "init", "-q", "-b", "main")
    (repo / "README.md").write_text("Initial line\n")
    git(repo, "add", "README.md")
    git(repo, "commit", "-qm", "First")
    return root, repo


if __name__ == "__main__":
    app = shutil.which("cdesk")
    assert app
    print("Command resolved to", app, flush=True)
    assert (
        subprocess.check_output([app, "--version"], text=True).strip()
        == f"cdesk {sys.argv[1]} (Rust)"
    )
    state = (
        Path(os.environ["LOCALAPPDATA"] if WIN else os.path.expanduser("~/.local/state"))
        / "cdesk-rust"
    )
    assert not os.getenv("CDESK_HOME") and not state.exists(), "Profile must be fresh"
    base = Path(tempfile.mkdtemp()) / "acceptance"
    root, repo = prepare(base)
    ui = Terminal(root, app)
    try:
        ui.wait("Agent setup")
        ui.wait("Choose an agent CLI")
        assert "Codex" in ui.view() and "Claude Code" in ui.view()
        print("PASS fresh profile, default data path, interactive setup, both CLI options")
    except:
        print(ui.view())
        raise
    finally:
        ui.close()
    print("PASS real terminal first launch")
