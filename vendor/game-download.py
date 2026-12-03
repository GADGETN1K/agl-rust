"""Download and verify the official PC file manifests without launching Electron."""

from concurrent.futures import ThreadPoolExecutor, as_completed
import fcntl
import hashlib
import http.client
import json
import os
import re
import shutil
import sys
import tempfile
import threading
import time
import urllib.request
from pathlib import Path
from urllib.parse import quote

CDNS = {
    "arizona": (
        "https://pc.az-ins.com/release",
        "https://arz-pc.react-group.tech/release",
    ),
    "rodina": (
        "https://pc.rod-ins.com/release",
        "https://rod-pc.react-group.tech/release",
    ),
}
BLOCK = 1024 * 1024
EXECUTABLES = {"enb.exe", "gta-sa.exe", "gtasa.exe", "gta_sa.exe"}


def progress(stage, fraction=None):
    value = "" if fraction is None else f"{fraction:.6f}"
    print(f"ARIZONA_PROGRESS\t{stage}\t{value}", flush=True)


def request(url, headers=None, timeout=18):
    return urllib.request.urlopen(
        urllib.request.Request(url, headers={"User-Agent": "Arizona PC", **(headers or {})}),
        timeout=timeout,
    )


def component(name):
    if not isinstance(name, str) or not name or name in (".", "..") or any(
        c in name for c in "/\\:\x00"
    ) or name.startswith(".arizona-"):
        raise ValueError(f"Недопустимый путь в манифесте: {name!r}")
    return name


def files(node, source=(), dest=(), variant=None):
    if isinstance(node, list):
        for item in node:
            yield from files(item, source, dest, variant)
        return
    kind = node.get("type")
    if kind == "delete" or (variant and node.get("variant_tag") and node["variant_tag"] != variant):
        return
    children = node.get("data")
    if kind:
        name = component(node["name"])
        source = (*source, name)
        dest = (*dest, component(node.get("install_as") or name))
        if kind != "dir":
            size = node.get("size")
            digest = str(node.get("hash") or "").lower()
            if type(size) is not int or size < 0 or not re.fullmatch(r"[a-f0-9]{32}", digest):
                raise ValueError(f"Некорректный размер или MD5: {'/'.join(source)}")
            yield source, dest, size, digest, kind
    if children is not None:
        yield from files(children, source, dest, variant)


def load_manifest(mirrors, variant, timeout=18):
    errors = []
    for base in mirrors:
        try:
            with request(f"{base}/game.json", timeout=timeout) as response:
                raw = response.read(32 * BLOCK + 1)
            if len(raw) > 32 * BLOCK:
                raise ValueError("манифест слишком большой")
            entries = list(files(json.loads(raw), variant=variant))
            paths = [dest for _, dest, _, _, _ in entries]
            if (
                len(paths) != len(set(paths))
                or ("data", "gta.dat") not in paths
                or not any((name,) in paths for name in EXECUTABLES)
            ):
                raise ValueError("неполный манифест или повторяющиеся пути")
            return entries, (base, *(mirror for mirror in mirrors if mirror != base))
        except (OSError, http.client.HTTPException, ValueError, TypeError, KeyError, AttributeError) as error:
            errors.append(f"{base}: {error}")
    raise RuntimeError("Не удалось получить game.json. " + "; ".join(errors))


def check(path, size, digest):
    if path.is_symlink() or not path.is_file() or path.stat().st_size != size:
        return False
    with path.open("rb") as file:
        return hashlib.file_digest(file, "md5").hexdigest() == digest


def destination(root, parts):
    path = root
    for part in parts[:-1]:
        path = path / part
        if path.is_symlink():
            raise ValueError(f"Путь проходит через символическую ссылку: {path}")
        path.mkdir(exist_ok=True)
    file = path / parts[-1]
    if file.is_symlink():
        raise ValueError(f"Файл является символической ссылкой: {file}")
    return file


def download(url, temporary, size, digest, report):
    if check(temporary, size, digest):
        return
    start = temporary.stat().st_size if temporary.is_file() else 0
    if start >= size:
        start = 0
    headers = {"Range": f"bytes={start}-"} if start else {}
    with request(url, headers) as response:
        if start and response.status == 206:
            expected = f"bytes {start}-{size - 1}/{size}"
            if response.headers.get("Content-Range") != expected:
                raise OSError("сервер вернул неверный диапазон")
        elif response.status == 200:
            start = 0
        else:
            raise OSError(f"неожиданный HTTP-статус {response.status}")
        received = start
        with temporary.open("ab" if start else "wb") as file:
            while chunk := response.read1(BLOCK):
                if received + len(chunk) > size:
                    raise OSError("файл больше указанного в манифесте")
                file.write(chunk)
                received += len(chunk)
                report(received)
        if received != size:
            raise OSError("неполный файл")
    if not check(temporary, size, digest):
        temporary.unlink()
        raise OSError("контрольная сумма MD5 не совпадает")


def mod_paths(root):
    paths = set()
    for path in (root / ".arizona-mods").glob("mod-*/files.json"):
        for row in json.loads(path.read_text(encoding="utf-8")):
            paths.add(tuple(map(component, row["parts"])))
    return paths


def install(project, root, variant, clean_community=None):
    root.mkdir(parents=True, exist_ok=True)
    staging = root / ".arizona-parts"
    if root.is_symlink() or staging.is_symlink():
        raise ValueError("Папка игры или временных файлов является символической ссылкой")
    staging.mkdir(exist_ok=True)
    lock_fd = os.open(staging / "lock", os.O_CREAT | os.O_RDWR | os.O_NOFOLLOW, 0o600)
    with os.fdopen(lock_fd, "rb") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            raise RuntimeError("Эту сборку уже скачивает другой процесс лаунчера.") from None
        progress("Получение списка игровых файлов")
        entries, mirrors = load_manifest(CDNS[project], variant if project == "arizona" else None)
        pending = []
        if clean_community is not None:
            clean_community(root)
        owned = mod_paths(root)
        progress("Проверка игровых файлов")
        for source, parts, size, digest, kind in entries:
            if parts in owned:
                continue
            target = destination(root, parts)
            if kind == "res" and target.is_file():
                continue
            if not check(target, size, digest):
                pending.append((source, target, size, digest))
        total = sum(size for _, _, size, _ in pending)
        partial_sizes = {}
        for _, _, size, digest in pending:
            partial = staging / digest
            if partial.is_file() and not partial.is_symlink():
                partial_sizes[digest] = min(size, partial.stat().st_size)
        if shutil.disk_usage(root).free < total - sum(partial_sizes.values()):
            raise RuntimeError("Недостаточно места для игровых файлов")
        marker = root / ".arizona-updating"
        if marker.is_symlink():
            raise ValueError("Файл состояния является символической ссылкой")
        marker.touch()
        done = 0
        completed = 0
        last_report = 0.0
        active = {}
        progress_lock = threading.Lock()
        digest_locks = {digest: threading.Lock() for _, _, _, digest in pending}

        def report():
            nonlocal last_report
            now = time.monotonic()
            if now - last_report >= 0.3:
                progress(
                    f"Загрузка игровых файлов · {completed}/{len(pending)}",
                    (done + sum(active.values())) / max(total, 1),
                )
                last_report = now

        def transfer(source, target, size, digest):
            nonlocal done, completed
            temporary = staging / digest

            def received(total_received):
                with progress_lock:
                    active[target] = total_received
                    report()

            with digest_locks[digest]:
                if temporary.is_symlink():
                    raise ValueError("Временный файл является символической ссылкой")
                path = "/".join(quote(part, safe="") for part in source)
                errors = []
                for base in mirrors:
                    try:
                        download(f"{base}/game/{path}", temporary, size, digest, received)
                        temporary.replace(target)
                        break
                    except (OSError, http.client.HTTPException) as error:
                        errors.append(f"{base}: {error}")
                else:
                    raise RuntimeError(f"Не удалось скачать {path}. " + "; ".join(errors))
            with progress_lock:
                active.pop(target, None)
                done += size
                completed += 1
                report()

        with ThreadPoolExecutor(max_workers=6) as pool:
            jobs = [pool.submit(transfer, *item) for item in pending]
            try:
                for job in as_completed(jobs):
                    job.result()
            except Exception:
                for job in jobs:
                    job.cancel()
                raise
        marker.unlink()
        progress("Файлы игры готовы", 1.0)


def update_check_cache(project, root):
    cache = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache")
    key = hashlib.sha256(os.fsencode(root.resolve())).hexdigest()
    return cache / "arizona-linux-launcher" / "update-checks" / f"{project}-{key}.json"


def file_stamp(info):
    return [info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns, info.st_ctime_ns]


def save_update_check(cache, records):
    try:
        cache.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.NamedTemporaryFile(mode="w", encoding="utf-8", dir=cache.parent, delete=False) as file:
            temporary = Path(file.name)
            try:
                json.dump(records, file)
                file.close()
                temporary.replace(cache)
            finally:
                temporary.unlink(missing_ok=True)
    except OSError:
        pass


def update_available(project, root, variant):
    entries, _ = load_manifest(CDNS[project], variant if project == "arizona" else None, timeout=6)
    owned = mod_paths(root)
    cache = update_check_cache(project, root)
    try:
        previous = json.loads(cache.read_text(encoding="utf-8"))
        if not isinstance(previous, dict):
            previous = {}
    except (OSError, ValueError):
        previous = {}
    records = {}
    pending = []
    for _, parts, size, digest, kind in entries:
        if parts in owned:
            continue
        target = root.joinpath(*parts)
        if target.is_symlink() or not target.is_file():
            return True
        if kind == "res":
            continue
        info = target.stat()
        if info.st_size != size:
            return True
        key = "/".join(parts)
        stamp = file_stamp(info)
        cached = previous.get(key)
        if isinstance(cached, list) and cached[1:] == stamp:
            if cached[0] != digest:
                return True
            records[key] = cached
        else:
            pending.append((key, target, size, digest, stamp))
    for key, target, size, digest, stamp in pending:
        if not check(target, size, digest) or file_stamp(target.stat()) != stamp:
            return True
        records[key] = [digest, *stamp]
    if records != previous:
        save_update_check(cache, records)
    return False


if __name__ == "__main__" and sys.argv[1] not in ("mod-install", "mod-remove", "mods", "--clean-update"):
    try:
        if sys.argv[1] == "--check":
            project, directory, variant = sys.argv[2:]
            sys.exit(10 if update_available(project, Path(directory), variant) else 0)
        project, directory, variant = sys.argv[1:]
        install(project, Path(directory), variant)
    except (OSError, ValueError, RuntimeError) as error:
        print(f"ARIZONA_DOWNLOAD_ERROR\t{error}", file=sys.stderr, flush=True)
        sys.exit(1)
