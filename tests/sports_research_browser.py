"""Native authentication/bounds and real Sports modal research-review workflow.
The successful UI response is an explicitly synthetic fixture, not another
live crawl. The HTTP allowlist rejection cases make no network requests.
"""
import json,os,pathlib,subprocess,tempfile,time,urllib.error,urllib.request,uuid
from playwright.sync_api import sync_playwright

ROOT=pathlib.Path(__file__).resolve().parents[1]
BIN=os.environ.get("EG_TEST_BINARY",str(ROOT/"target/release/edit-genjutsu"))
PORT=os.environ.get("EG_TEST_PORT","17981");BASE=f"http://127.0.0.1:{PORT}"
TIER="https://efhub.com/tier-list/community/t39p4N8Qt9SCQb9zCJnI"
STATS="attacking_awareness ball_control dribbling tight_possession low_pass lofted_pass finishing heading set_piece_taking curl defensive_awareness defensive_engagement tackling aggression gk_awareness gk_catching gk_parrying gk_reflexes gk_reach speed acceleration kicking_power jumping physical_contact balance stamina".split()
card=dict(name="Reference Fixture",efhub_id="12345",role="CB",base_ovr=85,playstyle="The Destroyer",height_cm=190,weight_kg=85,age=29,foot="Right",live_condition="B",community_tier="S",listed_skills="Heading; Interception",url="https://efhub.com/players/12345")
card.update({k:70 for k in STATS})
dataset=dict(checked_date="2026-12-26",condition_note="Synthetic test fixture only. Zero progression points, both boosters off; base facts.",pack_url=TIER,community_submissions_observed=100,cards=[card])
with tempfile.TemporaryDirectory(prefix="eg-sports-research-") as tmp:
    app=subprocess.Popen([BIN],env=dict(os.environ,EG_DATA=tmp,EG_PORT=PORT),stdout=subprocess.DEVNULL)
    token=""
    def req(path,body=None,auth=True):
        headers={} if body is None else {"Content-Type":"application/json"}
        if body is not None and auth:headers["X-EG-Token"]=token
        return json.load(urllib.request.urlopen(urllib.request.Request(BASE+path,None if body is None else json.dumps(body).encode(),headers),timeout=10))
    def reject(path,body,code,auth=True):
        try:req(path,body,auth);raise AssertionError("expected rejection")
        except urllib.error.HTTPError as e:assert e.code==code,(e.code,e.read())
    def state():return req("/api/state")
    try:
        for _ in range(100):
            try:token=req("/api/session")["token"];break
            except OSError:time.sleep(.1)
        else:raise AssertionError("server failed to start")
        initial=state();ctx=dict(request_id=uuid.uuid4().hex,project_id=initial["project_id"],revision=initial["project"]["revision"])
        endpoint="/api/sports-research/efhub";cancel="/api/sports-research/cancel"
        reject(endpoint,dict(ctx,query=TIER),403,False)
        reject(cancel,ctx,403,False)
        for bad in ["https://evil.example/players/12345","http://efhub.com/players/12345","https://efhub.com/players/12345?token=fixture","1,2,3,4,5,6,7,8","12345,12345",TIER+",12345"]:
            reject(endpoint,dict(ctx,query=bad),400)
        reject(endpoint,dict(ctx,request_id="invalid",query=TIER),400)
        reject(endpoint,dict(ctx,revision=ctx["revision"]+1,query=TIER),409)
        reject(endpoint,dict(ctx,project_id="mismatch",query=TIER),409)
        assert req(cancel,ctx)=={"cancelled":False}
        assert state()["project"]==initial["project"]
        with sync_playwright() as pw:
            args=["--no-sandbox","--disable-dev-shm-usage","--disable-setuid-sandbox"]
            if os.environ.get("EG_TEST_SINGLE_PROCESS"):args.append("--single-process")
            opt={"headless":True,"args":args}
            if os.environ.get("EG_CHROMIUM"):opt["executable_path"]=os.environ["EG_CHROMIUM"]
            browser=pw.chromium.launch(**opt);page=browser.new_page(viewport={"width":1366,"height":768})
            errors=[];requests=[];outbound=[]
            page.on("pageerror",lambda e:errors.append(str(e)))
            page.on("request",lambda r:outbound.append(r.url) if not r.url.startswith(BASE) else None)
            def synthetic(route):
                body=route.request.post_data_json;requests.append(body)
                assert set(body)=={"request_id","project_id","revision","query"},body
                assert body["project_id"]==ctx["project_id"] and body["revision"]==ctx["revision"] and body["query"]==TIER
                assert len(body["request_id"])==32
                route.fulfill(status=200,content_type="application/json",body=json.dumps({"dataset":dataset,"project_id":body["project_id"],"revision":body["revision"],"source":"synthetic_ui_fixture"}))
            page.route("**/api/sports-research/efhub",synthetic)
            page.goto(BASE);page.wait_for_selector("#assetGrid .asset-card")
            page.locator("#provider").select_option("local");page.locator("#localDesign").select_option("sports")
            page.wait_for_selector("#sportsDatasetDialog[open]")
            page.locator("#sportsResearchInput").fill(TIER)
            page.locator("#sportsResearchFetch").click()
            page.wait_for_function("document.querySelector('#sportsResearchStatus').textContent.includes('Review all base facts')",timeout=15000)
            assert json.loads(page.locator("#sportsDatasetInput").input_value())==dataset
            assert state()["project"]==initial["project"],"research must not mutate"
            assert page.locator("#sportsDatasetDialog").is_visible(),"no automatic Apply"
            assert len(requests)==1
            # Explicit Apply selects the dataset, but no generation occurs yet.
            page.locator("#sportsApplyDataset").click()
            assert "1 base cards" in page.locator("#sportsDatasetButton").text_content()
            assert state()["project"]==initial["project"],"Apply is not Generate"
            page.locator("#brief").fill("Synthetic factual template test")
            page.locator("#run").click()
            page.wait_for_function("!document.querySelector('#run').disabled && document.querySelectorAll('.clip').length>=3",timeout=45000)
            final=state()["project"]
            assert final["sports_dataset"]==dataset
            assert not outbound,outbound
            assert not errors,errors
            browser.close()
        print("PASS: unauthenticated routes reject, unsafe/mixed/duplicate/oversize/stale scopes reject; synthetic research response fills actual Sports JSON; no automatic mutation/Apply/Generate; explicit native generation uses data")
    finally:app.terminate();app.wait(timeout=10)
