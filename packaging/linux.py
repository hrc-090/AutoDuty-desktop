"""Build and verify amd64 Debian and portable packages on Debian x86-64."""
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tarfile
import tempfile
import tomllib


TARGET = "x86_64-unknown-linux-gnu"
DOC = Path("usr/share/doc/autoduty")
BIN = Path("usr/bin/autoduty")
ICON = Path("usr/share/icons/hicolor/256x256/apps/autoduty.png")
DESKTOP = Path("usr/share/applications/autoduty.desktop")


def output(*args, **kwargs):
    return subprocess.check_output(args, text=True, **kwargs).strip()


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def install(source, destination, mode=0o644):
    destination.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, destination)
    destination.chmod(mode)


def make_deb(work, tree, version, deb):
    # dpkg-shlibdeps discovers ELF dependencies, but winit loads X11 at runtime.
    (work / "debian/control").write_text(
        "Source: autoduty\n\nPackage: autoduty\nArchitecture: amd64\n", encoding="ascii")
    control = tree / "DEBIAN"
    control.mkdir()
    deps = output("dpkg-shlibdeps", "-O", tree / BIN, cwd=work).removeprefix("shlibs:Depends=")
    if not deps or "\n" in deps:
        sys.exit("Unable to determine shared library dependencies")
    deps += (", libx11-6, libx11-xcb1, libxcb1, libxcursor1, libxi6, libxkbcommon-x11-0, "
             "libgl1, ca-certificates, xdg-utils, zenity | kdialog")
    files = sorted(p for p in tree.rglob("*") if p.is_file())
    size = sum((p.stat().st_size + 1023) // 1024 for p in files)
    (control / "control").write_text(f"""Package: autoduty
Version: {version.replace('-', '~', 1)}
Architecture: amd64
Section: utils
Priority: optional
Maintainer: AutoDuty local build <autoduty@localhost>
Installed-Size: {size}
Depends: {deps}
Recommends: libnotify-bin
Description: Desktop duty scheduler with Excel import and monthly calendars
 Edit daily duty assignments, review messages and export printable schedules.
""", encoding="ascii")
    with (control / "md5sums").open("w", encoding="ascii") as sums:
        for path in files:
            with path.open("rb") as stream:
                checksum = hashlib.file_digest(stream, "md5").hexdigest()
            print(f"{checksum}  {path.relative_to(tree)}", file=sums)
    subprocess.run(["dpkg-deb", "--root-owner-group", "-Zxz", "-z6", "--build", tree, deb], check=True)
    unpack = work / "unpacked"
    subprocess.run(["dpkg-deb", "--extract", deb, unpack], check=True)
    if sorted(p.relative_to(unpack) for p in unpack.rglob("*") if p.is_file()) != [
            p.relative_to(tree) for p in files]:
        sys.exit("Unexpected Debian package contents")
    for path in files:
        copy = unpack / path.relative_to(tree)
        if digest(copy) != digest(path) or copy.stat().st_mode != path.stat().st_mode:
            sys.exit(f"Debian package integrity check failed for {copy}")


def make_portable(tree, archive):
    files = {"AutoDuty/autoduty": BIN, "AutoDuty/autoduty.png": ICON,
             "AutoDuty/NOTICE.txt": DOC / "NOTICE.txt", "AutoDuty/README-Linux.md": DOC / "README-Linux.md"}
    with tarfile.open(archive, "w:gz", compresslevel=7) as tar:
        for name, path in files.items():
            info = tar.gettarinfo(tree / path, arcname=name)
            info.uid = info.gid = 0
            info.uname = info.gname = "root"
            with (tree / path).open("rb") as stream:
                tar.addfile(info, stream)
    with tarfile.open(archive, "r:gz") as tar:
        if tar.getnames() != list(files):
            sys.exit("Unexpected portable package contents")
        for info in tar:
            path = tree / files[info.name]
            if not info.isfile() or info.mode != path.stat().st_mode & 0o777:
                sys.exit(f"Invalid portable file mode for {info.name}")
            with tar.extractfile(info) as stream:
                if hashlib.file_digest(stream, "sha256").hexdigest() != digest(path):
                    sys.exit(f"Portable package integrity check failed for {info.name}")


def main():
    os.chdir(Path(__file__).resolve().parent.parent)
    os.umask(0o022)
    if (sys.platform != "linux" or platform.machine() != "x86_64"
            or f"host: {TARGET}" not in output("rustc", "-vV").splitlines()):
        sys.exit(f"Build on a {TARGET} host")
    version = tomllib.loads(Path("Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    messages = output("cargo", "build", "--locked", "--release", "--bin", "autoduty",
                      "--message-format=json-render-diagnostics")
    artifacts = [json.loads(line) for line in messages.splitlines()]
    binary, = [Path(a["executable"]) for a in artifacts if a.get("executable")
               and a["target"]["name"] == "autoduty" and a["target"]["kind"] == ["bin"]]
    with binary.open("rb") as f:
        header = f.read(20)
    if header[:6] != b"\x7fELF\x02\x01" or header[18:20] != b"\x3e\x00":
        sys.exit("Expected a Linux x86-64 executable")
    out = Path("release/linux").resolve()
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=out) as temp:
        work = Path(temp)
        tree = work / "debian/autoduty"
        install(binary, tree / BIN, 0o755)
        install("icons/icon.png", tree / ICON)
        themes = tree / "usr/share/icons/hicolor"
        for size in (16, 20, 24, 32, 48, 64, 128):
            install(f"icons/icon-{size}.png", themes / f"{size}x{size}/apps/autoduty.png")
        install("icons/icon.svg", themes / "scalable/apps/autoduty.svg")
        install("packaging/autoduty.desktop", tree / DESKTOP)
        install("README-Linux.md", tree / DOC / "README-Linux.md")
        notice = tree / DOC / "NOTICE.txt"
        subprocess.run([sys.executable, "packaging/licenses.py", TARGET, notice], check=True)
        text = notice.read_text(encoding="utf-8")
        if not all(name in text for name in ("SIL OPEN FONT LICENSE", "Lucide", "Slint", "x11-dl")):
            sys.exit("Missing Linux attribution in NOTICE.txt")
        deb = work / f"autoduty-{version}-amd64.deb"
        archive = work / f"AutoDuty-{version}-linux-x86_64.tar.gz"
        make_deb(work, tree, version, deb)
        make_portable(tree, archive)
        sums = work / "SHA256SUMS.txt"
        with sums.open("w", encoding="ascii") as checksums:
            for path in (deb, archive):
                print(f"{digest(path)}  {path.name}", file=checksums)
        for path in (deb, archive, sums):
            path.replace(out / path.name)
    subprocess.run(["sha256sum", "-c", "SHA256SUMS.txt"], cwd=out, check=True)


if __name__ == "__main__":
    main()
