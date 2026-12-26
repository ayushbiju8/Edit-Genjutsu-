"""Direct Chromium research UI proof with synthetic public data, not native network."""
import json,os,pathlib,threading
from functools import partial
from http.server import SimpleHTTPRequestHandler,ThreadingHTTPServer
from playwright.sync_api import sync_playwright
ROOT=pathlib.Path(__file__).resolve().parents[1]
class Quiet(SimpleHTTPRequestHandler):
 def log_message(self,*args):pass
server=ThreadingHTTPServer(("127.0.0.1",0),partial(Quiet,directory=str(ROOT/"web")))
threading.Thread(target=server.serve_forever,daemon=True).start()
try:
 with sync_playwright() as p:
  opt=dict(headless=True,args=["--no-sandbox","--disable-dev-shm-usage","--single-process"])
  if os.environ.get("EG_CHROMIUM"):opt["executable_path"]=os.environ["EG_CHROMIUM"]
  b=p.chromium.launch(**opt);page=b.new_page()
  page.goto(f"http://127.0.0.1:{server.server_port}/motion.mjs")
  page.evaluate("""async()=>{
    document.body.innerHTML='<div><select id="provider"><option value="local">Local</option><option value="freellm">External</option></select><select id="localDesign"><option value="classic">Classic</option></select></div>';
    window.research=await import('/topic-research.mjs');window.calls=[];window.generated=[];window.rev=1;window.pkey='p1';
    const a={id:'a',entity_id:'Q123',label:'Synthetic place',description:'<img src=x onerror=alert(1)>',source_url:'https://www.wikidata.org/wiki/Q123'};
    const b={id:'b',entity_id:'Q124',label:'Second place',description:'Another location',source_url:'javascript:alert(1)'};
    research.initTopicResearch({getContext:()=>({project:{revision:rev},projectId:pkey,blocked:false}),changed:()=>{},api:async(url,body)=>{
      calls.push([url,body]);if(url.endsWith('/search'))return {search_id:'search1',project_id:pkey,revision:rev,candidates:[a,b],...(body.topic==='Exact'?{exact_match_id:'a'}:{})};
      return {project_id:pkey,revision:rev,fact_pack:{id:'pack1',topic:'Synthetic',label:body.candidate_id==='b'?'Second place':'Synthetic place',entity_id:'Q123',source_url:a.source_url,entity_revision:55,license:'CC0',facts:[{id:'f1',property_id:'P1082',label:'Population',value:'12345',source_url:a.source_url,reference_count:1}]}};
    },generate:async(label,id)=>{generated.push([label,id,research.factPackForGeneration()])}});
  }""")
  page.locator("#localDesign").select_option("fact_explainer")
  page.locator("#topicResearchButton").click()
  page.locator("#topicResearchQuery").fill("Ambiguous")
  assert page.locator("#topicResearchSearch").is_disabled()
  page.locator("#topicResearchAuthorize").check()
  page.locator("#topicResearchSearch").click()
  page.locator('[name="topic-candidate"][value="b"]').wait_for()
  assert page.locator("#topicResearchResolve").is_disabled()
  assert page.locator("#topicResearchGenerate").is_disabled()
  assert page.locator("#topicResearchCandidates img").count()==0
  assert page.locator("#topicResearchCandidates a[href]").count()==1
  assert page.evaluate("calls.length")==1
  page.locator('[name="topic-candidate"][value="b"]').check()
  page.locator("#topicResearchResolve").click()
  page.locator("#topicResearchReview").wait_for()
  assert page.locator("#topicResearchFacts").inner_text().find("12345")>=0
  assert page.locator("#topicResearchGenerate").is_disabled()
  page.locator("#topicResearchReview").check()
  page.locator("#topicResearchGenerate").click()
  assert page.evaluate("generated")==[["Second place","pack1","pack1"]]
  page.locator("#topicResearchButton").click()
  page.locator("#topicResearchQuery").fill("Exact")
  assert page.locator("#topicResearchSearch").is_disabled()
  page.locator("#topicResearchAuthorize").check()
  page.locator("#topicResearchSearch").click()
  page.locator("#topicResearchReview").wait_for()
  assert page.evaluate("calls.at(-1)[1].candidate_id")=="a"
  page.locator("#topicResearchReview").check()
  assert not page.locator("#topicResearchGenerate").is_disabled()
  page.evaluate("rev=2;research.syncTopicResearch()")
  assert page.locator("#topicResearchGenerate").is_disabled()
  assert page.locator("#topicResearchFacts").inner_text()==""
  assert not page.locator("#topicResearchAuthorize").is_checked()
  b.close()
 print(json.dumps({"status":"PASS","scope":"explicit public query, ambiguous selection, automatic exact match, plain text review/links, explicit Generate, stale revision reset"}))
finally:server.shutdown()
