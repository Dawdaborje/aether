#!/usr/bin/env python3
"""Pack the plugins an edition carries into the zip `AETHER_BUNDLE` points the build at.

    pack_plugins.py medium out.zip [--plugins ../plugins/borjestech]

A plugin whose dependencies are not packed is left out, and named on stderr.
"""
import argparse
import re
import sys
import tomllib
import zipfile
from pathlib import Path

# Workspaces whose source is not public: no download carries them.
PRIVATE = {"ae_themes"}
# Workspaces per edition; None is every public workspace there is.
EDITIONS = {"slim": [], "medium": ["base", "accounting"], "full": None}
NOT_SHIPPED_DIRS = {"target", "node_modules", ".git", "tests", "app_dir", "__pycache__"}
NOT_SHIPPED_FILES = re.compile(r"\.rs$|^Cargo\.(toml|lock)$|^\.gitignore$")


def plugins_of(workspace: Path) -> dict:
    """Member name -> (folder, dependency names, wasm file)."""
    manifest = tomllib.loads((workspace / "workspace.toml").read_text())
    found = {}
    for member in manifest["workspace"].get("plugins", {}).values():
        folder = workspace / member["path"]
        plugin = tomllib.loads((folder / "plugin.toml").read_text())["plugin"]
        deps = [re.split(r"[@ ]", d)[0] for d in plugin.get("dependencies", [])]
        found[plugin["name"]] = (folder.resolve(), deps, plugin.get("wasm_file"))
    return found


def select(root: Path, edition: str) -> tuple[dict, list[str]]:
    """The workspaces to pack (folder -> its plugins) and the plugins left out."""
    names = EDITIONS[edition]
    if names is None:
        names = sorted(p.parent.name for p in root.glob("*/workspace.toml") if p.parent.name not in PRIVATE)
    chosen = {root / name: plugins_of(root / name) for name in names}
    left_out = []
    while True:
        have = {n for plugins in chosen.values() for n in plugins}
        short = [(ws, n) for ws, plugins in chosen.items() for n, (_, deps, _) in plugins.items() if not have.issuperset(deps)]
        if not short:
            return {ws: p for ws, p in chosen.items() if p}, left_out
        for ws, name in short:
            del chosen[ws][name]
            left_out.append(name)


def workspace_manifest(workspace: Path, plugins: dict) -> str:
    """`workspace.toml` without the members that are not packed."""
    kept = {folder.name for folder, _, _ in plugins.values()}
    lines, in_members = [], False
    for line in (workspace / "workspace.toml").read_text().splitlines(keepends=True):
        if line.startswith("["):
            in_members = line.strip() == "[workspace.plugins]"
        member = re.match(r'\s*[\w-]+\s*=\s*\{\s*path\s*=\s*"\./([^"]+)"', line)
        if in_members and member and member[1] not in kept:
            continue
        lines.append(line)
    return "".join(lines)


def files_of(folder: Path):
    for path in sorted(folder.rglob("*")):
        parts = path.relative_to(folder).parts
        if path.is_file() and not NOT_SHIPPED_DIRS.intersection(parts[:-1]) and not NOT_SHIPPED_FILES.search(path.name):
            yield path


def pack(root: Path, edition: str, out: Path) -> list[str]:
    chosen, left_out = select(root, edition)
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as archive:

        def add(name: str, data: bytes):
            # A fixed date, so the same plugins give the same bytes.
            info = zipfile.ZipInfo(name, (1980, 1, 1, 0, 0, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            archive.writestr(info, data)

        for workspace, plugins in chosen.items():
            ws = workspace.name
            add(f"{ws}/workspace.toml", workspace_manifest(workspace, plugins).encode())
            dropped = {(workspace / name).resolve() for name in left_out}
            members = {folder for folder, _, _ in plugins.values()}
            for folder, _, wasm in plugins.values():
                if wasm and not (folder / wasm).is_file():
                    sys.exit(f"{folder}: {wasm} is not built")
            for path in files_of(workspace.resolve()):
                real = path.resolve()
                if path.name == "workspace.toml" or any(real.is_relative_to(d) for d in dropped - members):
                    continue
                add(f"{ws}/{path.relative_to(workspace.resolve()).as_posix()}", path.read_bytes())
    return left_out


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("edition", choices=EDITIONS)
    parser.add_argument("out", type=Path)
    parser.add_argument("--plugins", type=Path, default=Path(__file__).resolve().parents[2] / "plugins" / "borjestech")
    args = parser.parse_args()
    for name in pack(args.plugins, args.edition, args.out):
        print(f"left out {name}: it needs a plugin this edition does not carry", file=sys.stderr)
    print(f"{args.out}: {args.out.stat().st_size / 1e6:.1f} MB")


if __name__ == "__main__":
    main()
