#!/usr/bin/env python3
"""Build the downloads: every edition for every system, into dist/.

    release.py all                                  # 3 editions x 4 systems
    release.py medium --target linux-x64            # one of them
    release.py all --target host --dry-run          # show the commands, run nothing

It builds the web app and the plugins first, so nothing stale is shipped. Nothing is uploaded.
"""
import argparse
import hashlib
import os
import shutil
import subprocess
import sys
import tomllib
from pathlib import Path

from pack_plugins import EDITIONS, pack, select

REPO = Path(__file__).resolve().parents[1]

# Name -> (Rust target, cargo subcommand). Linux is linked against an old glibc so that a build made
# on a new distribution still starts on older servers.
GLIBC = "2.31"
TARGETS = {
    "linux-x64": ("x86_64-unknown-linux-gnu", ["zigbuild"]),
    "linux-arm64": ("aarch64-unknown-linux-gnu", ["zigbuild"]),
    "windows-x64": ("x86_64-pc-windows-msvc", ["xwin", "build"]),
    "macos-arm64": ("aarch64-apple-darwin", ["zigbuild"]),
    "host": (None, ["build"]),
}
RELEASED = [name for name in TARGETS if name != "host"]


def cargo_command(target: str) -> list[str]:
    triple, subcommand = TARGETS[target]
    command = ["cargo", *subcommand, "--release", "-p", "aether"]
    if triple:
        command += ["--target", f"{triple}.{GLIBC}" if "linux" in triple else triple]
    return command


def built_binary(target: str, target_dir: Path) -> Path:
    triple = TARGETS[target][0]
    name = "aether.exe" if target.startswith("windows") else "aether"
    return target_dir / (triple or "") / "release" / name


def missing_tools(targets: list[str]) -> list[str]:
    """What has to be installed before these targets can be built, as the commands to run."""
    need = []
    triples = [TARGETS[t][0] for t in targets if TARGETS[t][0]]
    if triples:
        installed = subprocess.run(["rustup", "target", "list", "--installed"], capture_output=True, text=True, check=True).stdout.split()
        need += [f"rustup target add {t}" for t in triples if t not in installed]
    subcommands = {TARGETS[t][1][0] for t in targets}
    if "zigbuild" in subcommands:
        need += [] if shutil.which("cargo-zigbuild") else ["cargo install cargo-zigbuild"]
        need += [] if shutil.which("zig") else ["install zig"]
    if "xwin" in subcommands:
        need += [] if shutil.which("cargo-xwin") else ["cargo install cargo-xwin"]
    if "macos-arm64" in targets and not os.environ.get("SDKROOT"):
        need.append("set SDKROOT to a macOS SDK folder")
    return need


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("edition", nargs="+", choices=[*EDITIONS, "all"])
    parser.add_argument("--target", nargs="+", choices=[*TARGETS, "all"], default=["all"])
    parser.add_argument("--plugins", type=Path, default=REPO.parent / "plugins" / "borjestech")
    parser.add_argument("--dry-run", action="store_true")
    args = parser.parse_args()
    editions = list(EDITIONS) if "all" in args.edition else args.edition
    targets = RELEASED if "all" in args.target else args.target

    need = missing_tools(targets)
    if need and not args.dry_run:
        sys.exit("Missing for these targets:\n  " + "\n  ".join(need))

    def run(command: list, env: dict | None = None):
        shown = " ".join(f"{k}={v}" for k, v in (env or {}).items())
        print("+", shown, *command, flush=True)
        if not args.dry_run:
            subprocess.run([str(c) for c in command], cwd=REPO, env={**os.environ, **(env or {})}, check=True)

    version = tomllib.loads((REPO / "aether" / "Cargo.toml").read_text())["package"]["version"]
    dist = REPO / "dist"
    target_dir = Path(os.environ.get("CARGO_TARGET_DIR", REPO / "target"))
    dist.mkdir(exist_ok=True)

    run(["pnpm", "--dir", "web", "install", "--frozen-lockfile"])
    run(["pnpm", "--dir", "web", "run", "build"])

    built = set()
    for edition in editions:
        chosen, left_out = select(args.plugins, edition)
        for name in left_out:
            print(f"{edition}: left out {name}, it needs a plugin this edition does not carry")
        for plugins in chosen.values():
            for folder, _, wasm in plugins.values():
                if wasm and folder not in built and (folder / "Makefile").is_file():
                    run(["make", "-C", folder, "build"])
                    built.add(folder)
        bundle = ""
        if chosen:
            bundle = dist / f"plugins-{edition}.zip"
            if not args.dry_run:
                pack(args.plugins, edition, bundle)
        for target in targets:
            run(cargo_command(target), {"AETHER_BUNDLE": str(bundle), "AETHER_EMBED_WEB": "1"})
            suffix = ".exe" if target.startswith("windows") else ""
            out = dist / f"aether-{version}-{edition}-{target}{suffix}"
            if not args.dry_run:
                shutil.copy2(built_binary(target, target_dir), out)
                print(f"{out.name}: {out.stat().st_size / 1e6:.0f} MB")

    if not args.dry_run:
        lines = [
            f"{hashlib.sha256(path.read_bytes()).hexdigest()}  {path.name}\n"
            for path in sorted(dist.glob(f"aether-{version}-*"))
        ]
        (dist / "SHA256SUMS").write_text("".join(lines))
        print(f"Checksums in {dist / 'SHA256SUMS'}")


if __name__ == "__main__":
    main()
