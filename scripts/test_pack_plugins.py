"""python3 -m unittest discover scripts"""
import tempfile
import unittest
import zipfile
from pathlib import Path

from pack_plugins import pack


def write(path: Path, text: str):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)


class Pack(unittest.TestCase):
    def test_a_plugin_missing_a_dependency_is_left_out_with_its_dependants(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for ws, plugins in {"base": {"currency": []}, "accounting": {"gl": ["currency"], "gl_erp": ["gl", "stock"], "extra": ["gl_erp"]}}.items():
                members = "".join(f'{n} = {{ path = "./{n}" }}\n' for n in plugins)
                write(root / ws / "workspace.toml", f'[workspace]\nname = "{ws}"\n\n[workspace.plugins]\n{members}')
                for name, deps in plugins.items():
                    write(root / ws / name / "plugin.toml", f'[plugin]\nname = "{name}"\ndependencies = {deps}\n')
                    write(root / ws / name / "src" / "lib.rs", "")

            left_out = pack(root, "medium", root / "out.zip")

            self.assertEqual(sorted(left_out), ["extra", "gl_erp"])
            with zipfile.ZipFile(root / "out.zip") as archive:
                self.assertEqual(
                    sorted(archive.namelist()),
                    ["accounting/gl/plugin.toml", "accounting/workspace.toml", "base/currency/plugin.toml", "base/workspace.toml"],
                )
                self.assertNotIn("gl_erp", archive.read("accounting/workspace.toml").decode())


if __name__ == "__main__":
    unittest.main()
