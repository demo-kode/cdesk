"""Verify the native packages, then print SHA-256 sums. Use WiX 4 for MSI files."""
import argparse
import hashlib
import io
from pathlib import Path, PurePosixPath
import re
import subprocess
import tarfile
import tempfile
import xml.etree.ElementTree as ET

HOME = re.compile(rb"(?i)(?:[a-z]:[\\/]users[\\/]|/(?:users|home)/)[^\\/\0\r\n]{1,80}[\\/]")
DOCS = {"GUIDE.md", "GETTING_STARTED.md", "THIRD-PARTY.txt", "LICENSE",
        "PROMPT-TERMINAL-LICENSE.txt", "PERFORMANCE.md", "harness.md", "PACKAGING.md", "copyright"}
FONTS = {"SpaceMono", "IBMPlexMono", "JetBrainsMono", "VT323", "DepartureMono", "FiraMono"}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def deb_files(path):
    parts = {}
    with path.open("rb") as stream:
        require(stream.read(8) == b"!<arch>\n", "Bad Debian package header")
        while header := stream.read(60):
            require(len(header) == 60 and header.endswith(b"`\n"), "Invalid ar member")
            name = header[:16].decode().rstrip()
            size = int(header[48:58])
            require(name not in parts and 0 <= size <= path.stat().st_size, "Bad ar member size or name")
            parts[name] = stream.read(size)
            require(len(parts[name]) == size, "Truncated ar member")
            if size % 2:
                require(stream.read(1) == b"\n", "Bad ar padding")
    require(list(parts) == ["debian-binary", "control.tar.gz", "data.tar.gz"]
            and parts["debian-binary"] == b"2.0\n", "Unexpected Debian archive format")
    with tarfile.open(fileobj=io.BytesIO(parts["control.tar.gz"]), mode="r:gz") as archive:
        require(archive.getnames() == ["./control"], "Unexpected maintainer scripts")
        control = archive.extractfile("./control").read().decode().splitlines()
        require("Package: cdesk" in control and "Architecture: amd64" in control, "Invalid package metadata")
    with tarfile.open(fileobj=io.BytesIO(parts["data.tar.gz"]), mode="r:gz") as archive:
        targets = {PurePosixPath(p) for p in ("usr/bin", "usr/share/doc/cdesk",
                   "usr/share/fonts/truetype/cdesk", "usr/share/fonts/opentype/cdesk")}
        allowed = targets | {parent for p in targets for parent in p.parents if parent.parts}
        directories = {PurePosixPath(".")}
        for member in archive:
            name = PurePosixPath(member.name)
            require(not name.is_absolute() and ".." not in name.parts, "Unexpected archive path")
            require(name.parent in directories, f"Missing parent directory before {name}")
            if member.isdir():
                require(name in allowed and name not in directories and member.mode == 0o755
                        and member.uid == member.gid == 0, f"Unexpected directory {name}")
                directories.add(name)
                continue
            require(member.isfile() and name.parent in targets, f"Unexpected payload {name}")
            require(member.mode == (0o755 if name.parent.as_posix() == "usr/bin" else 0o644),
                    f"Wrong permissions for {name}")
            yield name.name, archive.extractfile(member).read()


def msi_files(path, wix):
    with tempfile.TemporaryDirectory() as tmp:
        doc = Path(tmp) / "package.wxs"
        subprocess.run([wix, "msi", "decompile", "-x", tmp, "-out", doc, path],
                       stdout=subprocess.DEVNULL, check=True)
        root = ET.parse(doc)
        require(root.find(".//{*}Package").get("Scope") == "perUser", "Expected per-user MSI")
        require(root.find(".//{*}MajorUpgrade") is not None, "Missing upgrade detection")
        env = root.find(".//{*}Environment[@Name='PATH']")
        require(env is not None and env.get("Value") == "[INSTALLDIR]" and env.get("Part") == "last"
                and env.get("System") != "yes", "Expected user PATH extension")
        require(root.find(".//{*}CustomAction") is None, "Unexpected MSI custom action")
        for file in root.iterfind(".//{*}File"):
            ident = file.get("Id")
            require(re.fullmatch("[A-Za-z0-9_.]+", ident), "Invalid MSI identifier")
            yield file.get("Name"), (Path(tmp) / "File" / ident).read_bytes()


def check(path, wix):
    win = path.suffix == ".msi"
    require(win or path.suffix == ".deb", "Expected .deb or .msi")
    required = DOCS | {name + "-OFL.txt" for name in FONTS}
    required |= ({"cdesk.exe", "cdesk-voice.exe", "cdesk.cmd"} if win
                 else {"cdesk", "cdesk-voice", "cdesk-setup", "cdesk-gnome"})
    if not win:
        required |= {p.name for p in (Path(__file__).resolve().parents[1] / "fonts").iterdir()
                     if p.suffix in {".ttf", ".otf"}}
    seen = set()
    for name, data in msi_files(path, wix) if win else deb_files(path):
        # Earlier packages called the full user guide README.md.
        if name == "README.md":
            name = "GUIDE.md"
        require(name in required and name not in seen and data, f"Unexpected, empty or duplicate file {name}")
        seen.add(name)
        require(not HOME.search(data) and not HOME.search(data.replace(b"\0", b"")),
                f"Possible personal build path in {name}")
        require(b"checkout-web" not in data and b"Fixture uses" not in data, f"Fixture content in {name}")
        if name == "LICENSE":
            require(b"Version 3, 29 June 2007" in data, "Missing GPLv3 text")
        if name in ("cdesk.exe", "cdesk-voice.exe", "cdesk", "cdesk-voice"):
            require(data.startswith(b"MZ" if win else b"\x7fELF"), "Unexpected executable format")
    require(seen == required, f"Missing payload: {sorted(required - seen)}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("packages", nargs="+", type=Path)
    parser.add_argument("--wix", default="wix")
    args = parser.parse_args()
    for item in args.packages:
        check(item, args.wix)
    for item in args.packages:
        print(f"{hashlib.sha256(item.read_bytes()).hexdigest()}  {item.name}")
