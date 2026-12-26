"""Actual local browser Smart data-only fixture; no public network or artwork."""
import json,os,pathlib,subprocess,threading,html
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
ROOT=pathlib.Path(__file__).resolve().parents[1]
HELPER=ROOT/"scripts/efhub-browser-research.py"
LABELS="Attacking Awareness|Ball Control|Dribbling|Tight Possession|Low Pass|Lofted Pass|Finishing|Heading|Set Piece Taking|Curl|Defensive Awareness|Defensive Engagement|Tackling|Aggression|GK Awareness|GK Catching|GK Parrying|GK Reflexes|GK Reach|Speed|Acceleration|Kicking Power|Jumping|Physical Contact|Balance|Stamina".split("|")
ALLOC="SHOOTING|PASSING|DRIBBLING|DEXTERITY|LOWER BODY STRENGTH|AERIAL STRENGTH|DEFENDING|GK 1|GK 2|GK 3".split("|")
mode="good";hits=[]
class Page(BaseHTTPRequestHandler):
 def do_GET(self):
  hits.append(self.path)
  if self.path=="/robots.txt":data=b"User-agent: *\nAllow: /\nCrawl-delay: 5\n";ty="text/plain"
  elif self.path=="/players/12345":
   stats="".join(f"<div>{html.escape(label)}</div>"+("<div>+4</div>" if i==0 else "")+f"<div>{80+i%10}</div>" for i,label in enumerate(LABELS))
   if mode=="missing":stats=stats.replace("<div>Stamina</div>","<div>Unrelated</div>")
   alloc="".join(f"<div>{label}</div><div>−</div><div>{i}</div><div>+</div>" for i,label in enumerate(ALLOC))
   body=f'''<!doctype html><html><body><main id="player-screenshot-root"><h1>Original Test Athlete</h1><div><span id="ovr">90</span><span>CB</span></div>
   <img src="/should-not-load.png" alt="Blocked synthetic image"><div id="points">Points 0 / 64</div><button title="Auto-select manager &amp; booster, then optimise sliders as CB" id="smart">Smart</button>
   {('<button title="Auto-select manager">Smart</button>' if mode=="duplicate" else '')}
   <div>{stats}</div><div>{alloc}</div><div>Condition</div><div>B</div><div>Fixture Boost +2</div><div>Fixture Boost +1</div><button aria-label="Booster on">On</button><button aria-label="Booster on">On</button>
   <div>MANAGER</div><div>Fixture Manager</div><div>Tap to change</div><div>PLAYING STYLE</div><div>Possession Game – 90</div><div>Quick Counter – 70</div><div>MANAGER</div><div>90</div>
   <button aria-pressed="false" aria-label="Skill FX">SKILL FX</button><div>SKILL FX</div><div>Heading</div><div>Interception</div><div>ADDITIONAL SKILLS</div>
   <div>Level Cap</div><input type="number" value="33" /><div>REMAINING STAMINA</div><div>70%</div></main>
   <script>document.querySelector('#smart').onclick=()=>{{document.querySelector('#points').textContent='Points {("40" if mode=="partial" else "64")} / 64';document.querySelector('#ovr').textContent='106';}}</script></body></html>'''
   data=body.encode();ty="text/html; charset=utf-8"
  else:self.send_error(404);return
  self.send_response(200);self.send_header("Content-Type",ty);self.send_header("Content-Length",str(len(data)));self.end_headers();self.wfile.write(data)
 def log_message(self,*args):pass
server=ThreadingHTTPServer(("127.0.0.1",0),Page);threading.Thread(target=server.serve_forever,daemon=True).start()
env=dict(os.environ,EG_EFHUB_BROWSER_TEST_ONLY="1",EG_EFHUB_CAPTURE_NO_SANDBOX="1")
if os.environ.get("EG_CHROMIUM"):env["EG_EFHUB_CHROMIUM"]=os.environ["EG_CHROMIUM"]
def run(path,smart=False):
 cmd=["python3",str(HELPER),"--path",path,"--test-fixture",f"http://127.0.0.1:{server.server_port}{path}"]
 if smart:cmd.append("--smart")
 r=subprocess.run(cmd,env=env,capture_output=True,text=True,timeout=55)
 return r.returncode,json.loads(r.stdout)
try:
 assert run("/robots.txt")[1]["page"].startswith("User-agent:")
 code,out=run("/players/12345")
 assert code==0 and out["snapshot"] is None
 code,out=run("/players/12345",True)
 assert code==0,out
 p=out["snapshot"]
 assert p["display_ovr"]==106 and p["points_used"]==p["points_total"]==64 and p["max_level"]==33 and p["level"] is None
 assert p["manager_rating"]==90 and p["manager_playstyle"] is None
 assert p["stats"]["attacking_awareness"]==80 and p["stat_bonuses"]["attacking_awareness"]==4
 assert len(p["stats"])==26 and len(p["allocations"])==10
 assert p["skill_fx_on"] is False and p["boosters"][0]["enabled"] is True
 for mode in ("missing","duplicate","partial"):
  code,out=run("/players/12345",True);assert code!=0 and "snapshot" not in out,(mode,out)
 assert "/should-not-load.png" not in hits,hits
 print("PASS actual local browser base and Smart control; 26 displayed stats, no double-count bonuses, full 64/64, unknown style, blocked image, missing/duplicate/partial fail closed")
finally:server.shutdown()
