#!/usr/bin/env python3
"""Optional fixed-origin full EFHub public viewport captures.
Requires user-installed Python Playwright and Chromium. No artwork URL reads,
raw image fetches, browser login/session reuse, CAPTCHA handling, network
overrides, or screenshot cropping. The only local input is one validated card
record, and the normal page's ordinary necessary HTTPS resources are rendered.
"""
import argparse,hashlib,json,os,re,sys,time,unicodedata
from pathlib import Path
from urllib.parse import urlsplit

W,H=1440,1080
LABELS={
 "attacking_awareness":"Attacking Awareness","ball_control":"Ball Control","dribbling":"Dribbling","tight_possession":"Tight Possession","low_pass":"Low Pass","lofted_pass":"Lofted Pass",
 "finishing":"Finishing","heading":"Heading","set_piece_taking":"Set Piece Taking","curl":"Curl","defensive_awareness":"Defensive Awareness","defensive_engagement":"Defensive Engagement",
 "tackling":"Tackling","aggression":"Aggression","gk_awareness":"GK Awareness","gk_catching":"GK Catching","gk_parrying":"GK Parrying","gk_reflexes":"GK Reflexes","gk_reach":"GK Reach",
 "speed":"Speed","acceleration":"Acceleration","kicking_power":"Kicking Power","jumping":"Jumping","physical_contact":"Physical Contact","balance":"Balance","stamina":"Stamina",
}
def die(message,status=None,retry=None):
 print(json.dumps({"error":str(message)[:400],"http_status":status,"retry_after":retry}),flush=True)
 raise SystemExit(1)
def normalized(s):
 return "".join(c for c in unicodedata.normalize("NFKD"," ".join(s.split()).casefold()) if not unicodedata.combining(c))
def fits(rect):
 return rect and rect["x"]>=-1 and rect["y"]>=-1 and rect["x"]+rect["width"]<=W+1 and rect["y"]+rect["height"]<=H+1 and rect["width"]>0 and rect["height"]>0
def values(text,label):
 # Match visible label and neighboring number; a bonus may be displayed before
 # or after the number. Conflicting duplicates are not resolved by guessing.
 pattern=rf"(?<!\w){re.escape(label)}\s*(?:(\+\s*\d{{1,2}})\s*)?(\d{{1,3}})(?!\d)(?:\s*(\+\s*\d{{1,2}}))?"
 return {(int(v),int((a or z).replace("+","").strip()) if a or z else 0) for a,v,z in re.findall(pattern,text,re.I)}
def visible_controls(root,name):
 all_=root.get_by_role("button",name=name,exact=True).or_(root.get_by_role("checkbox",name=name,exact=True)).all()
 return [x for x in all_ if x.is_visible()]
def main():
 parser=argparse.ArgumentParser()
 parser.add_argument("--output",required=True)
 parser.add_argument("--smart",action="store_true")
 # Test-only direct helper mode, never selected by app/API. Loopback fixture
 # is explicit and cannot be pointed to an external/private URL.
 parser.add_argument("--test-fixture",default="")
 args=parser.parse_args()
 try:
  raw=sys.stdin.buffer.read(32769)
  if len(raw)>32768:die("Card reference input exceeds bound")
  card=json.loads(raw)
  pid=card["efhub_id"]
  if not isinstance(pid,str) or not re.fullmatch(r"[1-9][0-9]{0,19}",pid) or int(pid)>2**64-1 or card["url"]!=f"https://efhub.com/players/{pid}":die("Invalid exact public card ID")
  expected=card["url"]
  test=args.test_fixture
  if test:
   if os.environ.get("EG_EFHUB_CAPTURE_TEST_ONLY")!="1" or not re.fullmatch(rf"http://127\.0\.0\.1:[1-9][0-9]{{0,4}}/players/{pid}",test):die("Invalid explicit local fixture")
   expected=test
  output=Path(args.output)
  if output.exists() or not output.parent.is_dir():die("Output must be a new staged capture path")
  from playwright.sync_api import sync_playwright
 except ImportError:die("Install optional Python Playwright and an existing Chromium browser; no automatic install")
 except (ValueError,KeyError,TypeError,OSError):die("Invalid local capture inputs")
 with sync_playwright() as p:
  options={"headless":True,"chromium_sandbox":os.environ.get("EG_EFHUB_CAPTURE_NO_SANDBOX")!="1","args":["--disable-dev-shm-usage","--disable-background-networking","--disable-component-update","--disable-sync","--no-first-run"]}
  if os.environ.get("EG_EFHUB_CHROMIUM"):options["executable_path"]=os.environ["EG_EFHUB_CHROMIUM"]
  # An explicit locally configured HTTPS proxy is optional. No proxy secrets
  # are read from the dataset or sent to the page.
  if os.environ.get("EG_EFHUB_BROWSER_PROXY"):
   u=urlsplit(os.environ["EG_EFHUB_BROWSER_PROXY"])
   if u.scheme not in ("http","https") or not u.hostname or u.username or u.password or u.query or u.fragment:die("Invalid locally configured capture proxy")
   options["proxy"]={"server":os.environ["EG_EFHUB_BROWSER_PROXY"]}
  try:b=p.chromium.launch(**options)
  except Exception:die("Could not start configured Chromium; install optional browser and use trusted system CA")
  try:
   c=b.new_context(viewport={"width":W,"height":H},device_scale_factor=1,service_workers="block",accept_downloads=False,ignore_https_errors=False)
   page=c.new_page()
   def guard(route):
    r=route.request;u=urlsplit(r.url)
    if r.method!="GET":return route.abort()
    if r.is_navigation_request():
     if r.url==expected and r.frame==page.main_frame:return route.continue_()
     return route.abort()
    if test:
     return route.continue_() if u.scheme=="http" and u.netloc==urlsplit(expected).netloc else route.abort()
    host=u.hostname or ""
    # Only observed first-party page/CDN hosts, normal browser loads, no ads,
    # arbitrary fetch target, private IP, insecure transport or hidden frames.
    allowed=host=="efhub.com" or host.endswith(".efhub.com") or host=="efimg.com" or host.endswith(".efimg.com")
    if u.scheme=="https" and allowed and u.port in (None,443) and not u.username and not u.password and r.resource_type not in ("media","websocket"):
     return route.continue_()
    return route.abort()
   c.route("**/*",guard)
   if hasattr(c,"route_web_socket"):c.route_web_socket("**/*",lambda ws:ws.close())
   resp=page.goto(expected,wait_until="domcontentloaded",timeout=25000)
   if not resp:die("Missing public page response")
   if resp.status!=200:
    retry=resp.headers.get("retry-after","")
    die("Public card page returned HTTP "+str(resp.status)+"; no retry or bypass",resp.status,int(retry) if retry.isdigit() and len(retry)<10 else None)
   if page.url!=expected:die("Public page redirected; no screenshot captured")
   root=page.locator("#player-screenshot-root")
   root.wait_for(state="visible",timeout=15000)
   headings=root.locator("h1:visible").all()
   if not headings or any(normalized(h.inner_text())!=normalized(card["name"]) for h in headings):die("Visible exact player heading mismatch")
   if not any(fits(h.bounding_box()) for h in headings):die("Player heading not visible in full viewport")
   # Allow hydration, then use only the public visible normal booster control.
   page.wait_for_timeout(1500)
   trained=None
   if args.smart:
    import importlib.util
    script=Path(__file__).with_name("efhub-browser-research.py")
    spec=importlib.util.spec_from_file_location("efhub_browser_research",script)
    mod=importlib.util.module_from_spec(spec);spec.loader.exec_module(mod)
    trained=mod.smart_snapshot(page,pid,expected)
    trained["source_url"]=card["url"]
    if normalized(trained.pop("heading"))!=normalized(card["name"]) or trained.pop("display_role")!=card["role"]:die("Smart build identity mismatch")
    roles=[trained["display_ovr"]]
    stats=trained["stats"];bonuses={k:v for k,v in trained["stat_bonuses"].items() if v>0}
    ons=offs=0;manager=False;fx_off=False
    observed=None
    for key,label in LABELS.items():
     for loc in root.get_by_text(label,exact=True).all():
      if loc.is_visible() and fits(loc.bounding_box()) and fits(loc.locator("..").bounding_box()) and (stats[key],bonuses.get(key,0)) in values(loc.locator("..").inner_text(),label):
       observed=key;break
     if observed:break
    if not observed:die("No observed Smart stat row visible in viewport")
   else:
    for _ in range(2):
     on=visible_controls(root,"Booster on")
     if not on:break
     if not on[0].is_enabled():break
     on[0].click(timeout=2000);page.wait_for_timeout(550)
    page.wait_for_timeout(700)
    if page.url!=expected:die("Unexpected navigation after public control interaction")
    ons=len(visible_controls(root,"Booster on"));offs=len(visible_controls(root,"Booster off"))
    if ons+offs!=2:die("Visible booster controls missing or ambiguous")
    body=root.inner_text(timeout=3000)
    points=re.findall(r"\bPoints\s*(\d+)\s*/",body,re.I)
    if not points or set(points)!={"0"}:die("Zero progression could not be verified")
    manager=bool(re.search(r"\b70\s*Select a Manager\b",body))
    fx=visible_controls(root,"Skill FX");fx_off=len(fx)==1 and fx[0].get_attribute("aria-pressed")=="false"
    # OVR and exact role are the two visibly adjacent spans in the source card.
    roles=root.evaluate("""(el,role)=>Array.from(el.querySelectorAll('*')).filter(x=>x.children.length===2&&x.children[0].tagName==='SPAN'&&x.children[1].tagName==='SPAN'&&x.children[1].textContent.trim()===role&&/^\\d{1,3}$/.test(x.children[0].textContent.trim())&&(()=>{const r=x.getBoundingClientRect();return r.width>0&&r.height>0&&r.x>=0&&r.y>=0&&r.right<=innerWidth+1&&r.bottom<=innerHeight+1&&getComputedStyle(x).visibility==='visible'})()).map(x=>Number(x.children[0].textContent.trim()))""",card["role"])
    if len(set(roles))!=1 or not 1<=roles[0]<=120:die("Displayed OVR and exact player role missing or ambiguous")
    stats={};bonuses={}
    for key,label in LABELS.items():
     v=values(body,label)
     if len(v)==1:
      n,bonus=next(iter(v))
      if 0<=n<=120:stats[key]=n
      if bonus:bonuses[key]=bonus
    observed=None
    for key in ["lofted_pass","low_pass","gk_reflexes","attacking_awareness"]+list(LABELS):
     if key not in stats:continue
     for loc in root.get_by_text(LABELS[key],exact=True).all():
      if loc.is_visible() and fits(loc.bounding_box()):
       # The nearby actual row must show that same value inside viewport.
       try:parent=loc.locator("..")
       except Exception:continue
       if fits(parent.bounding_box()) and (stats[key],bonuses.get(key,0)) in values(parent.inner_text(),LABELS[key]):
        observed=key;break
     if observed:break
    if not observed:die("No exact observed attribute row visible in the full page viewport")
   image=root.get_by_role("img",name=re.compile("player card",re.I)).first
   image.wait_for(state="visible",timeout=12000)
   for _ in range(20):
    if image.evaluate("(i)=>i.complete&&i.naturalWidth>0&&i.naturalHeight>0"):break
    page.wait_for_timeout(250)
   if not image.evaluate("(i)=>i.complete&&i.naturalWidth>0&&i.naturalHeight>0") or not fits(image.bounding_box()):
    die("Complete player card is not loaded within the ordinary viewport")
   # Fail on a modal/challenge/other obstruction rather than hiding it.
   if not image.evaluate("""i=>{const r=i.getBoundingClientRect(),top=document.elementFromPoint(r.x+r.width/2,r.y+r.height/2);return top&&i.parentElement.contains(top)&&!top.closest('[role="dialog"]')}"""):
    die("Player card is obstructed in the public viewport; no capture")
   page.screenshot(path=str(output),type="jpeg",quality=91,full_page=False,timeout=10000)
   data=output.read_bytes()
   if not data or len(data)>5*1024*1024:die("Full viewport result exceeds capture byte bound")
   if trained:trained["capture_sha256"]=hashlib.sha256(data).hexdigest()
   print(json.dumps({"trained":trained,"player_id":pid,"source_url":card["url"],"display_ovr":roles[0],"display_role":card["role"],"zero_progression":not args.smart,"boosters_on":ons,"boosters_off":offs,"manager_70":manager,"skill_fx_off":fx_off,"stats":stats,"bonuses":bonuses,"observed_stat":observed,"card_visible":True,"width":W,"height":H,"bytes":len(data),"sha256":hashlib.sha256(data).hexdigest()}),flush=True)
  except SystemExit:raise
  except Exception:die("Public card layout, browser or TLS verification unavailable; no screenshot imported")
  finally:b.close()
if __name__=="__main__":main()
