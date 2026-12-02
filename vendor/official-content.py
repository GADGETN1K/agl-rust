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


kind, project = sys.argv[1:]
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
    base = "https://api-samp.arizona-five.com/launcher/mods/"
    try:
        catalog = fetch(base + project)
    except (OSError, ValueError):
        base = "https://arz-api-samp-reserve.s-amp.com/launcher/mods/"
        catalog = fetch(base + project)
    seen = set()
    covers = {}
    index = 0
    for entry in catalog.get("topOfMonth", []) + catalog.get("mods", []):
        key = entry.get("id")
        title = line(entry.get("title") or entry.get("name"))
        key = str(key or "")
        if not re.fullmatch(r"[a-zA-Z0-9_-]{1,80}", key) or key in seen or not title or entry.get("visible") is False:
            continue
        seen.add(key)
        description = line(entry.get("shortDescription") or entry.get("description"))
        author = line(entry.get("author"))
        print(f"mod\t{key}\t{title}\t{author}\t{description[:240]}", flush=True)
        image = str(entry.get("image") or entry.get("imageUrl") or "").strip()
        if image:
            covers[index] = urljoin(base, image)
        index += 1
    print("catalog-ready", flush=True)
    loaded = 0
    with ThreadPoolExecutor(max_workers=6) as pool:
        jobs = {pool.submit(preview, url, "mods"): index for index, url in covers.items()}
        for job in as_completed(jobs):
            cover = job.result()
            if cover:
                loaded += 1
                print(f"cover\t{jobs[job]}\t{cover}", flush=True)
    print(f"covers-ready\t{len(covers)}\t{loaded}", flush=True)

else:
    sys.exit(1)
