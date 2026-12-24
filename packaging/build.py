"""Build a per-user MSI with WiX 4 or a Debian binary package on any build host."""
import argparse
import gzip
import hashlib
import io
import os
from pathlib import Path, PurePosixPath
import re
import shutil
import subprocess
import tarfile
import tempfile
import uuid
import xml.etree.ElementTree as ET

ROOT = Path(__file__).resolve().parents[1]
VERSION = re.search(r'^version = "([^"]+)"', (ROOT / 'Cargo.toml').read_text(), re.M)[1]
EPOCH = int(os.environ.get("SOURCE_DATE_EPOCH", "0"))
DOCS = ["GUIDE.md", "GETTING_STARTED.md", "harness.md", "THIRD-PARTY.txt",
        "PROMPT-TERMINAL-LICENSE.txt", "PERFORMANCE.md"]
HOME = re.compile(rb"(?i)(?:[a-z]:[\\/]users[\\/]|/(?:users|home)/)[^\\/\0\r\n]{1,80}[\\/]")


def files(args):
    windows = args.kind == "msi"
    app = "cdesk.exe" if windows else "cdesk"
    voice = "cdesk-voice.exe" if windows else "cdesk-voice"
    header = b"MZ" if windows else b"\x7fELF"
    for path in (args.app, args.voice):
        data = path.read_bytes()
        if not data.startswith(header) or b"checkout-web" in data or b"Fixture uses" in data:
            raise ValueError(f"Unexpected release executable: {path.name}")
        if HOME.search(data) or HOME.search(data.replace(b"\0", b"")):
            raise ValueError(f"Personal build paths found in {path.name}")
    docs = {name: ROOT / name for name in DOCS}
    docs["PACKAGING.md"] = ROOT / "PACKAGING.md"
    docs["copyright"] = ROOT / "packaging/copyright"
    for name in ("LICENSE", "LICENSE.md", "LICENSE.txt", "TERMS.md", "TERMS.txt"):
        if (ROOT / name).is_file():
            docs[name] = ROOT / name
    for path in sorted((ROOT / "fonts").glob("*-OFL.txt")):
        docs[path.name] = path
    if windows:
        return {app: args.app, voice: args.voice, "cdesk.cmd": ROOT / "windows/cdesk.cmd", **docs}
    payload = {"usr/bin/" + app: args.app, "usr/bin/" + voice: args.voice,
               "usr/bin/cdesk-setup": ROOT / "install.sh",
               "usr/bin/cdesk-gnome": ROOT / "packaging/cdesk-gnome"}
    for path in sorted((ROOT / "fonts").iterdir()):
        if path.suffix in (".ttf", ".otf"):
            payload["usr/share/fonts/" + ("truetype" if path.suffix == ".ttf" else "opentype")
                    + "/cdesk/" + path.name] = path
    payload.update({"usr/share/doc/cdesk/" + name: path for name, path in docs.items()})
    return payload


def msi(args, payload):
    # MSI compares three numeric fields. Reserve 999 for the stable patch release.
    match = re.fullmatch(r"(\d+)\.(\d+)\.(\d+)(?:-alpha\.(\d+))?", VERSION)
    major, minor, patch, alpha = [int(s) for s in match.groups("999")]
    if major > 255 or minor > 255 or patch > 64 or alpha > 999 or (match[4] and alpha == 999):
        raise ValueError("Version exceeds the MSI upgrade scheme")
    version = f"{major}.{minor}.{patch * 1000 + alpha}"
    out = args.out / f"cdesk-{VERSION}-x64.msi"
    with tempfile.TemporaryDirectory() as tmp:
        doc = ET.Element("Wix", xmlns="http://wixtoolset.org/schemas/v4/wxs")
        group = ET.SubElement(ET.SubElement(doc, "Fragment"), "ComponentGroup",
                              Id="Payload", Directory="INSTALLDIR")
        for name, source in payload.items():
            ident = "File_" + re.sub("[^a-zA-Z0-9_]", "_", name)
            guid = str(uuid.uuid5(uuid.NAMESPACE_URL, "urn:cdesk:win64:" + name))
            component = ET.SubElement(group, "Component", Id=ident, Guid=guid)
            ET.SubElement(component, "File", Source=str(source.resolve()), Name=name)
            ET.SubElement(component, "RegistryValue", Root="HKCU", Key=r"Software\cdesk\Installer",
                          Name=name, Type="integer", Value="1", KeyPath="yes")
        source = Path(tmp) / "payload.wxs"
        ET.ElementTree(doc).write(source, encoding="utf-8", xml_declaration=True)
        subprocess.run([args.wix, "build", "-arch", "x64", "-d", "ProductVersion=" + version,
                        "-pdbtype", "none", "-intermediateFolder", tmp,
                        ROOT / "packaging/windows.wxs", source, "-out", out], check=True)
    return out


def tar(files):
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w", format=tarfile.USTAR_FORMAT) as archive:
        # dpkg expects parent directories to precede files on a clean system.
        parents = {p for name in files for p in PurePosixPath(name).parents if p.parts}
        for p in sorted(parents):
            entry = tarfile.TarInfo("./" + str(p))
            entry.type = tarfile.DIRTYPE
            entry.mtime = EPOCH
            entry.mode = 0o755
            entry.uname = entry.gname = "root"
            archive.addfile(entry)
        for name, data in sorted(files.items()):
            entry = tarfile.TarInfo("./" + name)
            entry.size = len(data)
            entry.mtime = EPOCH
            entry.mode = 0o755 if name.startswith("usr/bin/") else 0o644
            entry.uname = entry.gname = "root"
            archive.addfile(entry, io.BytesIO(data))
    return gzip.compress(buf.getvalue(), compresslevel=9, mtime=EPOCH)


def deb(args, payload):
    version = VERSION.replace("-", "~") + "-1"
    out = args.out / f"cdesk_{version}_amd64.deb"
    data = {key: path.read_bytes() for key, path in payload.items()}
    for name in ("usr/bin/cdesk-setup", "usr/bin/cdesk-gnome"):
        data[name] = data[name].replace(b"\r\n", b"\n")
    maintainer = os.getenv("CDESK_MAINTAINER", "demo-kode <demo-kode@users.noreply.github.com>")
    if "\n" in maintainer or "\r" in maintainer:
        raise ValueError("Invalid maintainer")
    control = f"""Package: cdesk
Version: {version}
Section: devel
Priority: optional
Architecture: amd64
Maintainer: {maintainer}
Installed-Size: {sum((len(b) + 1023) // 1024 for b in data.values())}
Depends: git, ca-certificates, libc6 (>= 2.28), bash
Recommends: wl-clipboard, xclip, libglib2.0-bin, fontconfig, xdg-utils
Suggests: libsecret-tools, gh
Description: terminal workspace for coding agents and Git reviews
 Run Codex or Claude Code on tasks spanning multiple repositories.
 Review changes and send feedback in PrePR before committing.
"""
    # Debian's ar envelope lets the Windows cross-build produce the same payload.
    with out.open("wb") as stream:
        stream.write(b"!<arch>\n")
        for name, body in (("debian-binary", b"2.0\n"), ("control.tar.gz", tar({"control": control.encode()})),
                           ("data.tar.gz", tar(data))):
            header = f"{name:<16}{EPOCH:<12}{0:<6}{0:<6}{'100644':<8}{len(body):<10}`\n"
            stream.write(header.encode("ascii") + body)
            if len(body) % 2:
                stream.write(b"\n")
    if shutil.which("dpkg-deb"):
        subprocess.run(["dpkg-deb", "--info", out], check=True)
    return out


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("kind", choices=("msi", "deb"))
    parser.add_argument("--app", type=Path, required=True)
    parser.add_argument("--voice", type=Path, required=True)
    parser.add_argument("--out", type=Path, default=ROOT / "dist")
    parser.add_argument("--wix", default="wix")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    result = (msi if args.kind == "msi" else deb)(args, files(args))
    print(f"{hashlib.sha256(result.read_bytes()).hexdigest()}  {result.name}")
