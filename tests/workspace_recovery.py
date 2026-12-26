"""Actual workspace lock, interrupted export recovery and conservative cleanup."""
import hashlib,json,os,pathlib,subprocess,tempfile,time,urllib.request,uuid
ROOT=pathlib.Path(__file__).resolve().parents[1]
BIN=os.environ.get("EG_TEST_BINARY",str(ROOT/"target/debug/edit-genjutsu"))
PORT=17892
BASE=f"http://127.0.0.1:{PORT}"
with tempfile.TemporaryDirectory(prefix="eg-workspace-recovery-") as tmp:
    root=pathlib.Path(tmp);data=root/"data";token=""
    def launch(folder,port):
        return subprocess.Popen([BIN],env=dict(os.environ,EG_DATA=str(folder),EG_PORT=str(port)),stdout=subprocess.DEVNULL,stderr=subprocess.PIPE)
    def ready(app):
        for _ in range(100):
            if app.poll() is not None:raise AssertionError(app.stderr.read().decode())
            try:return json.load(urllib.request.urlopen(BASE+"/api/session",timeout=.5))["token"]
            except OSError:time.sleep(.05)
        raise AssertionError("Workspace did not start")
    def req(path,body=None):
        headers={}
        if body is not None:
            headers={"X-EG-Token":token,"Content-Type":"image/jpeg" if isinstance(body,bytes) else "application/json"}
            if not isinstance(body,bytes):body=json.dumps(body).encode()
        return json.load(urllib.request.urlopen(urllib.request.Request(BASE+path,body,headers),timeout=30))
    def edit(command):
        return req("/api/edit",{"revision":req("/api/state")["revision"],"command":command})
    frame=root/"fixture.jpg"
    subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i","color=c=purple:s=720x1280","-frames:v","1","-threads","1",str(frame)],check=True)
    jpeg=frame.read_bytes()
    app=launch(data,PORT)
    try:
        token=ready(app)
        edit({"op":"reset","title":"Recovery fixture","duration":1,"brief":"Synthetic data"})
        edit({"op":"add","clip":{"id":"scene-fixture","track":"Scenes","start":0,"duration":1,"text":"Keep saved project"}})
        saved=req("/api/state")["project"]
        completed=req("/api/export",{"revision":saved["revision"],"quality":"720p"})
        assert completed["frames"]==30
        for i in range(completed["frames"]):req(f"/api/export/{completed['id']}/frame/{i}",jpeg)
        result=req(f"/api/export/{completed['id']}/finish",{})
        movie=data/result["url"].lstrip("/")
        assert movie.is_file() and result["frames"]==30
        original_hash=hashlib.sha256(movie.read_bytes()).hexdigest()
        unfinished=req("/api/export",{"revision":saved["revision"],"quality":"720p"})
        scratch=data/"frames"/unfinished["id"]
        for i in range(12):req(f"/api/export/{unfinished['id']}/frame/{i}",jpeg)
        assert scratch.is_dir()
        # A second service on a different port cannot lock the same EG_DATA
        # or erase live export scratch. Original server remains responsive.
        duplicate=launch(data,17893)
        try:
            _,error=duplicate.communicate(timeout=6)
            assert duplicate.returncode!=0 and b"lock" in error.lower(),(duplicate.returncode,error)
        finally:
            if duplicate.poll() is None:duplicate.kill();duplicate.wait()
        assert scratch.is_dir() and req("/api/session")["token"]==token
        # Bind must happen before recovery, even when the other root differs.
        other=root/"other-data";other_scratch=other/"frames"/uuid.uuid4().hex
        other_scratch.mkdir(parents=True);(other_scratch/"render.mp4").write_bytes(b"preserve busy-port scratch")
        duplicate=launch(other,PORT)
        try:
            _,error=duplicate.communicate(timeout=6)
            assert duplicate.returncode!=0 and b"port" in error.lower(),(duplicate.returncode,error)
        finally:
            if duplicate.poll() is None:duplicate.kill();duplicate.wait()
        assert (other_scratch/"render.mp4").read_bytes()==b"preserve busy-port scratch"
        # Foreign content inside frame storage must not be touched.
        derived=data/"frames"/uuid.uuid4().hex;derived.mkdir();(derived/"render.mp4").write_bytes(b"stale encoder scratch")
        empty=data/"frames"/uuid.uuid4().hex;empty.mkdir()
        unexpected=data/"frames"/uuid.uuid4().hex;unexpected.mkdir()
        (unexpected/"render.mp4").write_bytes(b"preserve entire foreign folder")
        (unexpected/"notes.txt").write_bytes(b"user file")
        foreign=data/"frames"/"foreign-folder";foreign.mkdir();(foreign/"render.mp4").write_bytes(b"not generated")
        outside=root/"outside";outside.mkdir();(outside/"render.mp4").write_bytes(b"outside file")
        symlink_dir=data/"frames"/uuid.uuid4().hex;symlink_dir.symlink_to(outside,target_is_directory=True)
        symlink_file=data/"frames"/uuid.uuid4().hex;symlink_file.mkdir();(symlink_file/"render.mp4").symlink_to(outside/"render.mp4")
        imported=data/"media"/"foreign.dat";imported.write_bytes(b"original user data")
        # Simulate an interrupted process. Kernel releases the workspace lock;
        # the child gets EOF on its input pipe when the parent dies.
        app.kill();app.wait(timeout=10)
        app=launch(data,PORT);token=ready(app)
        assert not scratch.exists() and not derived.exists() and not empty.exists()
        assert (unexpected/"render.mp4").read_bytes()==b"preserve entire foreign folder"
        assert (unexpected/"notes.txt").read_bytes()==b"user file"
        assert (foreign/"render.mp4").read_bytes()==b"not generated"
        assert symlink_dir.is_symlink() and (symlink_file/"render.mp4").is_symlink()
        assert (outside/"render.mp4").read_bytes()==b"outside file"
        assert imported.read_bytes()==b"original user data"
        assert hashlib.sha256(movie.read_bytes()).hexdigest()==original_hash
        assert req("/api/state")["project"]==saved
        assert (data/".workspace.lock").is_file()
        print("PASS: duplicate workspace rejected, busy port does not clean another root, real interrupted export scratch recovered, verified 30-frame export and foreign/symlink/project/source files preserved")
    finally:
        if app.poll() is None:app.terminate();app.wait(timeout=10)
