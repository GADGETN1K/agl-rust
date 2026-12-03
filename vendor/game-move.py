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


def move(source, target, prefix=False):
    if source.is_symlink() or target.is_symlink() or not source.is_dir():
        raise ValueError("Исходная папка недоступна.")
    source = source.resolve(strict=True)
    target = target.parent.resolve(strict=True) / target.name
    if source == target or source in target.parents or target in source.parents:
        raise ValueError("Выбери другую папку или диск.")
    if target.exists() or target.is_symlink():
        raise ValueError(f"В выбранной папке уже есть {target.name}.")
    check_mounts(source)
    if (source / ".arizona-updating").exists():
        raise ValueError("Сначала заверши обновление сборки.")

    with ExitStack() as stack:
        if prefix:
            lock_prefix(source, stack)
        else:
            lock_game(source / ".arizona-parts", stack, create=True)
        internal_links = []
        total = 0
        for directory, subfolders, filenames in os.walk(source):
            if prefix and ".arizona-updating" in filenames:
                raise ValueError("Сначала заверши обновление сборки.")
            if prefix and ".arizona-parts" in subfolders:
                lock_game(Path(directory) / ".arizona-parts", stack)
            for name in (*subfolders, *filenames):
                path = Path(directory) / name
                info = path.lstat()
                if stat.S_ISLNK(info.st_mode):
                    link = Path(os.readlink(path))
                    if link.is_absolute() and link.is_relative_to(source):
                        if not prefix:
                            raise ValueError(f"В сборке есть абсолютная ссылка на старую папку: {path.name}")
                        internal_links.append((path.relative_to(source), link.relative_to(source)))
                if stat.S_ISREG(info.st_mode):
                    total += info.st_size
        if shutil.disk_usage(target.parent).free < total:
            raise ValueError("На выбранном диске недостаточно места.")

        with tempfile.TemporaryDirectory(prefix=".agl-move-", dir=target.parent) as work:
            copied = Path(work) / "game"

            def ignore(directory, names):
                return {"lock"} if Path(directory).name == ".arizona-parts" and "lock" in names else set()

            shutil.copytree(source, copied, symlinks=True, ignore=ignore)
            for location, destination in internal_links:
                link = copied / location
                link.unlink()
                link.symlink_to(os.path.relpath(copied / destination, link.parent))
            if target.exists() or target.is_symlink():
                raise ValueError("Папка назначения уже существует.")
            copied.rename(target)
            print("copied", flush=True)
            if sys.stdin.readline().strip() != "commit":
                return
            try:
                check_mounts(source)
                shutil.rmtree(source)
            except (OSError, ValueError) as error:
                raise RuntimeError(f"Новый путь сохранён. Старую копию не удалось полностью удалить: {error}") from error


def main():
    try:
        move(Path(sys.argv[1]), Path(sys.argv[2]), len(sys.argv) > 3 and sys.argv[3] == "prefix")
    except (OSError, ValueError, RuntimeError) as error:
        print(error, file=sys.stderr, flush=True)
        sys.exit(1)


if __name__ == "__main__":
    main()
