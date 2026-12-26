"""Original synthetic narration / test-signal integration test.

Run after building: python tests/audio_smoke.py [path/to/edit-genjutsu]
If EG_WHISPER_MODEL and EG_WHISPER_BIN are configured, assert actual recognized speech.
Set EG_TEST_WORD_CAPTIONS=1 also to assert real word timing from full JSON.
The audio assets are original speech and isolated test signals only.
"""
import json
import math
import os
import pathlib
import struct
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
import uuid
import wave

ROOT = pathlib.Path(__file__).resolve().parents[1]
BIN = pathlib.Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else ROOT / "target/debug/edit-genjutsu"
PORT = int(os.environ.get("EG_AUDIO_TEST_PORT","17891"))
BASE = f"http://127.0.0.1:{PORT}"

def tone_fixture(path, duration=5.0):
    rate = 16000
    # Deliberate silence followed by a calibration signal; not music.
    with wave.open(str(path), "wb") as f:
        f.setnchannels(1)
        f.setsampwidth(2)
        f.setframerate(rate)
        f.writeframes(b"".join(
            struct.pack("<h", int(math.sin(2 * math.pi * 440 * i / rate) * (12000 if i >= rate * duration / 2 else 0)))
            for i in range(round(rate * duration))
        ))

with tempfile.TemporaryDirectory(prefix="eg-audio-smoke-") as tmp:
    root=pathlib.Path(tmp)
    speech=root/"narration.wav"
    # FFmpeg's local flite TTS filter reads original test text, not external media.
    subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i","flite=text=The quick brown fox jumps over the lazy dog:voice=slt","-ar","16000","-ac","1",str(speech)],check=True)
    bed=root/"calibration.wav";tone_fixture(bed)
    effect=root/"pulse.wav";tone_fixture(effect,.5)
    app=subprocess.Popen([str(BIN)],env=dict(os.environ,EG_DATA=str(root/"data"),EG_PORT=str(PORT)),stdout=subprocess.DEVNULL)
    token=""
    def req(path,body=None,content_type="application/json"):
        headers={}
        if body is not None:
            headers={"Content-Type":content_type,"X-EG-Token":token}
            if isinstance(body,dict):body=json.dumps(body).encode()
        with urllib.request.urlopen(urllib.request.Request(BASE+path,body,headers),timeout=60) as r:return json.load(r)
    def upload(path):
        boundary=uuid.uuid4().hex
        payload=(f"--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{path.name}\"\r\nContent-Type:audio/wav\r\n\r\n".encode()+path.read_bytes()+f"\r\n--{boundary}--\r\n".encode())
        return req("/api/upload",payload,f"multipart/form-data; boundary={boundary}")["asset"]
    def expect400(path, body=None):
        try:req(path,body);raise AssertionError("expected bad request")
        except urllib.error.HTTPError as e:assert e.code==400,e.code
    def wait_edit():
        for _ in range(3600):
            state=req("/api/state")
            if not state["running"]:return state
            time.sleep(.1)
        raise AssertionError("job timed out")
    try:
        for _ in range(60):
            try:token=req("/api/session")["token"];break
            except OSError:time.sleep(.1)
        assert token
        # Import the technical signal first; explicit narration must not be this file.
        a_bed=upload(bed);a_voice=upload(speech);a_fx=upload(effect)
        wavepath="/api/audio/"+a_bed["id"]+"/waveform"
        peaks=req(wavepath+"?start=0&duration=5")["peaks"]
        assert len(peaks)==144 and max(peaks[:60])<.01 and max(peaks[-60:])>.2,peaks
        quiet=req(wavepath+"?start=0&duration=1")["peaks"];assert max(quiet)<.001
        loud=req(wavepath+"?start=3&duration=1")["peaks"];assert min(loud)>.2
        expect400(wavepath+"?start=4&duration=3")
        expect400("/api/audio/missing/waveform?start=0&duration=1")
        word_test=os.environ.get("EG_TEST_WORD_CAPTIONS")=="1"
        args={"brief":"Learn a new skill. Make every moment count. Share the result.","provider":"local","duration":5,"caption_mode":"word" if word_test else "segment"}
        expect400("/api/generate",dict(args,audio_roles={a_bed["id"]:"narration",a_voice["id"]:"narration"}))
        req("/api/generate",dict(args,audio_roles={a_bed["id"]:"music",a_voice["id"]:"narration",a_fx["id"]:"sfx"}))
        state=wait_edit(); p=state["project"]
        assert not any(e["phase"]=="failed" for e in state["events"]),state["events"][-10:]
        audio={c["track"]:c for c in p["clips"] if c["track"] in ["Voice","Music","SFX"]}
        assert audio["Voice"]["asset_id"]==a_voice["id"] and audio["Music"]["asset_id"]==a_bed["id"] and audio["SFX"]["asset_id"]==a_fx["id"]
        assert audio["Music"]["volume"] < audio["Voice"]["volume"]
        assert all(c["duration"]<=5 for c in audio.values())
        clips=[c for c in p["clips"] if c["track"]=="Captions"]
        if os.environ.get("EG_WHISPER_MODEL"):
            joined=" ".join(c["text"].lower() for c in clips)
            assert "fox" in joined and "dog" in joined,joined
            if word_test:
                assert len(clips)>=5,clips
                assert any("speech-aligned word-timed caption group" in e["message"] for e in state["events"]),state["events"][-15:]
                assert all(abs(c["start"]*p["fps"]-round(c["start"]*p["fps"]))<1e-6 for c in clips)
                assert all(a["start"]+a["duration"]<=b["start"]+1e-6 for a,b in zip(clips,clips[1:]))
                print("PASS genuine word timing:",[(c["text"],round(c["start"],3),round(c["duration"],3)) for c in clips])
            else:
                assert any("speech-aligned caption segment" in e["message"] for e in state["events"])
            assert all(c["start"]>=0 and c["start"]+c["duration"]<=5.0001 for c in clips)
            print("PASS local Whisper caption:",joined)
        else:
            assert any("not speech-aligned" in e["message"] for e in state["events"])
        # Explicit mute: selection map is empty, not a legacy first-audio fallback.
        req("/api/generate",dict(args,audio_roles={}))
        p=wait_edit()["project"]
        assert all(c["track"] not in ("Voice","Music","SFX") for c in p["clips"])
        print("PASS explicit audio roles, source-range waveform silence/loudness, invalid role rejection, editable tracks and explicit silent generation")
    finally:
        app.terminate()
        app.wait(timeout=10)
