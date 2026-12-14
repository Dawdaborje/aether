#!/usr/bin/env python3
"""Build the downloads: every edition for every system, into dist/.

    release.py all                                  # 3 editions x 4 systems
    release.py medium --target linux-x64            # one of them
    release.py all --target host --dry-run          # show the commands, run nothing
    release.py all --target linux-x64 --low-memory  # on a machine with little free memory
    release.py all --upload                         # and put the files on the GitHub release

It builds the web app and the plugins first, so nothing stale is shipped. Nothing is uploaded without
--upload, which needs the tag v<version> to be on GitHub already and the `gh` command signed in.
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

# surrealdb-core as one codegen unit needs about 7 GB; in 16, two crates at a time, much less. The
# program is a little larger and slower, so this is for machines that cannot build it otherwise.
LOW_MEMORY = {"CARGO_BUILD_JOBS": "2", "CARGO_PROFILE_RELEASE_CODEGEN_UNITS": "16", "CARGO_INCREMENTAL": "0"}


def cargo_command(target: str) -> list[str]:
    triple, subcommand = TARGETS[target]
    command = ["cargo", *subcommand, "--release", "--locked", "-p", "aether"]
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


def release_notes(version: str) -> str:
    """The section of CHANGELOG.md for this version."""
    section = (REPO / "CHANGELOG.md").read_text().split(f"## [{version}]", 1)
    if len(section) == 1:
        sys.exit(f"CHANGELOG.md has no section for {version}")
    return section[1].split("\n", 1)[1].split("\n## [", 1)[0].strip() + "\n"


def upload(version: str, dist: Path):
    """Put the downloads and their checksums on the release of the tag, making it if needed."""
    tag = f"v{version}"
    files = [str(p) for p in sorted(dist.glob(f"aether-{version}-*"))] + [str(dist / "SHA256SUMS")]
    if subprocess.run(["gh", "release", "view", tag], cwd=REPO, capture_output=True).returncode != 0:
        notes = dist / "NOTES.md"
        notes.write_text(release_notes(version))
        create = ["gh", "release", "create", tag, "--verify-tag", "--title", f"Aether {version}", "--notes-file", str(notes)]
        subprocess.run(create, cwd=REPO, check=True)
    subprocess.run(["gh", "release", "upload", tag, *files, "--clobber"], cwd=REPO, check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("edition", nargs="+", choices=[*EDITIONS, "all"])
    parser.add_argument("--target", nargs="+", choices=[*TARGETS, "all"], default=["all"])
    parser.add_argument("--plugins", type=Path, default=REPO.parent / "plugins" / "borjestech")
    parser.add_argument("--dry-run", action="store_true")
    parser.add_argument("--low-memory", action="store_true", help="build with less memory")
    parser.add_argument("--upload", action="store_true", help="upload to the GitHub release of this version")
    args = parser.parse_args()
    editions = list(EDITIONS) if "all" in args.edition else args.edition
    targets = RELEASED if "all" in args.target else args.target

    need = missing_tools(targets)
    if need and not args.dry_run:
        sys.exit("Missing for these targets:\n  " + "\n  ".join(need))

    # What the caller already set wins.
    saving = {k: v for k, v in LOW_MEMORY.items() if args.low_memory and k not in os.environ}

    def run(command: list, env: dict | None = None):
        env = {**saving, **(env or {})}
        shown = " ".join(f"{k}={v}" for k, v in env.items())
        print("+", shown, *command, flush=True)
        if not args.dry_run:
            subprocess.run([str(c) for c in command], cwd=REPO, env={**os.environ, **env}, check=True)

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
            # Never this machine's libcrypto: a download must start where there is none.
            env = {"AETHER_BUNDLE": str(bundle), "AETHER_EMBED_WEB": "1", "AWS_LC_SYS_USE_SYSTEM": "0"}
            run(cargo_command(target), env)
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
        if args.upload:
            upload(version, dist)


if __name__ == "__main__":
    main()
