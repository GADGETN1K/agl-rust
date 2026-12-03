"""Read the background layers from the user's installed Arizona launcher."""
import json
import struct
import sys
from pathlib import Path

config = Path(sys.argv[1])
project_name = sys.argv[2]
prefix = config.parent / "prefix"
launcher = None
if config.is_file():
    for line in config.read_text(encoding="utf-8").splitlines():
        key, _, value = line.partition("=")
        if key == "WINEPREFIX":
            prefix = Path(value.strip('"'))
        elif key == "LAUNCHER_EXE" and value.strip('"'):
            launcher = Path(value.strip('"'))

if len(sys.argv) > 3:
    override = Path(sys.argv[3])
    if launcher is not None and launcher.is_relative_to(prefix):
        launcher = override / launcher.relative_to(prefix)
    prefix = override


def write_layers(layers):
    for data in layers:
        sys.stdout.buffer.write(struct.pack("<I", len(data)))
        sys.stdout.buffer.write(data)


def cached_layers():
    for directory in (prefix / "drive_c/users").glob(
        "*/AppData/Roaming/arizona-launcher/theme-assets"
    ):
        try:
            manifest = json.loads((directory / "manifest.json").read_text(encoding="utf-8"))
            project = manifest[project_name]
            layers = []
            for key in ("bg", "character"):
                name = project[key]
                if not isinstance(name, str) or Path(name).name != name:
                    break
                path = directory / name
                if not 0 < path.stat().st_size <= 30 * 1024 * 1024:
                    break
                layers.append(path.read_bytes())
            if len(layers) == 2:
                return layers
        except (OSError, ValueError, KeyError, TypeError):
            continue
    return None


layers = cached_layers()
if layers:
    write_layers(layers)
    sys.exit(0)
if project_name != "arizona":
    sys.exit(1)

archive = launcher.parent / "resources/app.asar" if launcher else None
if not archive or not archive.is_file():
    archive = next(
        (prefix / "drive_c/users").glob(
            "*/AppData/Local/Programs/Arizona Games Launcher/resources/app.asar"
        ),
        None,
    )
if archive is None:
    sys.exit(1)

with archive.open("rb") as stream:
    marker, header_size, _, json_size = struct.unpack("<4I", stream.read(16))
    if marker != 4 or not 0 < json_size <= min(header_size - 8, 8 * 1024 * 1024):
        sys.exit(1)
    entry = json.loads(stream.read(json_size))
    for component in ("static", "app", "assets"):
        entry = entry["files"][component]
    assets = entry["files"]
    names = ("3f41b5176da2298229ee.png", "66e6fc77e3943231ad6f.png")
    if not all(name in assets for name in names):
        sys.exit(1)
    for name in names:
        asset = assets[name]
        size = asset["size"]
        if not 0 < size <= 16 * 1024 * 1024:
            sys.exit(1)
        stream.seek(8 + header_size + int(asset["offset"]))
        data = stream.read(size)
        if len(data) != size:
            sys.exit(1)
        sys.stdout.buffer.write(struct.pack("<I", size))
        sys.stdout.buffer.write(data)
