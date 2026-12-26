"""Chromium fact+photo orchestration regression with mocked local API.
The API is synthetic; live licensing, import, scope and export are separate QA.
"""
import os,pathlib,threading,json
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
  b=p.chromium.launch(**opt);results=[];page=b.new_page()
  for mode in ["same","changed","no-results","import-failure","entity-missing"]:
   page.goto(f"http://127.0.0.1:{server.server_port}/motion.mjs")
   page.evaluate("""async mode=>{
     document.body.innerHTML='<div><select id="provider"><option value="local">Local</option></select><select id="localDesign"><option value="classic">Classic</option></select></div>';
     window.research=await import('/topic-research.mjs');window.calls=[];window.generated=[];window.rev=1;window.assets=[];window.notice=[];
     const candidate={id:'candidate1',entity_id:'Q123',label:'Synthetic place',description:'Public place',source_url:'https://www.wikidata.org/wiki/Q123'};
     const fact={id:'fact_1',property_id:'P1082',label:'Population',value:'100',source_url:'https://www.wikidata.org/wiki/Q123#P1082',reference_count:1,reference_urls:['https://example.org/ref'],statement_id:'Q123$example',rank:'normal',value_kind:'quantity'};
     research.initTopicResearch({getContext:()=>({project:{revision:rev,assets},projectId:'p1',blocked:false}),changed:()=>{},notice:m=>notice.push(m),
      refresh:async()=>{rev=2;assets=[{id:'photo-c',kind:'image',source:{page:'https://commons.wikimedia.org/wiki/File:Example.jpg'}},{id:'photo-a',kind:'image',source:{page:'https://commons.wikimedia.org/wiki/File:Example2.jpg'}}];research.syncTopicResearch()},
      api:async(url,body)=>{
       calls.push([url,body]);
       if(url==='/api/sources/search')return {search_id:'photos',candidates:[{id:'a'},{id:'b'},{id:'c'}],recommended_ids:mode==='no-results'?[]:['c','untrusted','c','a']};
       if(url==='/api/sources/import'){if(mode==='import-failure')throw Error('Native import failed');return {revision:2,assets:[{id:'photo-c'},{id:'photo-a'}]};}
       if(url.endsWith('/search')){
        const a=rev===1?candidate:{...candidate,id:'candidate2',...(mode==='entity-missing'?{entity_id:'Q999'}:{})};
        return {search_id:'s'+rev,project_id:'p1',revision:rev,candidates:[a],exact_match_id:a.id};
       }
       return {project_id:'p1',revision:rev,fact_pack:{id:'pack'+rev,topic:rev===1?'First query':'Synthetic place',entity_id:'Q123',label:'Synthetic place',source_url:candidate.source_url,entity_revision:mode==='changed'&&rev===2?56:55,license:'CC0',retrieved_unix_seconds:rev,facts:[{...fact,value:mode==='changed'&&rev===2?'101':'100'}]}};
      },generate:async(label,id,ids)=>generated.push({label,id,ids,selected:research.factPackForGeneration(),narrate:document.querySelector('#factAutoNarrate').checked})});
     document.querySelector('#factAutoNarrate').disabled=false;
   }""",mode)
   page.locator("#localDesign").select_option("fact_explainer")
   page.locator("#topicResearchButton").click()
   page.locator("#topicResearchQuery").fill("First query")
   page.locator("#topicResearchAuthorize").check()
   page.locator("#topicResearchSearch").click()
   page.locator("#topicResearchReview").wait_for()
   page.locator("#topicResearchReview").check()
   page.locator("#topicResearchPhotos").check()
   page.locator("#factAutoNarrate").check()
   page.locator("#topicResearchGenerate").click()
   if mode in ["same","no-results"]:
    page.wait_for_function("generated.length===1")
    g=page.evaluate("generated[0]")
    assert g["id"]==g["selected"]==("pack2" if mode=="same" else "pack1")
    assert g["ids"]==(["photo-c","photo-a"] if mode=="same" else None)
    assert g["narrate"] is True
    if mode=="no-results":assert page.evaluate("notice.length") == 1
   elif mode=="changed":
    page.wait_for_function("document.querySelector('#topicResearchStatus').textContent.includes('snapshot changed')")
    assert page.evaluate("generated.length")==0 and not page.locator("#topicResearchReview").is_checked()
    assert page.locator("#topicResearchFacts").inner_text().find("101")>=0
    assert not page.locator("#factAutoNarrate").is_checked()
    page.locator("#topicResearchReview").check()
    page.locator("#topicResearchGenerate").click()
    page.wait_for_function("generated.length===1")
    assert page.evaluate("generated[0].ids")==["photo-c","photo-a"]
   else:
    page.wait_for_function("document.querySelector('#topicResearchStatus').textContent.includes('No edit generated')")
    assert page.evaluate("generated.length")==0
   calls=page.evaluate("calls")
   searches=[x for x in calls if x[0]=="/api/sources/search"]
   assert len(searches)==1 and searches[0][1]["query"]=="Synthetic place"
   imports=[x for x in calls if x[0]=="/api/sources/import"]
   assert len(imports)==(0 if mode=="no-results" else 1)
   if imports:assert imports[0][1]["ids"]==["c","a"] and imports[0][1]["revision"]==1
   refreshed=[x for x in calls if x[0]=="/api/topic-research/resolve" and x[1]["revision"]==2]
   assert len(refreshed)==(1 if mode in ["same","changed"] else 0)
   results.append({"mode":mode,"generated":page.evaluate("generated.length"),"calls":len(calls)})
   # Keep one context in single-process Chromium.
  b.close()
 print(json.dumps({"status":"PASS","results":results}))
finally:server.shutdown()
