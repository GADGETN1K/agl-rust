"""Install or remove a mod using the helpers in game-download.py."""

import stat
import zipfile

ARZMARKET_ID = "community-arzmarket"
ARZMARKET_ARCHIVE = "https://raw.githubusercontent.com/FREYM1337/forumnick/main/ArzMarketInstaller/cache.zip"

MOD_API = (
    "https://api-samp.arizona-five.com/launcher/mods",
    "https://arz-api-samp-reserve.s-amp.com/launcher/mods",
)
MOD_CDN = {
    "arizona": (
        "https://pc.az-ins.com/resource/mods",
        "https://arz-pc.react-group.tech/resource/mods",
    ),
    "rodina": (
        "https://pc.rod-ins.com/resource/mods",
        "https://rod-pc.react-group.tech/resource/mods",
    ),
}


def get_mod_files(project, mod_id, timeout=18):
    for base in MOD_API:
        try:
            with request(f"{base}/{project}/{mod_id}", timeout=timeout) as response:
                data = response.read(8 * BLOCK + 1)
            if len(data) > 8 * BLOCK:
                raise ValueError("манифест слишком большой")
            entries = list(files(json.loads(data)))
            if entries and len({dest for _, dest, _, _, _ in entries}) == len(entries):
                return entries
        except (OSError, ValueError, TypeError, KeyError, AttributeError, http.client.HTTPException):
            continue
    raise RuntimeError("Не удалось получить манифест мода с официальных зеркал.")


def checksum(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "md5").hexdigest()


def restore_mod(root, record):
    rows = json.loads((record / "files.json").read_text(encoding="utf-8"))
    targets = []
    for index, row in enumerate(rows):
        target = destination(root, tuple(map(component, row["parts"])))
        current = checksum(target) if target.is_file() else None
        original = row["original"]
        if current == original:
            continue
        if current not in (None, row["installed"]):
            raise RuntimeError(f"Файл изменён после установки мода: {target.name}")
        backup = record / "backup" / str(index)
        if original is not None and (not backup.is_file() or checksum(backup) != original):
            raise RuntimeError(f"Повреждена резервная копия: {target.name}")
        targets.append((target, backup if original is not None else None))
    for target, backup in targets:
        if backup is None:
            target.unlink(missing_ok=True)
        else:
            temporary = record / "restore"
            shutil.copy2(backup, temporary)
            temporary.replace(target)
    shutil.rmtree(record)


def loader_installed(root, name):
    for directory in (root, *(path for path in root.iterdir()
                              if path.name.casefold() == "scripts" and path.is_dir())):
        for path in directory.iterdir():
            if path.name.casefold() == f"{name}.asi" and path.is_file() and path.stat().st_size > 0:
                return True
    return False


def required_loaders(entries):
    paths = {tuple(part.casefold() for part in destination)
             for _, destination, _, _, _ in entries}
    for loader in ("modloader", "moonloader"):
        binary = f"{loader}.asi"
        if paths & {(binary,), ("scripts", binary)}:
            continue
        if any((len(path) > 1 and path[0] == loader)
               or (len(path) > 2 and path[:2] == ("scripts", loader)) for path in paths):
            yield loader


def check_mod_dependencies(root, entries):
    names = {"modloader": "ModLoader", "moonloader": "MoonLoader"}
    for loader in required_loaders(entries):
        if not loader_installed(root, loader):
            raise RuntimeError(f"Для этого мода нужен {names[loader]}. Сначала установи его для этой сборки.")


def stage_arzmarket(root, staging):
    if not loader_installed(root, "moonloader"):
        raise RuntimeError("Для ArzMarket нужен MoonLoader. Установи его во вкладке «Каталог».")
    # The archive bundles a loader for fresh Windows installs. Use the one
    # already required by ArzMarket and keep its existing Lua runtime.
    loader_binaries = {("moonloader.asi",), ("scripts", "moonloader.asi")}
    loader_files = loader_binaries.copy()
    for manifest in (root / ".arizona-mods").glob("mod-*/files.json"):
        rows = json.loads(manifest.read_text(encoding="utf-8"))
        installed = {
            tuple(component(part).casefold() for part in row["parts"])
            for row in rows
        }
        if installed & loader_binaries:
            loader_files.update(installed)
    for directory, prefix in ((root, ()), *((path, ("scripts",)) for path in root.iterdir()
                                            if path.name.casefold() == "scripts" and path.is_dir())):
        if any(path.name.casefold() == "lua51.dll" and path.is_file() and path.stat().st_size > 0
               for path in directory.iterdir()):
            loader_files.add((*prefix, "lua51.dll"))

    archive = staging / "arzmarket.zip"
    with request(ARZMARKET_ARCHIVE) as response, archive.open("wb") as file:
        while chunk := response.read(BLOCK):
            if file.tell() + len(chunk) > 128 * BLOCK:
                raise ValueError("Архив ArzMarket слишком большой.")
            file.write(chunk)
    try:
        with zipfile.ZipFile(archive) as package:
            members = package.infolist()
            if len(members) > 4096 or sum(item.file_size for item in members) > 256 * BLOCK:
                raise ValueError("Распакованный архив ArzMarket слишком большой.")
            entries = []
            seen = set()
            for item in members:
                if item.orig_filename != item.filename:
                    raise ValueError("Недопустимый путь в архиве ArzMarket.")
                parts = tuple(map(component, item.filename.removesuffix("/").split("/")))
                mode = stat.S_IFMT(item.external_attr >> 16)
                if item.is_dir() and mode in (0, stat.S_IFDIR):
                    continue
                key = tuple(part.casefold() for part in parts)
                if mode not in (0, stat.S_IFREG) or key in seen:
                    raise ValueError("Архив ArzMarket содержит ссылку или повторяющийся путь.")
                seen.add(key)
                if key in loader_files:
                    continue
                target = staging / str(len(entries))
                with package.open(item) as source, target.open("wb") as file:
                    shutil.copyfileobj(source, file, BLOCK)
                entries.append((parts, parts, item.file_size, checksum(target), "file"))
            if not any(len(path) > 1 and path[0] == "moonloader" and path[-1].endswith(".lua")
                       for path in seen - loader_files):
                raise ValueError("В архиве отсутствует скрипт ArzMarket для MoonLoader.")
            return entries
    except (zipfile.BadZipFile, NotImplementedError) as error:
        raise ValueError("Не удалось распаковать архив ArzMarket.") from error
    finally:
        archive.unlink(missing_ok=True)


def download_mod_files(project, mod_id, entries, staging):
    total = len(entries)
    mirrors = list(MOD_CDN[project])
    mirror_lock = threading.Lock()
    previous_stages = [
        directory for directory in staging.parent.glob("pending-*")
        if directory != staging and directory.is_dir() and not directory.is_symlink()
    ]

    def transfer(index, source, size, digest):
        path = "/".join(quote(part, safe="") for part in source)
        temporary = staging / str(index)
        for directory in previous_stages:
            candidate = directory / temporary.name
            if not candidate.is_symlink() and check(candidate, size, digest):
                shutil.copyfile(candidate, temporary)
                return

        last_error = None
        with mirror_lock:
            candidates = mirrors.copy()
        for base in candidates:
            try:
                download(f"{base}/{mod_id}/{path}", temporary, size, digest, lambda _: None)
            except (OSError, http.client.HTTPException) as error:
                last_error = error
                continue
            with mirror_lock:
                mirrors.remove(base)
                mirrors.insert(0, base)
            return
        raise RuntimeError(f"Не удалось скачать файл мода {path}: {last_error}") from last_error

    print(f"MOD_STATUS\tСкачиваю файлы мода · 0/{total}", flush=True)
    with ThreadPoolExecutor(max_workers=6) as pool:
        jobs = [
            pool.submit(transfer, index, source, size, digest)
            for index, (source, _, size, digest, _) in enumerate(entries)
        ]
        last_report = time.monotonic()
        try:
            for completed, job in enumerate(as_completed(jobs), start=1):
                job.result()
                now = time.monotonic()
                if completed == total or now - last_report >= 0.25:
                    print(f"MOD_STATUS\tСкачиваю файлы мода · {completed}/{total}", flush=True)
                    last_report = now
        finally:
            for job in jobs:
                job.cancel()


def install_mod(project, root, mod_id, record):
    from tempfile import TemporaryDirectory

    unofficial = mod_id == ARZMARKET_ID
    owned = mod_paths(root)
    with TemporaryDirectory(prefix="pending-", dir=record.parent) as work:
        staging = Path(work)
        entries = stage_arzmarket(root, staging) if unofficial else get_mod_files(project, mod_id)
        print("MOD_STATUS\tПроверяю зависимости…", flush=True)
        check_mod_dependencies(root, entries)
        backup = staging / "backup"
        backup.mkdir()
        rows = []
        targets = []
        for index, (_, parts, _, digest, _) in enumerate(entries):
            if parts in owned:
                raise RuntimeError(f"Файл уже используется другим модом: {'/'.join(parts)}")
            target = destination(root, parts)
            if target.exists() and not target.is_file():
                raise RuntimeError(f"Мод пытается заменить каталог: {target.name}")
            original = None
            if target.is_file():
                shutil.copy2(target, backup / str(index))
                original = checksum(backup / str(index))
            rows.append({"parts": parts, "original": original, "installed": digest})
            targets.append(target)
        if not unofficial:
            download_mod_files(project, mod_id, entries, staging)
        print("MOD_STATUS\tПрименяю файлы мода…", flush=True)
        (staging / "files.json").write_text(json.dumps(rows), encoding="utf-8")
        staging.replace(record)
        try:
            for index, target in enumerate(targets):
                (record / str(index)).replace(target)
        except OSError:
            restore_mod(root, record)
            raise


def clean_community_mods(root):
    state = root / ".arizona-mods"
    if state.is_symlink():
        raise ValueError("Каталог состояния модов является символической ссылкой.")
    for record in sorted(state.glob("mod-community-*")):
        if record.is_symlink():
            raise ValueError("Запись мода является символической ссылкой.")
        if record.is_dir():
            progress("Автоочистка неофициальных модов")
            restore_mod(root, record)


def change_mod(action, project, root, mod_id):
    if project not in MOD_CDN or not re.fullmatch(r"[a-zA-Z0-9_-]{1,80}", mod_id):
        raise ValueError("Некорректный идентификатор мода")
    if mod_id == ARZMARKET_ID and project != "arizona":
        raise ValueError("ArzMarket доступен только для Arizona PC.")
    if not root.is_dir() or root.is_symlink():
        raise ValueError("Сборка ещё не готова")
    locks = root / ".arizona-parts"
    state = root / ".arizona-mods"
    for folder in (locks, state):
        if folder.is_symlink():
            raise ValueError("Каталог состояния является символической ссылкой")
        folder.mkdir(exist_ok=True)
    fd = os.open(locks / "lock", os.O_CREAT | os.O_RDWR | os.O_NOFOLLOW, 0o600)
    with os.fdopen(fd, "rb") as lock:
        deadline = time.monotonic() + 30
        waiting = False
        while True:
            try:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                break
            except BlockingIOError:
                if time.monotonic() >= deadline:
                    raise RuntimeError(
                        "Файлы игры заняты обновлением, переносом или операцией с другим модом."
                    ) from None
                if not waiting:
                    print("MOD_STATUS\tЖду освобождения файлов игры…", flush=True)
                    waiting = True
                time.sleep(0.25)
        if (root / ".arizona-updating").exists():
            raise RuntimeError("Обновление игры не завершено. Продолжи его из главного окна.")
        record = state / ("mod-" + mod_id)
        if record.is_symlink():
            raise ValueError("Запись мода является символической ссылкой")
        if action == "mod-install":
            if mod_id == ARZMARKET_ID and os.environ.get("AGL_AUTO_CLEANUP") == "1":
                raise RuntimeError("Отключи «Автоочистку» в разделе «Параметры Arizona».")
            if record.exists():
                raise RuntimeError("Этот мод уже установлен через лаунчер.")
            print("MOD_STATUS\tПолучаю список файлов мода…", flush=True)
            install_mod(project, root, mod_id, record)
        elif record.is_dir():
            print("MOD_STATUS\tВосстанавливаю файлы игры…", flush=True)
            restore_mod(root, record)


if __name__ == "__main__" and sys.argv[1] in ("mod-install", "mod-remove", "--clean-update"):
    action, project, directory, option = sys.argv[1:]
    try:
        if action == "--clean-update":
            install(project, Path(directory), option, clean_community_mods)
        else:
            change_mod(action, project, Path(directory), option)
    except (OSError, ValueError, RuntimeError, http.client.HTTPException) as error:
        prefix = "ARIZONA_DOWNLOAD_ERROR\t" if action == "--clean-update" else ""
        if action == "--clean-update":
            print(f"{prefix}{error}", file=sys.stderr, flush=True)
        else:
            print("MOD_ERROR\t" + " ".join(str(error).splitlines()), flush=True)
        sys.exit(1)
