"""Build the native x64 executable, notices, NSIS installer and portable ZIP."""
import argparse
import hashlib
import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tomllib
import zipfile


def run(*args):
    subprocess.run(args, check=True)


def verify_portable(portable, exe, notice):
    files = [exe, notice]
    with zipfile.ZipFile(portable) as archive:
        if (sorted(archive.namelist()) != sorted(file.name for file in files)
                or archive.testzip()
                or any(archive.read(file.name) != file.read_bytes() for file in files)):
            sys.exit("Portable archive verification failed")
    data = exe.read_bytes()
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    if (data[:2] != b"MZ" or data[pe:pe + 4] != b"PE\0\0"
            or struct.unpack_from("<H", data, pe + 4)[0] != 0x8664
            or struct.unpack_from("<H", data, pe + 24)[0] != 0x20B
            or struct.unpack_from("<H", data, pe + 24 + 68)[0] != 2):
        sys.exit("Expected an x86-64 Windows GUI executable")
    text = notice.read_text(encoding="utf-8")
    if not all(name in text for name in ("SIL OPEN FONT LICENSE", "Lucide", "Slint")):
        sys.exit("Missing required attribution in NOTICE.txt")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", choices=["x86_64-pc-windows-msvc", "x86_64-pc-windows-gnu"],
                        default="x86_64-pc-windows-msvc" if os.name == "nt" else "x86_64-pc-windows-gnu")
    target = parser.parse_args().target
    os.chdir(Path(__file__).resolve().parent.parent)
    version = tomllib.loads(Path("Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    compiler = shutil.which("makensis") or Path(os.environ.get("ProgramFiles(x86)", "")) / "NSIS/makensis.exe"
    if not Path(compiler).is_file():
        sys.exit("NSIS 3 is required. Install it or add makensis to PATH.")
    run("cargo", "build", "--locked", "--release", "--target", target)
    out = Path("release")
    out.mkdir(exist_ok=True)
    exe = out / "AutoDuty.exe"
    notice = out / "NOTICE.txt"
    installer = out / "AutoDuty-Setup-x64.exe"
    portable = out / "AutoDuty-Portable-x64.zip"
    shutil.copyfile(Path("target") / target / "release/autoduty.exe", exe)
    run(sys.executable, "packaging/licenses.py", target)
    flag = "/" if os.name == "nt" else "-"
    run(compiler, f"{flag}DVERSION={version}", "packaging/setup.nsi")
    with zipfile.ZipFile(portable, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as archive:
        for file in [exe, notice]:
            archive.write(file, file.name)
    verify_portable(portable, exe, notice)
    with (out / "SHA256SUMS.txt").open("w", encoding="ascii", newline="\n") as checksums:
        for file in [installer, portable, exe, notice]:
            digest = hashlib.sha256(file.read_bytes()).hexdigest()
            print(f"{digest}  {file.name}", file=checksums)


if __name__ == "__main__":
    main()
