"""Local input boundary and Rust consumer checks for the standalone probe."""

import os
from pathlib import Path
import subprocess
import tempfile
import unittest

import generate_schema as generator


class SchemaTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name)
        self.output = self.tmp / "schema_data.rs"

    def test_descriptor_rejected_before_class_loading(self):
        version = self.tmp / "versions/26.3"
        version.mkdir(parents=True)
        (version / "26.3.json").write_text("{}")
        with self.assertRaisesRegex(ValueError, "launcher descriptor"):
            generator.generate(self.tmp, self.output)
        self.assertFalse(self.output.exists())

    def test_file_hash_is_checked(self):
        jar = self.tmp / "library.jar"
        jar.write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError, "sha1 mismatch"):
            generator.verify(jar, "sha1", "0" * 40)

    def test_output_protection(self):
        self.output.write_bytes(b"keep")
        with self.assertRaises(FileExistsError):
            generator.generate(self.tmp, self.output)
        self.assertEqual(self.output.read_bytes(), b"keep")
        link = self.tmp / "checkout"
        link.symlink_to(generator.HERE, target_is_directory=True)
        with self.assertRaisesRegex(ValueError, "outside the source tree"):
            generator.generate(self.tmp, link / "schema_data.rs")

    @unittest.skipUnless(os.environ.get("GAIUS_SCHEMA_GAME_DIR"), "needs the local 26.3 installation")
    def test_live_rust_table(self):
        generator.generate(Path(os.environ["GAIUS_SCHEMA_GAME_DIR"]), self.output)
        source = self.tmp / "consumer.rs"
        source.write_text('''
mod schema { pub type SchemaRow = (&'static str, &'static str, u32, &'static [(&'static str, bool)]); }
mod generated { include!("schema_data.rs"); }
fn main() {
    let rows = generated::SCHEMAS;
    assert_eq!(rows.len(), 157);
    assert!(rows.windows(2).all(|p| (p[0].0, p[0].1) < (p[1].0, p[1].1)));
    assert!(rows.iter().all(|r| r.3.windows(2).all(|p| p[0].0 < p[1].0)));
    let root = rows.iter().find(|r| r.0 == "root").unwrap();
    assert_eq!(root.2, 0);
    assert!(!root.3.is_empty() && root.3.iter().all(|f| f.1));
    let unused = rows.iter().filter(|r| r.0 != "root" && r.2 == 0).collect::<Vec<_>>();
    assert!(!unused.is_empty() && unused.iter().all(|r| r.3.iter().all(|f| !f.1)));
    assert!(rows.iter().any(|r| r.2 > 0 && r.3.iter().any(|f| f.1) && r.3.iter().any(|f| !f.1)));
}
''')
        binary = self.tmp / "consumer"
        subprocess.run(["rustc", source, "-o", binary], check=True)
        subprocess.run([binary], check=True)


if __name__ == "__main__":
    unittest.main()
