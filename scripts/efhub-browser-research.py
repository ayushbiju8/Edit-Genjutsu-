#!/usr/bin/env python3
"""One bounded exact public reference navigation; no image/media/model output.
Rust owns authorization, query/robots checks, parsing of original response,
global pacing and transaction scope. No user-provided browser endpoint.
"""
import argparse,datetime,json,os,re,sys,unicodedata
from urllib.parse import urlsplit

LABELS=dict(zip("attacking_awareness ball_control dribbling tight_possession low_pass lofted_pass finishing heading set_piece_taking curl defensive_awareness defensive_engagement tackling aggression gk_awareness gk_catching gk_parrying gk_reflexes gk_reach speed acceleration kicking_power jumping physical_contact balance stamina".split(), "Attacking Awareness|Ball Control|Dribbling|Tight Possession|Low Pass|Lofted Pass|Finishing|Heading|Set Piece Taking|Curl|Defensive Awareness|Defensive Engagement|Tackling|Aggression|GK Awareness|GK Catching|GK Parrying|GK Reflexes|GK Reach|Speed|Acceleration|Kicking Power|Jumping|Physical Contact|Balance|Stamina".split("|")))
ALLOC=dict(zip("shooting passing dribbling dexterity lower_body_strength aerial_strength defending gk1 gk2 gk3".split(),"SHOOTING|PASSING|DRIBBLING|DEXTERITY|LOWER BODY STRENGTH|AERIAL STRENGTH|DEFENDING|GK 1|GK 2|GK 3".split("|")))
ROLES="GK CB LB RB DMF CMF AMF LMF RMF LWF RWF SS CF".split()
def die(msg,status=None,retry=None):
 print(json.dumps({"error":msg,"http_status":status,"retry_after":retry}),flush=True);raise SystemExit(1)
def unique(matches,label):
 vals=set(matches)
 if len(vals)!=1:raise ValueError("Missing or ambiguous "+label)
 return next(iter(vals))
def normalize(s):return " ".join("".join(c for c in unicodedata.normalize("NFKD",s.casefold()) if not unicodedata.combining(c)).split())
def checked_attr(loc):
 # Never infer from visual colour or a displayed bonus number.
 aria=loc.get_attribute("aria-checked")
 pressed=loc.get_attribute("aria-pressed")
 if aria in ("true","false"):return aria=="true"
 if pressed in ("true","false"):return pressed=="true"
 val=loc.evaluate("(el)=>typeof el.checked==='boolean'?el.checked:null")
 return val if isinstance(val,bool) else None

def smart_snapshot(page,pid,url):
 root=page.locator("#player-screenshot-root")
 root.wait_for(state="visible",timeout=12000)
 smart=page.get_by_role("button",name="Smart",exact=True).filter(visible=True)
 if smart.count()!=1 or not smart.is_enabled() or "Auto-select manager" not in (smart.get_attribute("title") or ""):
  raise ValueError("Exact enabled public Smart build control unavailable")
 before=page.locator("body").inner_text(timeout=3000)
 if unique(re.findall(r"\bPoints\s*(\d+)\s*/\s*(\d+)",before),"initial points")[0]!="0":
  raise ValueError("Initial build did not show zero points")
 smart.click(timeout=3000)
 previous=None
 for _ in range(35):
  text=page.locator("body").inner_text(timeout=3000)
  pts=set(re.findall(r"\bPoints\s*(\d+)\s*/\s*(\d+)",text))
  if len(pts)==1:
   a,b=map(int,next(iter(pts)))
   if a==b>0 and previous==text:break
  previous=text
  page.wait_for_timeout(350)
 else:raise ValueError("Smart did not stabilize with all displayed points used")
 if page.url!=url:raise ValueError("Unexpected navigation after Smart")
 # Exact displayed card role/OVR paired spans; no position rating table.
 pairs=root.evaluate("""el=>Array.from(el.querySelectorAll('*')).filter(x=>x.children.length===2&&x.children[0].tagName==='SPAN'&&x.children[1].tagName==='SPAN'&&/^\\d{1,3}$/.test(x.children[0].textContent.trim())&&['GK','CB','LB','RB','DMF','CMF','AMF','LMF','RMF','LWF','RWF','SS','CF'].includes(x.children[1].textContent.trim())&&(()=>{const r=x.getBoundingClientRect();return r.width>0&&r.height>0&&r.x>=0&&r.y>=0&&r.right<=innerWidth+1&&r.bottom<=innerHeight+1&&getComputedStyle(x).visibility==='visible'})()).map(x=>[Number(x.children[0].textContent.trim()),x.children[1].textContent.trim()])""")
 ovr,role=unique([tuple(x) for x in pairs],"displayed card OVR/role")
 names=[x.inner_text().strip() for x in root.locator("h1:visible").all()]
 heading=unique([" ".join(x.split()) for x in names],"exact visible player heading")
 stats={};bonuses={};alloc={}
 for k,label in LABELS.items():
  bonus,n=unique(re.findall(r"(?m)^"+re.escape(label)+r"\s*\n(?:(\+\d+)\s*\n)?(\d+)\s*$",text),label)
  stats[k]=int(n)
  if bonus:bonuses[k]=int(bonus)
 for k,label in ALLOC.items():
  alloc[k]=int(unique(re.findall(r"(?m)^"+re.escape(label)+r"\s*\n[−-]\s*\n(\d+)\s*\n\+",text),label+" allocation"))
 manager_values=set(re.findall(r"(?m)^MANAGER\s*\n\s*([^\n]+)\s*\n\s*Tap to change",text));manager=next(iter(manager_values)).strip() if len(manager_values)==1 else None
 ratings=set(re.findall(r"(?m)^MANAGER\s*\n(\d{1,3})\s*$",text));rating=int(next(iter(ratings))) if len(ratings)==1 else None
 # The selected style, if not explicitly labelled, stays unknown, not max(list).
 styles={}
 for block in re.findall(r"(?m)^PLAYING STYLE\s*\n((?:[^\n]+ – \d+\s*\n)+)",text):
  for line in block.strip().splitlines():
   k,v=line.rsplit(" – ",1)
   if k in styles and styles[k]!=int(v):raise ValueError("Conflicting manager proficiencies")
   styles[k]=int(v)
 condition=unique(re.findall(r"(?m)^Condition\s*\n\s*([A-E])\s*$",text),"card condition")
 boost_pairs=set(re.findall(r"(?m)^Condition\s*\n\s*[A-E]\s*\n\s*([^\n]+)\s*\n([^\n]+)\s*\n",text));boost_pair=next(iter(boost_pairs)) if len(boost_pairs)==1 else ()
 # Pair actual controls by DOM order only when count is exact and states exposed;
 # otherwise preserve the labels with unknown state, never infer from stats.
 controls=page.get_by_role("checkbox",name=re.compile(r"^Booster (on|off)$",re.I)).or_(page.get_by_role("button",name=re.compile(r"^Booster (on|off)$",re.I))).filter(visible=True).all()
 enabled=[]
 if len(controls)==2:
  for control in controls:
   name=control.get_attribute("aria-label") or control.inner_text()
   enabled.append(True if name.casefold()=="booster on" else False if name.casefold()=="booster off" else None)
 else:enabled=[None,None]
 # If states differ without exact label pairing, both unknown. Identical states
 # are unambiguous under either ordering.
 if enabled[0]!=enabled[1]:enabled=[None,None]
 fx=page.get_by_role("checkbox",name=re.compile(r"^SKILL FX$",re.I)).or_(page.get_by_role("button",name=re.compile(r"^SKILL FX$",re.I))).filter(visible=True)
 fx_value=checked_attr(fx) if fx.count()==1 else None
 levels=page.get_by_role("spinbutton").filter(visible=True)
 max_level=None
 if levels.count()==1 and re.search(r"(?m)^Level Cap\s*$",text):
  val=levels.first.input_value()
  if re.fullmatch(r"\d{1,3}",val):max_level=int(val)
 stamina=unique(re.findall(r"(?m)^REMAINING STAMINA\s*\n(\d+)%",text),"displayed stamina")
 skills=unique(re.findall(r"(?ms)^SKILL FX\s*\n(.*?)\nADDITIONAL SKILLS",text),"listed skills")
 return dict(player_id=pid,source_url=url,checked_date=datetime.datetime.now(datetime.timezone.utc).date().isoformat(),build_mode="smart",display_ovr=ovr,display_role=role,heading=heading,level=None,max_level=max_level,points_used=a,points_total=b,allocations=alloc,manager_name=manager,manager_rating=rating,manager_playstyle=None,manager_proficiencies=styles,boosters=[dict(label=x.strip(),enabled=v) for x,v in zip(boost_pair,enabled)],skill_fx_on=fx_value,condition=condition,stamina_percent=int(stamina),stats=stats,stat_bonuses=bonuses,listed_skills="; ".join(x.strip() for x in skills.splitlines() if x.strip()))

def main():
 parser=argparse.ArgumentParser()
 parser.add_argument("--path",required=True);parser.add_argument("--smart",action="store_true")
 parser.add_argument("--test-fixture",default="")
 args=parser.parse_args()
 path=args.path
 pid=re.fullmatch(r"/players/([1-9][0-9]{0,19})",path)
 if not (path=="/robots.txt" or pid and int(pid[1])<2**64 or re.fullmatch(r"/tier-list/community/[A-Za-z0-9_-]{1,80}",path)):die("Invalid fixed public reference path")
 if args.smart and not pid:die("Smart only for one exact player")
 url="https://efhub.com"+path
 expected=url
 if args.test_fixture:
  if os.environ.get("EG_EFHUB_BROWSER_TEST_ONLY")!="1" or not re.fullmatch(r"http://127\.0\.0\.1:[1-9][0-9]{0,4}"+re.escape(path),args.test_fixture):die("Invalid explicit local fixture")
  expected=args.test_fixture
 try:from playwright.sync_api import sync_playwright
 except ImportError:die("Install optional Python Playwright and Chromium; no automatic install")
 with sync_playwright() as p:
  options=dict(headless=True,chromium_sandbox=os.environ.get("EG_EFHUB_CAPTURE_NO_SANDBOX")!="1",args=["--disable-dev-shm-usage","--disable-background-networking","--disable-component-update","--disable-sync","--no-first-run"])
  if os.environ.get("EG_EFHUB_CHROMIUM"):options["executable_path"]=os.environ["EG_EFHUB_CHROMIUM"]
  if os.environ.get("EG_EFHUB_BROWSER_PROXY"):
   u=urlsplit(os.environ["EG_EFHUB_BROWSER_PROXY"])
   if u.scheme not in ("http","https") or not u.hostname or u.username or u.password or u.query or u.fragment:die("Invalid configured local browser proxy")
   options["proxy"]={"server":os.environ["EG_EFHUB_BROWSER_PROXY"]}
  try:b=p.chromium.launch(**options)
  except Exception:die("Configured Chromium unavailable; use installed trusted browser")
  try:
   c=b.new_context(viewport={"width":1440,"height":1080},service_workers="block",accept_downloads=False,ignore_https_errors=False)
   page=c.new_page()
   def guard(route):
    r=route.request;u=urlsplit(r.url)
    if r.method!="GET":return route.abort()
    if r.is_navigation_request():return route.continue_() if r.url==expected and r.frame==page.main_frame else route.abort()
    if r.resource_type in ("image","media","font","websocket"):return route.abort()
    if args.test_fixture:return route.continue_() if u.scheme=="http" and u.netloc==urlsplit(expected).netloc else route.abort()
    # Normal public page resources only, no second origin, art CDN or media.
    if u.scheme=="https" and u.hostname=="efhub.com" and u.port in (None,443) and not u.username and not u.password:return route.continue_()
    return route.abort()
   c.route("**/*",guard)
   if hasattr(c,"route_web_socket"):c.route_web_socket("**/*",lambda ws:ws.close())
   resp=page.goto(expected,wait_until="domcontentloaded",timeout=22000)
   if not resp:die("Missing fixed public reference response")
   if resp.status!=200:
    retry=resp.headers.get("retry-after","")
    die("Public reference returned HTTP "+str(resp.status)+"; no retry",resp.status,int(retry) if retry.isdigit() and len(retry)<10 else None)
   if page.url!=expected:die("Unexpected public reference redirect")
   limit=65536 if path=="/robots.txt" else 2*1024*1024
   length=resp.headers.get("content-length","")
   if length.isdigit() and int(length)>limit:die("Public response exceeds bound")
   raw=resp.body()
   if len(raw)>limit:die("Public response exceeds bound")
   content=raw.decode("utf-8","strict")
   if path=="/robots.txt" and "text/plain" not in resp.headers.get("content-type",""):die("Unexpected public robots response")
   if path!="/robots.txt" and "text/html" not in resp.headers.get("content-type",""):die("Unexpected public page response")
   snapshot=None
   if args.smart:
    snapshot=smart_snapshot(page,pid[1],expected)
    snapshot["source_url"]=url
   print(json.dumps({"page":content,"snapshot":snapshot},ensure_ascii=False),flush=True)
  except (SystemExit,KeyboardInterrupt):raise
  except ValueError as e:die(str(e)[:140])
  except Exception:die("Public browser layout, transport or challenge unavailable; no retry")
  finally:b.close()
if __name__=="__main__":main()
