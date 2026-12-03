"""Offline output stream reconstruction and javac probes for both path/accessor overloads."""
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
from test_teavm_file_input_stream import ACCESSOR, check_stream


class FileOutputStreamTest(unittest.TestCase):
    def test_public_source_and_constructors(self):
        # Expected SHA-256 of the reconstructed source for the 26.3 release.
        check_stream(self, 'TFileOutputStream', 'teavm-file-output-stream.gpatch',
                     'fae845b07cda3f2a392a0a143bec8d9a9874f0f00eefc5d58aa0ef1380b9c115',
                     '70944ff487990555e5fa5d8455b523375cf7ad9470d5df6eea25cf3d036874ba',
                     '    static TFileOutputStream open(String path, VirtualFileAccessor accessor) {\n'
                     '        return new TFileOutputStream(path, accessor);\n    }\n'
                     '    static TFileOutputStream truncate(String path, VirtualFileAccessor accessor)\n'
                     '            throws java.io.IOException {\n'
                     '        return new TFileOutputStream(path, accessor, true);\n    }',
                     [f'(Ljava/lang/String;{ACCESSOR})V', f'(Ljava/lang/String;{ACCESSOR}Z)V'])


if __name__ == '__main__':
    unittest.main()
