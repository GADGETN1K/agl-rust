"""Read the background layers from the user's installed Arizona launcher."""
import http.client
import os
import json
import tempfile
import shutil
import subprocess
import time
import urllib.request
from urllib.parse import urljoin, urlsplit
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


def save_layers(store, name, layers):
    store.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=store, delete=False) as file:
        temp = Path(file.name)
        try:
            for data in layers:
                file.write(struct.pack("<I", len(data)))
                file.write(data)
            file.close()
            temp.replace(store / name)
        finally:
            temp.unlink(missing_ok=True)


def fetch(url, limit):
    if urlsplit(url).scheme != "https":
        raise ValueError("Ожидается HTTPS-адрес файла темы.")
    request = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0"})
    with urllib.request.urlopen(request, timeout=8) as response:
        data = response.read(limit + 1)
    if not 0 < len(data) <= limit:
        raise ValueError("Недопустимый размер файла темы.")
    return data


def find_project(manifest, project_name):
    if isinstance(manifest, dict):
        for key, value in manifest.items():
            if key.lower() == project_name and isinstance(value, dict):
                return value
        if next((manifest[key] for key in ("gameId", "project", "id") if key in manifest), None) == project_name:
            return manifest
        children = manifest.values()
    elif isinstance(manifest, list):
        children = manifest
    else:
        return None
    for child in children:
        if result := find_project(child, project_name):
            return result
    return None


def asset_url(base, value):
    if isinstance(value, dict):
        value = value.get("url") or value.get("src")
    if not isinstance(value, str) or not value.strip():
        raise ValueError("В манифесте отсутствует адрес слоя.")
    return urljoin(base, value)


THEME_URLS = (
    "https://pc.rod-ins.com/resource/pc-launcher/theme/theme.json",
    "https://rod-pc.react-group.tech/resource/pc-launcher/theme/theme.json",
)


def logo_path(store, project_name):
    if project_name == "arizona":
        data_home = Path(os.environ.get("XDG_DATA_HOME") or Path.home() / ".local/share")
        return data_home / "icons/hicolor/256x256/apps/io.github.gadgetn1k.ArizonaLinuxLauncher.png"
    return store / "rodina-logo.png"


def install_logo(base, project, icon, shortcut):
    try:
        data = fetch(asset_url(base, project.get("logo")), 2 * 1024 * 1024)
        if not data.startswith(b"\x89PNG\r\n\x1a\n"):
            return
        if icon.is_file() and icon.read_bytes() == data:
            return
        icon.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.NamedTemporaryFile(dir=icon.parent, delete=False) as file:
            temp = Path(file.name)
            try:
                file.write(data)
                file.close()
                temp.chmod(0o644)
                temp.replace(icon)
            finally:
                temp.unlink(missing_ok=True)
        if shortcut:
            icon.parents[2].touch()
    except (OSError, ValueError, http.client.HTTPException):
        pass


def remote_layers(project_name, store):
    diagnostics = []
    for index, base in enumerate(THEME_URLS):
        stage = "манифест"
        try:
            raw = fetch(base, 256 * 1024)
            (store / f"{project_name}-manifest-{index}.json").write_bytes(raw)
            project = find_project(json.loads(raw), project_name)
            if project is None:
                raise ValueError(f"В манифесте отсутствует раздел {project_name}.")
            install_logo(base, project, logo_path(store, project_name), project_name == "arizona")
            layers = []
            for key in ("bg", "character"):
                stage = key
                layers.append(fetch(asset_url(base, project.get(key)), 30 * 1024 * 1024))
            diagnostics.append(f"{base} · загружено")
            return layers
        except (OSError, ValueError, TypeError, KeyError, http.client.HTTPException) as error:
            diagnostics.append(f"{base} · {stage} · {error}")
        finally:
            (store / f"{project_name}-seasonal.log").write_text("\n".join(diagnostics), encoding="utf-8")
    return None


def read_layers(directory, project_name):
    try:
        manifest = json.loads((directory / "manifest.json").read_text(encoding="utf-8"))
        project = manifest[project_name]
        layers = []
        for key in ("bg", "character"):
            name = project[key]
            if not isinstance(name, str) or Path(name).name != name or name in (".", ".."):
                return None
            path = directory / name
            if not 0 < path.stat().st_size <= 30 * 1024 * 1024:
                return None
            layers.append(path.read_bytes())
        return layers
    except (OSError, ValueError, KeyError, TypeError):
        return None


store = Path(sys.argv[4])
download = len(sys.argv) > 5 and sys.argv[5] == "--download"
if len(sys.argv) > 5 and not download:
    source = Path(sys.argv[5])
    imported = False
    for project in ("arizona", "rodina"):
        layers = read_layers(source, project)
        if layers:
            save_layers(store, project, layers)
            imported = True
    sys.exit(0 if imported else 1)

seasonal = store / f"{project_name}-seasonal"
if download:
    store.mkdir(parents=True, exist_ok=True)
    attempt = store / f"{project_name}-seasonal-refresh-v2"
    if not attempt.exists() or time.time() - attempt.stat().st_mtime >= 29 * 60:
        attempt.touch()
        layers = remote_layers(project_name, store)
        if layers:
            save_layers(store, seasonal.name, layers)
    elif project_name == "rodina" and not logo_path(store, project_name).is_file():
        for index, base in enumerate(THEME_URLS):
            try:
                raw = (store / f"{project_name}-manifest-{index}.json").read_bytes()
                if project := find_project(json.loads(raw), project_name):
                    path = logo_path(store, project_name)
                    install_logo(base, project, path, False)
                    if path.is_file():
                        break
            except (OSError, ValueError):
                continue
saved = store / project_name
if saved.is_file() and 0 < saved.stat().st_size <= 60 * 1024 * 1024 + 8:
    sys.stdout.buffer.write(saved.read_bytes())
    sys.exit(0)
if seasonal.is_file() and 0 < seasonal.stat().st_size <= 60 * 1024 * 1024 + 8:
    sys.stdout.buffer.write(seasonal.read_bytes())
    sys.exit(0)
for root in dict.fromkeys((prefix, Path.home() / ".wine")):
    for directory in (root / "drive_c/users").glob(
        "*/AppData/Roaming/arizona-launcher/theme-assets"
    ):
        layers = read_layers(directory, project_name)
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
def archive_layers(archive):
    try:
        with archive.open("rb") as stream:
            marker, header_size, _, json_size = struct.unpack("<4I", stream.read(16))
            if marker != 4 or not 0 < json_size <= min(header_size - 8, 8 * 1024 * 1024):
                return None
            entry = json.loads(stream.read(json_size))
            for component in ("static", "app", "assets"):
                entry = entry["files"][component]
            assets = entry["files"]
            layers = []
            for name in ("3f41b5176da2298229ee.png", "66e6fc77e3943231ad6f.png"):
                asset = assets[name]
                size = asset["size"]
                offset = int(asset["offset"])
                if not 0 < size <= 16 * 1024 * 1024 or offset < 0:
                    return None
                stream.seek(8 + header_size + offset)
                data = stream.read(size)
                if len(data) != size:
                    return None
                layers.append(data)
            return layers
    except (OSError, ValueError, KeyError, TypeError, struct.error):
        return None


def extract_archive(sevenzip, installer, work):
    def extract(path, *patterns):
        subprocess.run(
            [sevenzip, "e", "-y", f"-o{work}", *patterns, "--", str(path)],
            stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
            timeout=60, check=False,
        )

    extract(installer, "-ir!app.asar", "-ir!app-64.7z", "-ir!app-x64.7z")
    archive = work / "app.asar"
    for package in (work / "app-64.7z", work / "app-x64.7z"):
        if not archive.is_file() and package.is_file():
            extract(package, "-ir!app.asar")
    return archive


def download_layers():
    sevenzip = shutil.which("7z") or shutil.which("7zz")
    if not sevenzip:
        return None
    store.mkdir(parents=True, exist_ok=True)
    attempt = store / "installer-attempt"
    if attempt.exists() and time.time() - attempt.stat().st_mtime < 3600:
        return None
    attempt.touch()
    for host in ("arz-pc1.react-group.tech", "arz-pc.react-group.tech"):
        try:
            with tempfile.TemporaryDirectory() as temporary:
                work = Path(temporary)
                installer = work / "Arizona Launcher.exe"
                request = urllib.request.Request(
                    f"https://{host}/Arizona%20Launcher.exe", headers={"User-Agent": "Mozilla/5.0"},
                )
                deadline = time.monotonic() + 120
                with urllib.request.urlopen(request, timeout=12) as response, installer.open("wb") as file:
                    while block := response.read(1024 * 1024):
                        file.write(block)
                        if file.tell() > 350 * 1024 * 1024 or time.monotonic() > deadline:
                            raise ValueError("Installer size or download time exceeded")
                layers = archive_layers(extract_archive(sevenzip, installer, work))
                if layers:
                    save_layers(store, "arizona-default", layers)
                    return layers
        except (OSError, ValueError, http.client.HTTPException, subprocess.TimeoutExpired):
            continue
    return None


layers = archive_layers(archive) if archive else None
if layers:
    write_layers(layers)
    sys.exit(0)
default = store / "arizona-default"
if default.is_file() and 0 < default.stat().st_size <= 32 * 1024 * 1024 + 8:
    sys.stdout.buffer.write(default.read_bytes())
    sys.exit(0)
if download and (layers := download_layers()):
    write_layers(layers)
    sys.exit(0)
sys.exit(1)
