import hashlib
import http.client
import os
import tempfile
import urllib.request
from pathlib import Path
from urllib.parse import quote, urlsplit, urlunsplit

def preview(url, category="news", *, allow_http=False):
    try:
        address = urlsplit(url)
    except ValueError:
        return ""
    if address.scheme not in ("http", "https") or not address.hostname:
        return ""
    url = urlunsplit((
        address.scheme if allow_http else "https",
        address.netloc,
        quote(address.path, safe="/%:@+!$&'(),;=-._~"),
        quote(address.query, safe="=&%+;:/?,-._~"),
        "",
    ))
    limit = (12 if category == "mods" else 3) * 1024 * 1024
    try:
        cache = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache")
        cache = cache / "arizona-linux-launcher" / category
        cache.mkdir(parents=True, exist_ok=True)
        path = cache / hashlib.sha256(url.encode()).hexdigest()
        if path.is_file() and 0 < path.stat().st_size <= limit:
            return str(path)
        request = urllib.request.Request(
            url,
            headers={"User-Agent": "Arizona PC", "Accept": "image/avif,image/webp,image/png,image/jpeg,image/*"},
        )
        with urllib.request.urlopen(request, timeout=6) as response:
            data = response.read(limit + 1)
        is_image = (
            data.startswith((b"\x89PNG\r\n\x1a\n", b"\xff\xd8\xff", b"GIF87a", b"GIF89a"))
            or (data.startswith(b"RIFF") and data[8:12] == b"WEBP")
            or data[4:12] in (b"ftypavif", b"ftypavis")
        )
        if len(data) > limit or not is_image:
            return ""
        with tempfile.NamedTemporaryFile(dir=cache, delete=False) as file:
            temporary = Path(file.name)
            try:
                file.write(data)
                file.close()
                temporary.replace(path)
            finally:
                temporary.unlink(missing_ok=True)
        return str(path)
    except (OSError, ValueError, http.client.HTTPException):
        return ""
