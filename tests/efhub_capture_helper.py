"""Explicit test-only direct optional helper using an original local mock page.
No real EFHub requests, artwork, account or external resources. The production
app never accepts the loopback URL flag; this exercises actual browser DOM,
full-viewport JPEG, base/different display evidence and failure closed.
"""
import hashlib,html,io,json,os,pathlib,subprocess,tempfile,threading
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
from PIL import Image,ImageDraw
ROOT=pathlib.Path(__file__).resolve().parents[1]
CARD=json.loads((ROOT/"tests/fixtures/sports_synthetic.json").read_text())["cards"][0]
LABELS={
 "attacking_awareness":"Attacking Awareness","ball_control":"Ball Control","dribbling":"Dribbling","tight_possession":"Tight Possession","low_pass":"Low Pass","lofted_pass":"Lofted Pass",
 "finishing":"Finishing","heading":"Heading","set_piece_taking":"Set Piece Taking","curl":"Curl","defensive_awareness":"Defensive Awareness","defensive_engagement":"Defensive Engagement",
 "tackling":"Tackling","aggression":"Aggression","gk_awareness":"GK Awareness","gk_catching":"GK Catching","gk_parrying":"GK Parrying","gk_reflexes":"GK Reflexes","gk_reach":"GK Reach",
 "speed":"Speed","acceleration":"Acceleration","kicking_power":"Kicking Power","jumping":"Jumping","physical_contact":"Physical Contact","balance":"Balance","stamina":"Stamina",
}
cardart=Image.new("RGB",(240,340),"#284f72");draw=ImageDraw.Draw(cardart);draw.rectangle((25,25,215,315),fill="#b9e4c6");draw.rectangle((60,70,180,220),fill="#e4ae67")
buf=io.BytesIO();cardart.save(buf,format="PNG")
mode="base"
class Page(BaseHTTPRequestHandler):
 def do_GET(self):
  if self.path=="/card.png":
   data=buf.getvalue();ty="image/png"
  elif self.path=="/players/"+CARD["efhub_id"]:
   boost=mode=="boosted";name="Wrong fixture" if mode=="wrong" else CARD["name"]
   rows=[]
   for k,label in LABELS.items():
    bonus=3 if boost and k=="lofted_pass" else 0
    rows.append(f'<div class="row"><span>{label}</span> <span>{("+"+str(bonus)+" ") if bonus else ""}{CARD[k]+bonus}</span></div>')
   text=f'''<!doctype html><html><head><style>body{{background:#11243d;color:white;font:22px Arial;margin:0}}main{{padding:20px}}h1{{margin:0 0 8px}}.content{{display:flex;gap:40px}}.row{{padding:7px;border:1px solid #66849c;margin:2px}}.stats{{display:grid;grid-template-columns:1fr 1fr}}footer{{background:#345678;position:absolute;bottom:0;width:100%;height:55px}}</style></head><body><main id="player-screenshot-root"><h1>{html.escape(name)}</h1><div><span>{CARD["base_ovr"]+(3 if boost else 0)}</span> <span>{CARD["role"]}</span></div><p>Points 0 / 64</p><button aria-label="Booster {'on' if boost else 'off'}" {"disabled" if boost else ""}>Booster {'on' if boost else 'off'}</button><button aria-label="Booster off">Booster off</button><div>70 Select a Manager</div><button aria-pressed="false">Skill FX</button><div class="content"><img alt="Fixture player card" width="240" height="340" src="/card.png"/><div class="stats">{"".join(rows)}</div></div></main><footer>Original synthetic full public-page fixture context</footer></body></html>'''
   data=text.encode();ty="text/html"
  else:self.send_error(404);return
  self.send_response(200);self.send_header("Content-Type",ty);self.send_header("Content-Length",str(len(data)));self.end_headers();self.wfile.write(data)
 def log_message(self,*args):pass
server=ThreadingHTTPServer(("127.0.0.1",0),Page);threading.Thread(target=server.serve_forever,daemon=True).start()
with tempfile.TemporaryDirectory(prefix="efhub-capture-fixture-") as tmp:
 root=pathlib.Path(tmp)
 try:
  target=f"http://127.0.0.1:{server.server_port}/players/{CARD['efhub_id']}"
  env=dict(os.environ,EG_EFHUB_CAPTURE_TEST_ONLY="1")
  if os.environ.get("EG_CHROMIUM"):env["EG_EFHUB_CHROMIUM"]=os.environ["EG_CHROMIUM"]
  if os.environ.get("EG_TEST_SINGLE_PROCESS"):env["EG_EFHUB_CAPTURE_NO_SANDBOX"]="1"
  for mode in ["base","boosted","wrong"]:
   out=root/(mode+".jpg")
   cmd=[os.environ.get("PYTHON","python3"),str(ROOT/"scripts/efhub-capture.py"),"--test-fixture",target,"--output",str(out)]
   run=subprocess.run(cmd,input=json.dumps(CARD),text=True,capture_output=True,env=env,timeout=60)
   proof=json.loads(run.stdout)
   if mode=="wrong":
    assert run.returncode!=0 and "heading mismatch" in proof["error"] and not out.exists(),proof
    continue
   assert run.returncode==0,proof
   assert proof["source_url"]==CARD["url"] and proof["player_id"]==CARD["efhub_id"] and proof["display_role"]==CARD["role"]
   assert proof["zero_progression"] and proof["card_visible"] and proof["sha256"]==hashlib.sha256(out.read_bytes()).hexdigest()
   im=Image.open(out).convert("RGB");assert im.size==(1440,1080)
   print("PASS",mode,"full 1440×1080 JPEG, observed OVR",proof["display_ovr"],"stats",len(proof["stats"]),flush=True)
   if mode=="base":assert proof["boosters_off"]==2 and proof["stats"]=={k:CARD[k] for k in LABELS} and not proof["bonuses"]
   else:assert proof["boosters_on"]==1 and proof["display_ovr"]==CARD["base_ovr"]+3 and proof["stats"]["lofted_pass"]==CARD["lofted_pass"]+3 and proof["bonuses"]["lofted_pass"]==3
   if os.environ.get("EG_TEST_OUTPUT"):
    d=pathlib.Path(os.environ["EG_TEST_OUTPUT"]);d.mkdir(parents=True,exist_ok=True);im.save(d/(mode+"-synthetic-full-page.png"));(d/(mode+"-synthetic-proof.json")).write_text(json.dumps(proof,indent=2))
  print("PASS mismatched player page refused without screenshot",flush=True)
 finally:server.shutdown()
