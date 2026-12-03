"""Read the public project news and modification catalog used by Arizona."""
from concurrent.futures import ThreadPoolExecutor, as_completed
import json
import re
import sys
import urllib.request
from urllib.parse import urljoin, urlsplit


def fetch(url):
    request = urllib.request.Request(url, headers={"User-Agent": "Arizona PC"})
    with urllib.request.urlopen(request, timeout=6) as response:
        payload = response.read(4 * 1024 * 1024 + 1)
    if len(payload) > 4 * 1024 * 1024:
        raise ValueError("response too large")
    return json.loads(payload)



def line(value):
    return " ".join(str(value or "").split())


kind, project = sys.argv[1:3]
if project not in ("arizona", "rodina"):
    sys.exit(1)
if kind == "news":
    try:
        projects = fetch("https://api.arizona-five.com/launcher/projects")
        news = next(item for item in projects if item.get("gameId") == project)["news"]
    except (OSError, ValueError, StopIteration, KeyError, TypeError):
        news = []
    if not news and project == "arizona":
        news = [
            {
                "title": "Winter Crown",
                "url": "https://chatwoot.arizona-rp.com/hc/arizona-rp/articles/1796111324-wintercrown_-82be6aa7",
                "imageUrl": "https://chatwoot.arizona-rp.com/rails/active_storage/blobs/redirect/eyJfcmFpbHMiOnsibWVzc2FnZSI6IkJBaHBBLzF0QVE9PSIsImV4cCI6bnVsbCwicHVyIjoiYmxvYl9pZCJ9fQ%3D%3D--d5272aa8952073175b6f9c69ed25b84df58bfe7c/image.png",
            },
            {
                "title": "Эпицентр зла",
                "url": "https://chatwoot.arizona-rp.com/hc/arizona-rp/articles/1793490817-halloween_2026",
                "imageUrl": "https://chatwoot.arizona-rp.com/rails/active_storage/blobs/redirect/eyJfcmFpbHMiOnsibWVzc2FnZSI6IkJBaHBBMzFuQVE9PSIsImV4cCI6bnVsbCwicHVyIjoiYmxvYl9pZCJ9fQ%3D%3D--80434a72cb9e83ed2ab71e952adcbf967efafcd4/image.png",
            },
        ]
    count = 0
    for entry in news:
        title, url = line(entry.get("title")), line(entry.get("url"))
        if title and urlsplit(url).scheme == "https" and urlsplit(url).netloc:
            cover = preview(line(entry.get("imageUrl")))
            print(f"{title}\t{url}\t{cover}")
            count += 1
            if count == 2:
                break
elif kind == "mods":
    cache = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache") / "arizona-linux-launcher"
    catalog_path = cache / f"mods-catalog-{project}.json"
    catalog = None
    cached = False
    for endpoint in MOD_API:
        base = endpoint + "/"
        try:
            candidate = fetch(base + project)
            if isinstance(candidate, dict) and isinstance(candidate.get("mods"), list):
                catalog = candidate
                break
        except (OSError, ValueError, http.client.HTTPException):
            continue
    if catalog is None:
        base = MOD_API[0] + "/"
        try:
            catalog = json.loads(catalog_path.read_text(encoding="utf-8"))
            if not isinstance(catalog, dict) or not isinstance(catalog.get("mods"), list):
                sys.exit(1)
        except (OSError, ValueError):
            sys.exit(1)
        cached = True
    else:
        try:
            cache.mkdir(parents=True, exist_ok=True)
            with tempfile.NamedTemporaryFile(mode="w", encoding="utf-8", dir=cache, delete=False) as file:
                temporary = Path(file.name)
                try:
                    json.dump(catalog, file, ensure_ascii=False)
                    file.close()
                    temporary.replace(catalog_path)
                finally:
                    temporary.unlink(missing_ok=True)
        except OSError:
            pass

    entries = catalog.get("topOfMonth", []) + catalog.get("mods", [])
    titles = {str(entry.get("id")): line(entry.get("title") or entry.get("name"))
              for entry in entries}
    cdns = MOD_CDN[project]
    official_hosts = {urlsplit(cdn).hostname for cdn in cdns}

    def cover_for(entry, mod_id):
        urls = []
        http_fallbacks = []
        for field in ("image", "imageUrl", "cover", "coverUrl", "preview", "previewUrl", "thumbnail", "thumbnailUrl", "img"):
            value = entry.get(field)
            if isinstance(value, dict):
                value = value.get("url") or value.get("src")
            if not isinstance(value, str) or not value.strip():
                continue
            value = value.strip()
            try:
                address = urlsplit(urljoin(base, value))
            except ValueError:
                continue
            prefix = "/resource/mods/"
            if address.hostname in official_hosts and address.path.startswith(prefix):
                suffix = address.path[len(prefix):]
                if address.query:
                    suffix += "?" + address.query
                urls.extend(f"{cdn}/{suffix}" for cdn in cdns)
                if address.scheme == "http":
                    http_fallbacks.append(address.geturl())
            elif not urlsplit(value).scheme and not value.startswith(("//", "/")):
                urls.extend(f"{cdn}/{mod_id}/{value}" for cdn in cdns)
                urls.extend(f"{cdn}/{value}" for cdn in cdns)
            urls.append(address.geturl())
        for url in dict.fromkeys(urls):
            if cover := preview(url, "mods"):
                return cover
        for url in dict.fromkeys(http_fallbacks):
            if cover := preview(url, "mods", allow_http=True):
                return cover
        return "" if urls else None

    def dependencies(mod_id, entry):
        declared = entry.get("dependencyModsIds")
        loaders = {
            titles.get(str(dep), "").casefold().replace(" ", "")
            for dep in declared
        } & {"modloader", "moonloader"} if isinstance(declared, list) else set()
        if loaders:
            return ",".join(sorted(loaders))
        try:
            return ",".join(required_loaders(get_mod_files(project, mod_id, timeout=5)))
        except RuntimeError:
            return "unknown"

    seen = set()
    mods = []
    for entry in entries:
        key = str(entry.get("id") or "")
        title = line(entry.get("title") or entry.get("name"))
        if not re.fullmatch(r"[a-zA-Z0-9_-]{1,80}", key) or key in seen or not title or entry.get("visible") is False:
            continue
        seen.add(key)
        description = line(entry.get("shortDescription") or entry.get("description"))
        author = line(entry.get("author"))
        print(f"mod\t{key}\t{title}\t{author}\t{description[:240]}", flush=True)
        mods.append((key, entry))
    print("catalog-cached" if cached else "catalog-ready", flush=True)
    with ThreadPoolExecutor(max_workers=6) as covers, ThreadPoolExecutor(max_workers=6) as checks:
        jobs = {covers.submit(cover_for, entry, key): ("cover", index)
                for index, (key, entry) in enumerate(mods)}
        jobs.update({checks.submit(dependencies, key, entry): ("requires", index)
                     for index, (key, entry) in enumerate(mods)})
        attempted = 0
        available = 0
        for job in as_completed(jobs):
            kind, index = jobs[job]
            result = job.result()
            if kind == "requires" or result:
                print(f"{kind}\t{index}\t{result}", flush=True)
            if kind == "cover":
                attempted += result is not None
                available += bool(result)
    print(f"covers-ready\t{attempted}\t{available}", flush=True)

elif kind == "arzmarket-cover" and project == "arizona":
    for filename in ("maxresdefault.jpg", "hqdefault.jpg"):
        if cover := preview(f"https://i.ytimg.com/vi/ogxDm42Iffg/{filename}", "mods"):
            print(cover)
            break

else:
    sys.exit(1)
