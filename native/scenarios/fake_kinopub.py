#!/usr/bin/env python3
"""A fake KinoPub API for running KPuppy Native test builds on a computer
without an account: the requests the app makes (native/src/kinopub.rs),
answered from the test posters (native/testdata) with made-up titles,
quality, ratings and episodes.

    python3 scenarios/fake_kinopub.py --port 8765 &
    KPUPPY_API_BASE=http://127.0.0.1:8765 \\
        cargo run --release --features test-channel -- --windowed --size 1920x1080

Sign-in: the device code is approved by itself after --approve-after
seconds (default 3). Switches for tests, by GET request:

    /__offline?on=1   every API request fails (connection closed) until ?on=0
    /__logout         the server forgets the session: the next request is 401
    /__delay?ms=300   adds a delay to every API answer

Only KPUPPY_API_BASE in test builds points the app here; release builds
always use KinoPub.
"""

import argparse
import json
import os
import random
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlparse

HERE = os.path.dirname(os.path.abspath(__file__))
TESTDATA = os.path.join(HERE, "..", "testdata")

GENRES = [
    (1, "Боевик", "movie"), (2, "Драма", "movie"), (3, "Комедия", "movie"), (4, "Фантастика", "movie"),
    (5, "Ужасы", "movie"), (6, "Триллер", "movie"), (7, "Приключения", "movie"), (8, "Детектив", "movie"),
    (20, "Рок", "music"), (21, "Джаз", "music"), (30, "История", "docu"), (31, "Природа", "docu"),
    (40, "Реалити", "tvshow"), (41, "Ток-шоу", "tvshow"),
]
COUNTRIES = [(1, "США"), (2, "Великобритания"), (3, "Франция"), (4, "Италия"), (5, "Япония"), (6, "Германия")]
TYPES = {"movie": 600, "serial": 300, "concert": 90, "3D": 40, "documovie": 150, "docuserial": 80, "tvshow": 70}


def load_films():
    films = []
    with open(os.path.join(TESTDATA, "catalog.tsv"), encoding="utf-8") as f:
        for line in f:
            if line.startswith("#") or not line.strip():
                continue
            poster, year, title = line.rstrip("\n").split("\t")[:3]
            films.append((poster, int(year), title))
    return films


class Catalog:
    """Every made-up title by type, the same on every run."""

    def __init__(self, base):
        films = load_films()
        self.items = {}
        self.by_type = {}
        rng = random.Random(20261221)
        next_id = 1000
        for kind, count in TYPES.items():
            ids = []
            for i in range(count):
                poster, year, title = films[(i * 7 + len(ids) * 3 + len(kind)) % len(films)]
                year = max(1950, min(2026, year + rng.randint(0, 66)))
                quality = rng.choice([2160, 2160, 1080, 1080, 1080, 720, 480])
                long_title = i % 9 == 4
                local = "{} — расширенная режиссёрская версия с дополнительными сценами".format(title) if long_title else title
                item = {
                    "id": next_id,
                    "title": "{} / {}".format(local, poster.replace("-", " ").title()),
                    "type": kind,
                    "year": year,
                    "posters": {"small": "", "medium": "{}/posters/{}.jpg".format(base, poster), "big": ""},
                    "imdb_rating": 0 if rng.random() < 0.1 else round(rng.uniform(4.5, 9.0), 1),
                    "kinopoisk_rating": 0 if rng.random() < 0.1 else round(rng.uniform(4.5, 9.0), 1),
                    "rating_percentage": rng.randint(20, 99),
                    "quality": quality,
                    "genres": [{"id": g[0]} for g in rng.sample([g for g in GENRES if g[2] in ("movie", "music", "docu", "tvshow")], 2)],
                    "countries": [{"id": rng.choice(COUNTRIES)[0]}],
                    "finished": rng.random() < 0.5,
                    "created_at": 1766000000 - i * 3600,
                    "views": rng.randint(0, 100000),
                }
                self.items[next_id] = item
                ids.append(next_id)
                next_id += 1
            self.by_type[kind] = ids

    def query(self, params):
        kind = params.get("type", ["movie"])[0]
        ids = list(self.by_type.get(kind, []))
        items = [self.items[i] for i in ids]
        if "genre" in params:
            g = int(params["genre"][0])
            items = [i for i in items if any(x["id"] == g for x in i["genres"])]
        if "country" in params:
            c = int(params["country"][0])
            items = [i for i in items if any(x["id"] == c for x in i["countries"])]
        if "year" in params:
            items = [i for i in items if i["year"] == int(params["year"][0])]
        if params.get("quality", [""])[0] == "4k":
            items = [i for i in items if i["quality"] >= 2160]
        if params.get("finished", [""])[0] == "1":
            items = [i for i in items if i["finished"]]
        for key, value in params.items():
            if not key.startswith("conditions"):
                continue
            for cond in value:
                field, _, limit = cond.partition(">=")
                if field == "kinopoisk_rating":
                    items = [i for i in items if i["kinopoisk_rating"] >= float(limit)]
                elif field == "imdb_rating":
                    items = [i for i in items if i["imdb_rating"] >= float(limit)]
                elif field == "created":
                    pass
        sort = params.get("sort", ["created-"])[0]
        keys = {
            "created-": lambda i: -i["created_at"],
            "rating-": lambda i: -i["kinopoisk_rating"],
            "views-": lambda i: -i["views"],
            "watchers-": lambda i: -i["views"],
            "year-": lambda i: -i["year"],
            "title": lambda i: i["title"],
        }
        items.sort(key=keys.get(sort, keys["created-"]))
        return items


def page(items, params):
    """Pages count from 1, and page 0 is page 1, as KinoPub's appear to:
    the web app asks home rows for page 0 and then page 1, and drops the
    repeated cards."""
    perpage = int(params.get("perpage", ["20"])[0])
    number = max(1, int(params.get("page", ["1"])[0]))
    start = (number - 1) * perpage
    total_pages = max(1, (len(items) + perpage - 1) // perpage)
    return {
        "status": 200,
        "items": items[start:start + perpage],
        "pagination": {"total": total_pages, "current": number, "perpage": perpage, "total_items": len(items)},
    }


class State:
    def __init__(self, args):
        self.args = args
        self.offline = False
        self.delay = 0.0
        self.tokens = set()
        self.refresh = set()
        self.codes = {}
        self.lock = threading.Lock()


def make_handler(state, catalog):
    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, fmt, *a):
            if state.args.verbose:
                super().log_message(fmt, *a)

        def send_json(self, status, body):
            data = json.dumps(body, ensure_ascii=False).encode("utf-8")
            self.send_response(status)
            self.send_header("Content-Type", "application/json; charset=utf-8")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def form(self):
            length = int(self.headers.get("Content-Length") or 0)
            body = self.rfile.read(length).decode("utf-8") if length else ""
            if self.headers.get("Content-Type", "").startswith("application/json"):
                return {}
            return {k: v[0] for k, v in parse_qs(body).items()}

        def authorised(self):
            auth = self.headers.get("Authorization", "")
            return auth.startswith("Bearer ") and auth[7:] in state.tokens

        def new_tokens(self):
            access = "access-{}".format(random.getrandbits(48))
            refresh = "refresh-{}".format(random.getrandbits(48))
            state.tokens.add(access)
            state.refresh.add(refresh)
            return {"access_token": access, "refresh_token": refresh, "expires_in": state.args.token_life}

        def switch(self, url):
            q = parse_qs(url.query)
            if url.path == "/__offline":
                state.offline = q.get("on", ["1"])[0] == "1"
            elif url.path == "/__logout":
                state.tokens.clear()
                state.refresh.clear()
            elif url.path == "/__delay":
                state.delay = int(q.get("ms", ["0"])[0]) / 1000
            self.send_json(200, {"offline": state.offline, "delay_ms": int(state.delay * 1000)})

        def maybe_fail(self):
            if state.offline:
                self.close_connection = True
                self.connection.close()
                return True
            if state.delay:
                time.sleep(state.delay)
            return False

        def do_POST(self):
            url = urlparse(self.path)
            if self.maybe_fail():
                return
            form = self.form()
            with state.lock:
                if url.path == "/oauth2/device" and form.get("grant_type") == "device_code":
                    code = "dev-{}".format(random.getrandbits(32))
                    state.codes[code] = time.time()
                    return self.send_json(200, {
                        "code": code, "user_code": "".join(random.choice("ABCDEFGHJKLMNPQRSTUVWXYZ23456789") for _ in range(6)),
                        "verification_uri": "https://kino.pub/device", "expires_in": state.args.code_life, "interval": 1,
                    })
                if url.path == "/oauth2/device" and form.get("grant_type") == "device_token":
                    asked = state.codes.get(form.get("code", ""))
                    if asked is None:
                        return self.send_json(400, {"error": "expired_token"})
                    if time.time() - asked < state.args.approve_after:
                        return self.send_json(400, {"error": "authorization_pending"})
                    del state.codes[form["code"]]
                    return self.send_json(200, self.new_tokens())
                if url.path == "/oauth2/token":
                    if form.get("refresh_token") in state.refresh:
                        state.refresh.discard(form["refresh_token"])
                        return self.send_json(200, self.new_tokens())
                    return self.send_json(400, {"error": "invalid_grant"})
                if url.path == "/v1/device/notify":
                    if not self.authorised():
                        return self.send_json(401, {"error": "unauthorized"})
                    return self.send_json(200, {"status": 200})
            self.send_json(404, {"error": "not found"})

        def do_GET(self):
            url = urlparse(self.path)
            if url.path.startswith("/__"):
                return self.switch(url)
            if url.path.startswith("/posters/"):
                name = os.path.basename(url.path)
                path = os.path.join(TESTDATA, "posters", name)
                if not os.path.isfile(path):
                    return self.send_json(404, {"error": "no poster"})
                with open(path, "rb") as f:
                    data = f.read()
                self.send_response(200)
                self.send_header("Content-Type", "image/jpeg")
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)
                return
            if self.maybe_fail():
                return
            if not self.authorised():
                return self.send_json(401, {"error": "unauthorized"})
            q = parse_qs(url.query)
            if url.path == "/v1/items":
                return self.send_json(200, page(catalog.query(q), q))
            if url.path == "/v1/items/fresh":
                items = catalog.query({"type": q.get("type", ["movie"]), "sort": ["created-"]})[5:]
                return self.send_json(200, page(items, q))
            if url.path.startswith("/v1/items/"):
                item = catalog.items.get(int(url.path.rsplit("/", 1)[1] or 0))
                if not item:
                    return self.send_json(404, {"error": "no item"})
                return self.send_json(200, {"item": item})
            if url.path == "/v1/watching/movies":
                items = [dict(catalog.items[i], quality=0, imdb_rating=0, kinopoisk_rating=0, rating_percentage=0)
                         for i in catalog.by_type["movie"][3:9]]
                return self.send_json(200, {"items": items})
            if url.path == "/v1/watching/serials":
                items = []
                for n, i in enumerate(catalog.by_type["serial"][2:8]):
                    total = 8 + n * 3
                    items.append(dict(catalog.items[i], total=total, watched=total - n - 1, new=n % 3))
                return self.send_json(200, {"items": items})
            if url.path == "/v1/genres":
                return self.send_json(200, {"items": [{"id": g[0], "title": g[1], "type": g[2]} for g in GENRES]})
            if url.path == "/v1/countries":
                return self.send_json(200, {"items": [{"id": c[0], "title": c[1]} for c in COUNTRIES]})
            if url.path == "/v1/user":
                return self.send_json(200, {"user": {
                    "username": "tester", "avatar": "",
                    "subscription": {"active": True, "end_time": 1798761600, "days": 123},
                }})
            self.send_json(404, {"error": "not found"})

    return Handler


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--port", type=int, default=8765)
    p.add_argument("--host", default="127.0.0.1")
    p.add_argument("--approve-after", type=float, default=3.0, help="seconds before the sign-in code is approved")
    p.add_argument("--code-life", type=int, default=300, help="seconds a sign-in code lives")
    p.add_argument("--token-life", type=int, default=3600, help="seconds an access token lives")
    p.add_argument("--verbose", action="store_true")
    args = p.parse_args()
    base = "http://{}:{}".format(args.host, args.port)
    state = State(args)
    server = ThreadingHTTPServer((args.host, args.port), make_handler(state, Catalog(base)))
    print("fake KinoPub at {}".format(base), flush=True)
    server.serve_forever()


if __name__ == "__main__":
    main()
