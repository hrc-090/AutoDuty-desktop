"""Build the native x64 executable, notices, NSIS installer and portable ZIP."""
import argparse
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tomllib
import zipfile


def run(*args):
    subprocess.run(args, check=True)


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
    with zipfile.ZipFile(portable) as archive:
        if archive.testzip() or archive.read(exe.name) != exe.read_bytes():
            sys.exit("Portable archive verification failed")
    with (out / "SHA256SUMS.txt").open("w", encoding="ascii", newline="\n") as checksums:
        for file in [installer, portable, exe, notice]:
            digest = hashlib.sha256(file.read_bytes()).hexdigest()
            print(f"{digest}  {file.name}", file=checksums)


if __name__ == "__main__":
    main()
