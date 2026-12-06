"""Verify that public NOTICE attribution reaches both release packagers."""

import importlib.util
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PATCHER = ROOT / "patcher"
PUBLIC_ROOT = PATCHER / "public-root"
NOTICE = (PUBLIC_ROOT if PUBLIC_ROOT.is_dir() else ROOT) / "NOTICE"

STAGE_PROBE = """\
import java.nio.file.Path;

class StageDistributionNoticeProbe {
    public static void main(String[] args) {
        Path root = Path.of(args[0]);
        GaiusPatcher.Build.stageDistributionNotice(root, Path.of(args[1]));
    }
}
"""


def stage_notice(source_root, target, classes):
    classes.mkdir()
    probe = classes / "StageDistributionNoticeProbe.java"
    probe.write_text(STAGE_PROBE, encoding="utf-8")
    subprocess.run(["javac", "-d", classes, PATCHER / "GaiusPatcher.java", probe], check=True)
    subprocess.run(["java", "-cp", classes, probe.stem, source_root, target], check=True)


def load_packager(name):
    path = ROOT / "port" / "scripts" / (name + ".py")
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


@unittest.skipUnless(shutil.which("java") and shutil.which("javac"), "JDK is not installed")
class DistributionNoticeTest(unittest.TestCase):
    def test_public_notice_is_preserved_by_release_packagers(self):
        with tempfile.TemporaryDirectory(prefix="gaius-notice-") as temp:
            root = Path(temp)
            source = root / "source"
            source.mkdir()
            shutil.copyfile(NOTICE, source / "NOTICE")
            staged = root / "staged"
            stage_notice(source, staged / "NOTICE", root / "classes")
            shutil.copyfile(ROOT / "LICENSE", staged / "LICENSE")
            shutil.copytree(ROOT / "LICENSES", staged / "LICENSES")

            notice = (staged / "NOTICE").read_text(encoding="utf-8")
            self.assertIn("This distribution includes the following third-party software.", notice)
            self.assertIn("License text index", notice)
            pages = load_packager("build-pages-site")
            portable = load_packager("build-portable-html")
            embedded = portable.add_license_notice("<html><body></body></html>", staged)
            block_start = '<script type="text/plain" id="gaius-license-notice">'
            self.assertIn(block_start, embedded)
            sidecar = portable.write_license_sidecar(root / "portable" / "Gaius.html", staged)

            for name, text in {
                "distribution NOTICE": notice,
                "Pages THIRD-PARTY-NOTICES.txt": pages.license_text(staged) + "\n",
                "portable embedded license": embedded.split(block_start, 1)[1].split("</script>", 1)[0],
                "portable sidecar": sidecar.read_text(encoding="utf-8"),
            }.items():
                with self.subTest(output=name):
                    self.assertIn("minecraft-web (chiikabu/webcraft) — Apache-2.0", text)
                    self.assertIn("Copyright 2026 chiikabu", text)
                    for filename in ("GlslDerivativeHoist", "GlslFixer", "GlslPreprocessor", "GlslTranslator"):
                        self.assertIn(f"port/tools/shader2/adapter/src/dev/gaius/shader2/glsl/{filename}.java", text)


if __name__ == "__main__":
    unittest.main()
