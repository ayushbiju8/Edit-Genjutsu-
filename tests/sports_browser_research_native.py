"""Native app browser-mode orchestration using an explicitly installed synthetic
helper. Real UI/API/typed parser/robots/pacing/review/Generate, no public traffic.
The separate efhub_browser_research_helper.py tests the actual Playwright DOM.
"""
import json,os,pathlib,subprocess,tempfile,time,urllib.request
from playwright.sync_api import sync_playwright
ROOT=pathlib.Path(__file__).resolve().parents[1]
BIN=os.environ["EG_TEST_BINARY"];PORT=os.environ.get("EG_TEST_PORT","17982");BASE=f"http://127.0.0.1:{PORT}"
P="12345";T="fixture-list";URL=f"https://efhub.com/tier-list/community/{T}"
keys="attacking_awareness ball_control dribbling tight_possession low_pass lofted_pass finishing heading set_piece_taking curl defensive_awareness defensive_engagement tackling aggression gk_awareness gk_catching gk_parrying gk_reflexes gk_reach speed acceleration kicking_power jumping physical_contact balance stamina".split()
embedded_keys="offensiveAwareness ballControl dribbling tightPossession lowPass loftedPass finishing heading setPieceTaking curl defensiveAwareness defensiveEngagement ballWinning aggression gkAwareness gkCatching gkClearing gkReflexes gkReach speed acceleration kickingPower jump physicalContact balance stamina".split()
labels="Attacking Awareness|Ball Control|Dribbling|Tight Possession|Low Pass|Lofted Pass|Finishing|Heading|Set Piece Taking|Curl|Defensive Awareness|Defensive Engagement|Tackling|Aggression|GK Awareness|GK Catching|GK Parrying|GK Reflexes|GK Reach|Speed|Acceleration|Kicking Power|Jumping|Physical Contact|Balance|Stamina".split("|")
def embed(v):return "<script>self.__next_f.push("+json.dumps([1,json.dumps(v,separators=(",",":"))])+")</script>"
tier=f'<html><head><title>Fixture List | eFHUB</title><link rel="canonical" href="{URL}"></head><body><span>1 players</span><span>99 submissions</span><div><div data-tier="S"><span>S</span></div><div><div><img src="https://efimg.com/efootballhub22/images/player_cards/{P}_l.png" alt="Reference Player"><div><span>85</span><span>CB</span></div><div><p>Reference Player</p></div></div></div></div>'+embed(dict(list=dict(id=T,title="Fixture List",playerIDs=[P],submissionCount=99)))+"</body></html>"
visible="".join(f"<div><span>{label}</span><div><span>70</span></div></div>" for label in labels)
player=f'''<html><head><title>Reference Player — 85 OVR | eFHUB</title><link rel="canonical" href="https://efhub.com/players/{P}"></head><body><main id="player-screenshot-root"><div><h1>Reference Player</h1><p><span>The Destroyer</span></p></div><div class="font-efootball-stencil"><span>85</span><span>CB</span></div><div><p>Height</p><p>190cm</p></div><div><p>Weight</p><p>94kg</p></div><div><p>Age</p><p>31</p></div><div><p>Foot</p><p>Right</p></div><div><p>Condition</p><p>B</p></div><span>Points<span>0</span><span>/ 64</span></span><button aria-pressed="false"><img alt="Booster off"></button><button aria-pressed="false"><img alt="Booster off"></button><div><div>70</div><div><p>Select a Manager</p></div></div>{visible}<div><div><h3>Skills</h3><button aria-pressed="false">Skill FX</button></div><div><div><button><span>Heading</span></button></div><div><button><span>Interception</span></button></div></div></div></main>'''+embed(dict(player=dict(id=P,playerId=P,name="Reference Player",position="CB",overallRating=85,height=190,weight=94,age=31,preferredFoot="Right"),baseStats={k:70 for k in embedded_keys},playerSkills=["heading","interception"]))+"</body></html>"
snapshot=dict(player_id=P,source_url=f"https://efhub.com/players/{P}",checked_date="2026-12-26",build_mode="smart",display_ovr=106,display_role="CB",heading="Reference Player",level=None,max_level=33,points_used=64,points_total=64,allocations={k:i for i,k in enumerate("shooting passing dribbling dexterity lower_body_strength aerial_strength defending gk1 gk2 gk3".split())},manager_name="Fixture manager",manager_rating=90,manager_playstyle=None,manager_proficiencies={"Possession Game":90},boosters=[{"label":"Synthetic Boost +3","enabled":None}],skill_fx_on=None,condition="B",stamina_percent=70,stats={k:80 for k in keys},stat_bonuses={"attacking_awareness":4},listed_skills="Heading; Interception")
with tempfile.TemporaryDirectory(prefix="eg-native-browser-research-") as tmp:
 d=pathlib.Path(tmp);h=d/"synthetic_helper.py";log=d/"calls.jsonl"
 pages={"/robots.txt":"User-agent: *\nContent-Signal: search=yes,ai-train=no,use=reference\nAllow: /\nCrawl-delay: 5\n",f"/tier-list/community/{T}":tier,f"/players/{P}":player}
 h.write_text("import argparse,json,time,os\np=argparse.ArgumentParser();p.add_argument('--path');p.add_argument('--smart',action='store_true');a=p.parse_args()\n"+f"pages={pages!r};snap={snapshot!r}\n"+f"with open({str(log)!r},'a') as f:f.write(json.dumps([a.path,a.smart,time.monotonic()])+chr(10))\n"+f"assert 'EG_TEST_SECRET_SENTINEL' not in os.environ\nprint(json.dumps(dict(page=pages[a.path],snapshot=snap if a.smart else None)))\n")
 app=subprocess.Popen([BIN],env=dict(os.environ,EG_DATA=str(d/"data"),EG_PORT=PORT,EG_ENABLE_EFHUB_BROWSER_RESEARCH="1",EG_EFHUB_BROWSER_RESEARCH_HELPER=str(h),EG_TEST_SECRET_SENTINEL="not for helpers"),stdout=subprocess.DEVNULL)
 def state():return json.load(urllib.request.urlopen(BASE+"/api/state",timeout=10))
 try:
  for _ in range(100):
   try:initial=state();break
   except OSError:time.sleep(.1)
  else:raise AssertionError("server startup failed")
  with sync_playwright() as pw:
   b=pw.chromium.launch(headless=True,executable_path=os.environ.get("EG_CHROMIUM","/tmp/chromium"),args=["--no-sandbox","--disable-dev-shm-usage","--single-process"])
   page=b.new_page(viewport={"width":1366,"height":768})
   errors=[];network=[]
   page.on("pageerror",lambda e:errors.append(str(e)));page.on("request",lambda r:network.append(r.url) if not r.url.startswith(BASE) else None)
   page.goto(BASE);page.wait_for_selector("#assetGrid .asset-card");page.locator("#provider").select_option("local");page.locator("#localDesign").select_option("sports")
   page.wait_for_selector("#sportsDatasetDialog[open]");page.locator("#sportsResearchInput").fill(URL)
   page.locator("#sportsResearchBrowserSmart").click()
   page.wait_for_function("document.querySelector('#sportsResearchStatus').textContent.includes('Review all base facts')",timeout=45000)
   dataset=json.loads(page.locator("#sportsDatasetInput").input_value())
   assert dataset["cards"][0]["base_ovr"]==85 and dataset["cards"][0]["attacking_awareness"]==70
   snap=dataset["trained_builds"][P]
   assert snap["display_ovr"]==106 and snap["stats"]["attacking_awareness"]==80 and snap["stat_bonuses"]["attacking_awareness"]==4
   assert page.locator("#sportsBuildMode").input_value()=="smart"
   assert state()["project"]==initial["project"]
   calls=[json.loads(l) for l in log.read_text().splitlines()]
   assert [(a,b) for a,b,_ in calls]==[("/robots.txt",False),(f"/tier-list/community/{T}",False),(f"/players/{P}",True)],calls
   assert all(y[2]-x[2]>=4.99 for x,y in zip(calls,calls[1:])),calls
   page.locator("#sportsApplyDataset").click();assert state()["project"]==initial["project"]
   page.locator("#brief").fill("Synthetic observed Smart card analysis fixture")
   page.locator("#run").click()
   page.wait_for_function("!document.querySelector('#run').disabled && document.querySelectorAll('.clip').length>=3",timeout=60000)
   final=state()["project"]
   assert final["sports_build_mode"]=="smart" and final["sports_dataset"]==dataset
   assert not network and not errors,(network,errors)
   b.close()
  print("PASS native browser Smart orchestration: explicit installed synthetic helper, robots + exact campaign/card, >=5s pacing, base unchanged, observed trained snapshot typed, review then Apply/Generate, no external browser traffic")
 finally:app.terminate();app.wait(timeout=10)
