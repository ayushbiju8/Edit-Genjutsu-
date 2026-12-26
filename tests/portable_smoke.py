"""Verify a built portable Linux bundle, without Cargo on PATH.

Usage: python3 tests/portable_smoke.py dist/edit-genjutsu-...tar.gz
"""
import json, os, pathlib, shutil, subprocess, sys, tempfile, time, urllib.request
archive=pathlib.Path(sys.argv[1]).resolve()
PORT=os.environ.get("EG_TEST_PORT","17889")
BASE=f"http://127.0.0.1:{PORT}"
with tempfile.TemporaryDirectory(prefix="eg-portable-") as tmp:
    root=pathlib.Path(tmp)
    subprocess.run(["tar","-xzf",str(archive),"-C",str(root)],check=True)
    bundle=next(p for p in root.iterdir() if p.is_dir())
    binary=bundle/"edit-genjutsu"
    assert binary.is_file() and os.access(binary,os.X_OK)
    data=root/"data";env=dict(os.environ,PATH="/usr/bin:/bin",EG_DATA=str(data),EG_PORT=PORT,EG_OPEN_BROWSER="0")
    assert shutil.which("cargo",path=env["PATH"]) is None
    started=time.monotonic()
    app=subprocess.Popen([str(bundle/"run.sh")],cwd=bundle,env=env,stdout=subprocess.DEVNULL)
    try:
        token=""
        for _ in range(100):
            try:token=json.load(urllib.request.urlopen(BASE+"/api/session",timeout=1))["token"];break
            except OSError:time.sleep(.05)
        assert token
        startup=time.monotonic()-started
        document=urllib.request.urlopen(BASE).read().decode()
        assert "Edit Genjutsu" in document and "canvas" in document
        body={"brief":"Portable package. Local editing. Ready to launch.","provider":"local","duration":5}
        req=urllib.request.Request(BASE+"/api/generate",json.dumps(body).encode(),{"Content-Type":"application/json","X-EG-Token":token})
        assert json.load(urllib.request.urlopen(req))["started"]
        for _ in range(200):
            s=json.load(urllib.request.urlopen(BASE+"/api/state"))
            if not s["running"]:break
            time.sleep(.1)
        assert not s["running"] and len(s["project"]["clips"])>=12
        assert not any(e["phase"]=="failed" for e in s["events"]),s["events"][-1]
        print(json.dumps({"status":"PASS","startup_seconds":round(startup,3),"binary_bytes":binary.stat().st_size,"archive_bytes":archive.stat().st_size,"clips":len(s["project"]["clips"]),"cargo_on_path":False}))
    finally:
        app.terminate();app.wait(timeout=10)
