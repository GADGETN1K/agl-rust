"""Copy an installed game to another disk, then wait for the settings commit."""

import fcntl
import os
import shutil
import stat
import sys
import tempfile
from pathlib import Path


def move(source, target):
    if source.is_symlink() or target.is_symlink() or not source.is_dir():
        raise ValueError("Исходная папка сборки недоступна.")
    source = source.resolve(strict=True)
    target = target.parent.resolve(strict=True) / target.name
    if source == target or source in target.parents or target in source.parents:
        raise ValueError("Выбери другую папку или диск.")
    if target.exists() or target.is_symlink():
        raise ValueError("На выбранном диске уже есть такая папка сборки.")
    if (source / ".arizona-updating").exists():
        raise ValueError("Сначала заверши обновление сборки.")

    locks = source / ".arizona-parts"
    if locks.is_symlink():
        raise ValueError("Папка загрузчика является символической ссылкой.")
    locks.mkdir(exist_ok=True)
    fd = os.open(locks / "lock", os.O_CREAT | os.O_RDWR | os.O_NOFOLLOW, 0o600)
    with os.fdopen(fd, "rb") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            raise ValueError("Сборка сейчас обновляется.") from None
        total = 0
        for directory, subfolders, filenames in os.walk(source):
            for name in (*subfolders, *filenames):
                path = Path(directory) / name
                info = path.lstat()
                if stat.S_ISLNK(info.st_mode):
                    link = Path(os.readlink(path))
                    if link.is_absolute() and link.is_relative_to(source):
                        raise ValueError(f"В сборке есть абсолютная ссылка на старую папку: {path.name}")
                if stat.S_ISREG(info.st_mode):
                    total += info.st_size
        if shutil.disk_usage(target.parent).free < total:
            raise ValueError("На выбранном диске недостаточно места.")

        with tempfile.TemporaryDirectory(prefix=".agl-move-", dir=target.parent) as work:
            copied = Path(work) / "game"

            def ignore(directory, names):
                return {"lock"} if Path(directory) == locks and "lock" in names else set()

            shutil.copytree(source, copied, symlinks=True, ignore=ignore)
            if target.exists() or target.is_symlink():
                raise ValueError("Папка назначения уже существует.")
            copied.rename(target)
            print("copied", flush=True)
            if sys.stdin.readline().strip() != "commit":
                return
            try:
                shutil.rmtree(source)
            except OSError as error:
                raise RuntimeError(f"Сборка перенесена. Старую копию не удалось полностью удалить: {error}") from error


def main():
    try:
        move(Path(sys.argv[1]), Path(sys.argv[2]))
    except (OSError, ValueError, RuntimeError) as error:
        print(error, file=sys.stderr, flush=True)
        sys.exit(1)


if __name__ == "__main__":
    main()
