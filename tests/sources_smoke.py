"""Real source API guards, scoped generation, export credits and persisted
synthetic-source fixture. No external calls by default. Set EG_TEST_WEB_LIVE=1
for an additional bounded real Commons query and optional public-domain import.
The live check is independent of deterministic pass/fail checks.
"""
import json
import os
import pathlib
import subprocess
import tempfile
import time
import urllib.error
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parents[1]
PORT = int(os.environ.get("EG_TEST_PORT", "17928"))
BASE = f"http://127.0.0.1:{PORT}"
BINARY = os.environ.get("EG_TEST_BINARY", str(ROOT / "target/debug/edit-genjutsu"))

with tempfile.TemporaryDirectory(prefix="eg-source-smoke-") as temp:
    root = pathlib.Path(temp)
    media = root / "media"
    media.mkdir()
    for filename, color in [("prior.png", "blue"), ("web.png", "red")]:
        subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i",
                        f"color={color}:s=64x96", "-frames:v", "1", "-threads", "1",
                        str(media / filename)], check=True)
    # Explicit synthetic provenance fixture, not a representation of a real
    # Commons file or actual external download. Handler tests cover import.
    source = {"source_id": "commons:fixture", "title": "Original synthetic test rectangle",
              "author": "Edit Genjutsu fixture", "page": "https://commons.wikimedia.org/wiki/File:Synthetic_fixture.png",
              "license": "CC0", "license_url": "https://creativecommons.org/publicdomain/zero/1.0/"}
    legacy = {"revision": 0, "title": "Test", "duration": 5., "fps": 30,
              "width": 1080, "height": 1920, "brief": "", "clips": [], "assets": [
                  {"id": "prior", "name": "matching topic prior.png", "kind": "image",
                   "url": "/media/prior.png", "duration": 0.},
                  {"id": "web", "name": "web.png", "kind": "image", "url": "/media/web.png",
                   "duration": 0., "source": source}]}
    (root / "project.json").write_text(json.dumps(legacy))
    app = None
    token = ""

    def request(path, data=None, context=None, auth=True, raw=False, content_type="application/json", wait=60):
        headers = {}
        if data is not None:
            if auth:
                headers["X-EG-Token"] = token
            if context:
                headers["X-EG-Project"] = context
            headers["Content-Type"] = content_type
            if isinstance(data, dict):
                data = json.dumps(data).encode()
        with urllib.request.urlopen(urllib.request.Request(BASE+path, data, headers), timeout=wait) as r:
            return r.read() if raw else json.load(r)

    def reject(path, data, statuses, context=None, auth=True):
        try:
            request(path, data, context=context, auth=auth)
            raise AssertionError("unexpected success: " + path)
        except urllib.error.HTTPError as e:
            assert e.code in statuses, (path, e.code, e.read())

    def start():
        global app, token
        app = subprocess.Popen([BINARY], env=dict(os.environ, EG_PORT=str(PORT), EG_DATA=temp),
                               stdout=subprocess.DEVNULL)
        for _ in range(100):
            try:
                token = request("/api/session")["token"]
                return
            except OSError:
                time.sleep(.06)
        raise AssertionError("service unavailable")

    def stop():
        global app
        if app is not None:
            app.terminate()
            app.wait(timeout=10)
            app = None

    try:
        start()
        state = request("/api/state")
        pid, rev = state["project_id"], state["revision"]
        assert state["project"]["assets"][1]["source"] == source
        search_payload = {"query": "synthetic fixture", "project_id": pid, "revision": rev}
        reject("/api/sources/search", search_payload, [403], pid, False)
        reject("/api/sources/search", {**search_payload, "query": ""}, [400], pid)
        reject("/api/sources/search", {**search_payload, "revision": rev+1}, [409], pid)
        reject("/api/sources/import", {"search_id":"fake","ids":["https://example.com/a.png"],
                                      "project_id":pid,"revision":rev}, [400], pid)
        reject("/api/sources/import", {"search_id":"fake","ids":[],"project_id":pid,"revision":rev,
                                      "url":"http://127.0.0.1"}, [400,422], pid)
        base_generation = {"brief":"Matching topic. Visual story. Ending.", "duration":5, "provider":"local"}
        for ids in [[], ["missing"], ["prior"], ["web","web"], ["web"]*4]:
            reject("/api/generate", {**base_generation,"visual_asset_ids":ids}, [400], pid)
        assert request("/api/state")["revision"] == rev
        request("/api/generate", {**base_generation,"visual_asset_ids":["web"]}, pid)
        for _ in range(350):
            state = request("/api/state")
            if not state["running"]:
                break
            time.sleep(.1)
        assert not state["running"]
        assert not any(e["phase"]=="failed" for e in state["events"]), state["events"][-1]
        used = {c["asset_id"] for c in state["project"]["clips"] if c["track"]=="Media" and c["asset_id"]}
        assert used == {"web"}, used
        assert state["project"]["assets"][1]["source"] == source
        print("PASS source API auth, context and arbitrary URL rejection; scoped local generation selected only web fixture")
        # Actual validated streaming encoder path and credits sidecar; use an
        # original synthetic frame rather than downloading anything.
        jpg = root / "frame.jpg"
        subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i","color=red:s=720x1280",
                        "-frames:v","1","-threads","1",str(jpg)],check=True)
        exp = request("/api/export", {"quality":"720p","revision":state["revision"]}, pid)
        frame = jpg.read_bytes()
        for n in range(exp["frames"]):
            request(f"/api/export/{exp['id']}/frame/{n}", frame, pid, content_type="image/jpeg")
        result = request(f"/api/export/{exp['id']}/finish", {}, pid)
        credits_url = result["credits_url"]
        assert result["frames"] == 150 and credits_url.endswith(".credits.txt"), result
        credits = request(credits_url, raw=True).decode()
        assert source["title"] in credits and source["license_url"] in credits and source["author"] in credits
        assert "matching topic prior" not in credits
        stop()
        start()
        assert request("/api/state")["project"]["assets"][1]["source"] == source
        assert request(credits_url, raw=True).decode() == credits
        print("PASS actual 150-frame encode and source credits sidecar persisted across restart")

        if os.environ.get("EG_TEST_WEB_LIVE") == "1":
            try:
                p2 = request("/api/projects", {"label":"Live public-domain lookup"}, pid)["id"]
                s2 = request("/api/state")
                r = request("/api/sources/search", {"query":"NASA Apollo 11 Earth", "project_id":p2,
                                                   "revision":s2["revision"]}, p2)
                candidates = r["candidates"]
                print("LIVE Commons metadata:", len(candidates), "eligible results")
                pd = next((c for c in candidates if c["source"]["license"] in ["Public domain","CC0","CC0 1.0"]), None)
                if pd is None:
                    print("LIVE import skipped: no explicitly public-domain/CC0 candidate")
                else:
                    imp = request("/api/sources/import", {"search_id":r["search_id"],"ids":[pd["id"]],
                                                         "project_id":p2,"revision":s2["revision"]}, p2,wait=90)
                    asset=imp["assets"][0]
                    assert asset["source"] == pd["source"] and asset["kind"]=="image"
                    assert request(asset["url"],raw=True)
                    print("LIVE verified actual public-domain image:", asset["name"], asset["source"]["page"])
            except (OSError, urllib.error.URLError) as ex:
                print("LIVE upstream unavailable or rights recheck failed; deterministic checks unaffected:", ex)
    finally:
        stop()
