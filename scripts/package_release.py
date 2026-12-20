"""Package a FileVPN release binary with safe configuration examples."""

import argparse
import re
import shutil
import tempfile
from pathlib import Path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("platform", choices=("linux", "windows"))
    parser.add_argument("version")
    parser.add_argument("directory", type=Path)
    args = parser.parse_args()
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+(?:-[A-Za-z0-9.-]+)?", args.version):
        parser.error("version must be a release version without the v prefix")

    executable = "filevpn.exe" if args.platform == "windows" else "filevpn"
    archive = f"filevpn-v{args.version}-{args.platform}-x86_64"
    root = Path(__file__).resolve().parents[1]
    result = args.directory.resolve()
    binary = result / "bin" / f"{args.platform}-x86_64" / executable
    with tempfile.TemporaryDirectory(dir=result) as temporary:
        stage = Path(temporary) / archive
        stage.mkdir()
        shutil.copy2(binary, stage / executable)
        examples = root / "docs/examples"
        for sample in sorted(examples.rglob("*.yaml")):
            destination = stage / "examples" / sample.relative_to(examples)
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(sample, destination)
        format_name = "zip" if args.platform == "windows" else "gztar"
        output = shutil.make_archive(str(Path(temporary) / archive), format_name, temporary, archive)
        output_path = Path(output)
        output_path.replace(result / output_path.name)
        print(result / output_path.name)


if __name__ == "__main__":
    main()
