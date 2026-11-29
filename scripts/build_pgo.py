"""Build a native profile-guided CLI from a representative UTF-8 input file."""

import argparse
import os
import subprocess
import tempfile
from pathlib import Path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("text", type=Path, help="representative training text")
    parser.add_argument("command", nargs=argparse.REMAINDER,
                        help="CLI command to profile (default: both quote policies with and without attribution joining)")
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    rustc = os.environ.get("RUSTC", "rustc")
    version = subprocess.check_output([rustc, "-vV"], text=True)
    host = next(line.split()[1] for line in version.splitlines() if line.startswith("host:"))
    sysroot = Path(subprocess.check_output([rustc, "--print", "sysroot"], text=True).strip())
    bundled = sysroot / "lib" / "rustlib" / host / "bin" / "llvm-profdata"
    profdata = os.environ.get("LLVM_PROFDATA") or bundled
    if not os.environ.get("LLVM_PROFDATA") and not bundled.is_file():
        parser.error("use the pgo Nix shell or install rustup's llvm-tools-preview component")

    flags = os.environ.get("CARGO_ENCODED_RUSTFLAGS")
    if flags is None:
        flags = "\x1f".join(os.environ.get("RUSTFLAGS", "").split())
    target = Path(os.environ.get("CARGO_TARGET_DIR", root / "target")).resolve() / "pgo"
    target.mkdir(parents=True, exist_ok=True)
    with args.text.open("rb") as source, tempfile.TemporaryDirectory(dir=target) as temp:
        work = Path(temp)
        raw = work / "raw"
        raw.mkdir()
        profile = work / "merged.profdata"
        binary = work / host / "release" / "ja-segmenter"

        def build(option):
            env = dict(os.environ, CARGO_ENCODED_RUSTFLAGS="\x1f".join(filter(None, [flags, option])))
            subprocess.run(["cargo", "build", "--release", "--locked", "--target", host,
                            "--target-dir", work, "--bin", "ja-segmenter"],
                           cwd=root, env=env, check=True)

        build(f"-Cprofile-generate={raw}")
        commands = [args.command] if args.command else [
            ["sentences", mode, *flags] for mode in ("split-quotes", "keep-quotes")
            for flags in ([], ["--join-attribution"])
        ]
        for command in commands:
            source.seek(0)
            subprocess.run([binary, *command], stdin=source, stdout=subprocess.DEVNULL, check=True,
                           env=dict(os.environ, LLVM_PROFILE_FILE=str(raw / "%m-%p.profraw")))
        subprocess.run([profdata, "merge", "-o", profile, raw], check=True)
        build(f"-Cprofile-use={profile}")
        destination = target / binary.name
        os.replace(binary, destination)
        print(destination)


if __name__ == "__main__":
    main()
