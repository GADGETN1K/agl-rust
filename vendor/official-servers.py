"""Read server addresses, capacity and online counts from Arizona's public API."""

from concurrent.futures import ThreadPoolExecutor, as_completed
import json
import re
import sys
import urllib.request
from urllib.parse import urljoin

PROJECTS = {
    "arizona": ("arizona", "arizonaMobile", "vc"),
    "rodina": ("rodina", "rodinaMobile"),
}


def count(value):
    if type(value) is int and value >= 0:
        return value
    if isinstance(value, str) and value.isascii() and value.isdecimal():
        return int(value)
    return None


def server_badges(project, server):
    badges = []
    donate = count(server.get("donateMultiplier"))
    experience = count(server.get("experienceMultiplier"))
    if donate is not None and donate > (3 if project == "arizona" else 2):
        badges.append(f"×{donate} донат")
    if experience is not None and experience > 2:
        badges.append(f"×{experience} опыт")
    if not badges:
        if server.get("new"):
            badges.append("Новый")
        if server.get("recomend"):
            badges.append("ТОП")
    return " · ".join(badges)


request = urllib.request.Request(
    "https://api.arizona-five.com/launcher/servers",
    headers={"User-Agent": "Arizona PC"},
)
with urllib.request.urlopen(request, timeout=5) as response:
    payload = response.read(2 * 1024 * 1024 + 1)
if len(payload) > 2 * 1024 * 1024:
    sys.exit(1)
data = json.loads(payload)
icons = {}
for project, groups in PROJECTS.items():
    servers = data.get(project)
    if not isinstance(servers, list):
        continue
    online = []
    queued = []
    for group in groups:
        for server in data.get(group) or []:
            players = count(server.get("online"))
            if players is not None:
                online.append(players)
                queued.append(count(server.get("queue")) or 0)
    if online:
        print(f"{project}\ttotal\t{sum(online)}\t{sum(queued)}")
    for server in servers:
        name = " ".join(str(server.get("name") or "").split())
        host = str(server.get("ip") or "")
        port = count(server.get("port"))
        if not name or not re.fullmatch(r"[a-zA-Z0-9.-]+", host) or not port or port > 65535:
            continue
        players = count(server.get("online"))
        capacity = count(server.get("maxplayers"))
        queue = count(server.get("queue")) or 0
        if capacity == 0:
            status = "Выключен"
        elif capacity is None:
            status = "Нет данных"
        elif players is None:
            status = "Включён · онлайн неизвестен"
        else:
            waiting = f" (+{queue})" if queue else ""
            status = f"{players}/{capacity}{waiting} · Включён"
        address = f"{host}:{port}"
        badges = server_badges(project, server)
        print(f"{project}\tserver\t{name} · {status}\t{address}\t{badges}")
        icon = server.get("icon")
        if isinstance(icon, str) and icon.strip():
            icons[(project, address)] = urljoin(request.full_url, icon.strip())

print("feed-ready", flush=True)
with ThreadPoolExecutor(max_workers=8) as pool:
    jobs = {pool.submit(preview, url, "server-icons"): key for key, url in icons.items()}
    for job in as_completed(jobs):
        path = job.result()
        if path:
            project, address = jobs[job]
            print(f"{project}\ticon\t{address}\t{path}", flush=True)
