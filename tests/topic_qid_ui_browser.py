"""Actual Chromium explicit-QID research UI using a synthetic local API.
Native fixed-provider transport and revision guards are tested in Rust.
"""
import json, os, pathlib, threading
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from playwright.sync_api import sync_playwright
ROOT=pathlib.Path(__file__).resolve().parents[1]
class Quiet(SimpleHTTPRequestHandler):
 def log_message(self,*args):pass
server=ThreadingHTTPServer(("127.0.0.1",0),partial(Quiet,directory=str(ROOT/"web")))
threading.Thread(target=server.serve_forever,daemon=True).start()
try:
 with sync_playwright() as p:
  options=dict(headless=True,args=["--no-sandbox","--disable-dev-shm-usage","--single-process"])
  if os.environ.get("EG_CHROMIUM"):options["executable_path"]=os.environ["EG_CHROMIUM"]
  b=p.chromium.launch(**options);page=b.new_page();errors=[];page.on("pageerror",lambda e:errors.append(str(e)))
  page.goto(f"http://127.0.0.1:{server.server_port}/motion.mjs")
  page.evaluate("""async()=>{
   document.body.innerHTML='<div><select id="provider"><option value="local">Local</option></select><select id="localDesign"><option value="classic">Classic</option></select></div>';
   window.research=await import('/topic-research.mjs');window.calls=[];window.generated=[];window.rev=1;window.assets=[];
   const candidate={entity_id:'Q243',label:'Synthetic fixture landmark',description:'Actual public identity field fixture, not a fact',source_url:'https://www.wikidata.org/wiki/Q243'};
   const fact={id:'fact_1',property_id:'P2048',label:'Height',value:'12',unit:'m',source_url:'https://www.wikidata.org/wiki/Q243#P2048',reference_count:1};
   research.initTopicResearch({getContext:()=>({project:{revision:rev,assets},projectId:'p1',blocked:false}),changed:()=>{},
    refresh:async()=>{rev=2;assets=[{id:'photo1',kind:'image',source:{page:'https://commons.wikimedia.org/wiki/File:Example.jpg'}}];research.syncTopicResearch()},
    api:async(url,body)=>{
     calls.push([url,body]);
     if(url==='/api/topic-research/search'){
      if(!body.exact_qid)throw Error('Wikidata reported an API error; no automatic retry');
      if(body.topic!=='Q243')throw Error('Wikidata item missing or different; verify the exact QID');
      return {search_id:'search'+rev,project_id:'p1',revision:rev,candidates:[{...candidate,id:'candidate'+rev}],exact_match_id:null};
     }
     if(url==='/api/topic-research/resolve')return {project_id:'p1',revision:rev,fact_pack:{id:'pack'+rev,topic:'Q243',label:candidate.label,entity_id:'Q243',entity_revision:55,source_url:candidate.source_url,license:'CC0',facts:[fact]}};
     if(url==='/api/sources/search')return {search_id:'sphotos',candidates:[{id:'eligible'}],recommended_ids:['eligible']};
     if(url==='/api/sources/import')return {revision:2,assets:[{id:'photo1'}]};
     throw Error('Unexpected request');
    },generate:async(label,id,ids)=>generated.push([label,id,ids,research.factPackForGeneration()])});
  }""")
  page.locator("#localDesign").select_option("fact_explainer")
  page.locator("#topicResearchButton").click()
  page.locator("#topicResearchQuery").fill("Public fixture name")
  page.locator("#topicResearchAuthorize").check()
  page.locator("#topicResearchSearch").click()
  page.wait_for_function("document.querySelector('#topicResearchStatus').textContent.includes('choose Exact Wikidata QID')")
  assert page.evaluate("calls.length")==1
  assert page.evaluate("calls[0][1].exact_qid===undefined")
  page.locator("#topicResearchMode").select_option("qid")
  assert not page.locator("#topicResearchAuthorize").is_checked()
  assert page.locator("#topicResearchQuery").input_value()==""
  page.locator("#topicResearchQuery").fill("Q01")
  page.locator("#topicResearchAuthorize").check()
  assert page.locator("#topicResearchSearch").is_disabled()
  assert page.evaluate("calls.length")==1
  page.locator("#topicResearchQuery").fill("Q999")
  assert not page.locator("#topicResearchAuthorize").is_checked()
  page.locator("#topicResearchAuthorize").check()
  page.locator("#topicResearchSearch").click()
  page.wait_for_function("document.querySelector('#topicResearchStatus').textContent.includes('item missing')")
  assert page.evaluate("calls.length")==2
  page.locator("#topicResearchQuery").fill("Q243")
  assert page.locator("#topicResearchSearch").is_disabled()
  page.locator("#topicResearchAuthorize").check()
  page.locator("#topicResearchSearch").click()
  radio=page.locator('[name="topic-candidate"][value="candidate1"]');radio.wait_for()
  assert not radio.is_checked()
  assert page.locator("#topicResearchResolve").is_disabled()
  assert page.evaluate("calls.length")==3
  assert page.evaluate("calls[2][1]")==dict(topic="Q243",exact_qid=True,authorized=True,project_id="p1",revision=1)
  assert "Synthetic fixture landmark · Q243" in page.locator("#topicResearchCandidates").inner_text()
  radio.check();page.locator("#topicResearchResolve").click()
  page.locator("#topicResearchReview").wait_for()
  assert page.locator("#topicResearchGenerate").is_disabled()
  assert "12 m" in page.locator("#topicResearchFacts").inner_text()
  page.locator("#topicResearchReview").check()
  page.locator("#topicResearchPhotos").check()
  page.locator("#topicResearchGenerate").click()
  page.wait_for_function("generated.length===1")
  assert page.evaluate("generated[0]")==["Synthetic fixture landmark","pack2",["photo1"],"pack2"]
  rebind=page.evaluate("calls.filter(x=>x[0]==='/api/topic-research/search'&&x[1].revision===2)")
  assert rebind==[["/api/topic-research/search",dict(topic="Q243",exact_qid=True,authorized=True,project_id="p1",revision=2)]]
  assert page.locator("#topicResearchMode").input_value()=="qid"
  assert page.locator("#topicResearchQuery").input_value()=="Q243"
  page.evaluate("rev=3;research.syncTopicResearch()")
  assert page.locator("#topicResearchMode").input_value()=="name"
  assert page.locator("#topicResearchGenerate").is_disabled()
  assert not page.locator("#topicResearchAuthorize").is_checked()
  assert not errors,errors
  b.close()
 print(json.dumps({"status":"PASS","scope":"explicit recovery after name-search error, QID input validation, no retries/fallback, explicit candidate and fact review, exact-QID revision rebind for photos, stale reset"}))
finally:server.shutdown()
