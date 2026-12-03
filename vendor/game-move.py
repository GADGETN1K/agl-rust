"""Copy a game or Wine prefix to another disk, then wait for the settings commit."""

from contextlib import ExitStack
import fcntl
import os
import re
import shutil
import stat
import sys
import tempfile
from pathlib import Path


def lock_prefix(source, stack):
    info = source.stat()
    uid = os.getuid()
    runtime = Path(os.environ.get("XDG_RUNTIME_DIR") or f"/run/user/{uid}")
    name = f"server-{info.st_dev:x}-{info.st_ino:x}"
    for directory in (Path(f"/tmp/.wine-{uid}"), runtime / "wine", runtime / f".wine-{uid}"):
        lockfile = directory / name / "lock"
        try:
            fd = os.open(lockfile, os.O_RDWR | os.O_NOFOLLOW)
        except FileNotFoundError:
            continue
        lock = stack.enter_context(os.fdopen(fd, "rb+"))
        try:
            fcntl.lockf(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            raise ValueError("Закрой игру и другие программы Wine в этом префиксе.") from None


def lock_game(directory, stack, create=False):
    if directory.is_symlink():
        raise ValueError("Папка загрузчика является символической ссылкой.")
    if create:
        directory.mkdir(exist_ok=True)
    try:
        flags = os.O_RDWR | os.O_NOFOLLOW
        fd = os.open(directory / "lock", flags | (os.O_CREAT if create else 0), 0o600)
    except FileNotFoundError:
        return
    lock = stack.enter_context(os.fdopen(fd, "rb+"))
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        raise ValueError("Сборка сейчас обновляется.") from None


def check_mounts(source):
    for line in Path("/proc/self/mountinfo").read_bytes().splitlines():
        # mountinfo escapes whitespace and backslashes as octal byte values.
        mount = re.sub(rb"\\([0-7]{3})", lambda match: bytes([int(match[1], 8)]), line.split()[4])
        if Path(os.fsdecode(mount)).is_relative_to(source):
            raise ValueError("В исходной папке есть точка монтирования. Сначала отключи её.")


def inspect(source, prefix, stack):
    check_mounts(source)
    if prefix:
        lock_prefix(source, stack)
    else:
        lock_game(source / ".arizona-parts", stack, create=True)
    links = []
    total = 0
    for directory, subfolders, filenames in os.walk(source):
        directory = Path(directory)
        if (directory / ".arizona-updating").exists():
            raise ValueError("Сначала заверши обновление сборки.")
        if prefix and ".arizona-parts" in subfolders:
            lock_game(directory / ".arizona-parts", stack)
        for name in (*subfolders, *filenames):
            path = directory / name
            info = path.lstat()
            if stat.S_ISLNK(info.st_mode):
                link = Path(os.readlink(path))
                absolute = Path(os.path.normpath(path.parent / link))
                links.append((path.relative_to(source), absolute, link.is_absolute()))
            if stat.S_ISREG(info.st_mode):
                total += info.st_size
    return total, links


def copy(source, destination, links, staging, copies):
    def ignore(directory, names):
        return {"lock"} if Path(directory).name == ".arizona-parts" and "lock" in names else set()

    shutil.copytree(source, destination, symlinks=True, ignore=ignore)
    for location, target, absolute in links:
        for original, relative, _ in copies:
            if target.is_relative_to(original):
                if absolute or original != source:
                    link = destination / location
                    link.unlink()
                    link.symlink_to(os.path.relpath(staging / relative / target.relative_to(original), link.parent))
                break


def move(source, target, prefix=False, extra_games=()):
    target = target.parent.resolve(strict=True) / target.name
    if target.exists() or target.is_symlink():
        raise ValueError(f"В выбранной папке уже есть {target.name}.")

    inputs = [(source, Path("."), prefix)]
    for game in extra_games:
        if game.name not in ("arizona", "rodina"):
            raise ValueError("Неизвестная папка сборки.")
        inputs.append((game, Path("agl-games") / game.name, False))

    with ExitStack() as stack:
        copies = []
        total = 0
        for original, relative, is_prefix in inputs:
            if original.is_symlink() or not original.is_dir():
                raise ValueError(f"Исходная папка недоступна: {original}")
            original = original.resolve(strict=True)
            if any(original.is_relative_to(path) or path.is_relative_to(original)
                   for path in [target, *(item[0] for item in copies)]):
                raise ValueError("Папки переноса пересекаются. Выбери другую папку или диск.")
            size, links = inspect(original, is_prefix, stack)
            copies.append((original, relative, links))
            total += size
        if shutil.disk_usage(target.parent).free < total:
            raise ValueError("На выбранном диске недостаточно места.")

        with tempfile.TemporaryDirectory(prefix=".agl-move-", dir=target.parent) as work:
            copied = Path(work) / "data"
            for original, relative, links in copies:
                destination = copied / relative
                if relative != Path("."):
                    if destination.parent.is_symlink():
                        raise ValueError("Папка для сборок в префиксе является символической ссылкой.")
                    destination.parent.mkdir(exist_ok=True)
                copy(original, destination, links, copied, copies)
            if target.exists() or target.is_symlink():
                raise ValueError("Папка назначения уже существует.")
            copied.rename(target)
            print("copied", flush=True)
            if sys.stdin.readline().strip() != "commit":
                return
            try:
                for original, _, _ in copies:
                    check_mounts(original)
                for original, _, _ in copies:
                    shutil.rmtree(original)
            except (OSError, ValueError) as error:
                raise RuntimeError(f"Новые пути сохранены. Старые копии не удалось полностью удалить: {error}") from error


def main():
    try:
        move(Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3] == "prefix", map(Path, sys.argv[4:]))
    except (OSError, ValueError, RuntimeError) as error:
        print(error, file=sys.stderr, flush=True)
        sys.exit(1)


if __name__ == "__main__":
    main()
