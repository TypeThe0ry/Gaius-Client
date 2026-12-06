#!/usr/bin/env python3
"""Create the two original HUD examples without packing executable content."""
import argparse
from pathlib import Path
from zipfile import ZipFile, ZipInfo, ZIP_DEFLATED


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    source = Path(__file__).resolve().parents[1] / "web" / "gmod-examples"
    args.output.mkdir(parents=True, exist_ok=True)
    for example in ("coords", "marker"):
        directory = source / example
        output = args.output / f"gaius-{example}.gmod"
        with ZipFile(output, "x") as pack:
            for member in sorted(directory.rglob("*.json")):
                info = ZipInfo(member.relative_to(directory).as_posix())
                pack.writestr(info, member.read_bytes(), compress_type=ZIP_DEFLATED)
        with ZipFile(output) as pack:
            assert pack.testzip() is None
        print(output.resolve())


if __name__ == "__main__":
    main()
