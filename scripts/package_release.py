"""Package a FileVPN release binary with safe configuration examples."""

import argparse
import re
import shutil
import tempfile
from pathlib import Path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("platform", choices=("linux", "windows", "macos"))
    parser.add_argument("version")
    parser.add_argument("directory", type=Path)
    parser.add_argument("--arch", choices=("x86_64", "arm64"), default="x86_64")
    args = parser.parse_args()
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+(?:-[A-Za-z0-9.-]+)?", args.version):
        parser.error("version must be a release version without the v prefix")
    if args.platform != "macos" and args.arch != "x86_64":
        parser.error("arm64 packaging is supported only for macOS")

    executable = "filevpn.exe" if args.platform == "windows" else "filevpn"
    platform_arch = f"{args.platform}-{args.arch}"
    archive = f"filevpn-v{args.version}-{platform_arch}"
    root = Path(__file__).resolve().parents[1]
    result = args.directory.resolve()
    binary = result / "bin" / platform_arch / executable
    with tempfile.TemporaryDirectory(dir=result) as temporary:
        stage = Path(temporary) / archive
        stage.mkdir()
        shutil.copy2(binary, stage / executable)
        shutil.copy2(root / "docs/assets/filevpn.svg", stage / "filevpn.svg")
        if args.platform == "windows":
            shutil.copy2(root / "docs/assets/filevpn.ico", stage / "filevpn.ico")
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
