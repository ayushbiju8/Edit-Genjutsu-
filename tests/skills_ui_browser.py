"""Local Chromium UI contract test, no external model or actual user skill."""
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
  b=p.chromium.launch(**opt);page=b.new_page()
  page.goto(f"http://127.0.0.1:{server.server_port}/motion.mjs")
  page.evaluate("""async()=>{
   document.body.replaceChildren();
   document.body.innerHTML='<div class="brief"><div class="panelhead"></div><select id="provider"><option value="local">Local</option><option value="freellm">FreeLLMAPI</option><option value="antigravity">Antigravity</option></select><div class="run-controls"></div></div><form id="revisionForm"><select id="revisionProvider"><option value="local">Local</option><option value="freellm">FreeLLMAPI</option></select><div class="dialog-actions"></div></form>';
   window.skillui=await import('/skills.mjs');window.calls=[];window.pkey='a';
   const sample={id:'a1',name:'editing-style',description:'Synthetic skill',revision:1,hash:'fakehash',files:[]};
   let items=[sample];
   skillui.initSkills({getContext:()=>({projectId:pkey,blocked:false}),changed:()=>{},api:async(url,payload,method,type)=>{
    calls.push([url,payload instanceof FormData?{file:payload.get('file').name,authorized:payload.get('authorized')}:payload,method,type]);
    if(url==='/api/skills/detail')return {skill:{...sample,markdown:'<img src=x onerror=alert(1)>',resources:[]}};
    if(url==='/api/skills/import'){items=[...items,{...sample,id:'b2',name:'imported',hash:'newhash'}];}
    return {skills:items,library_revision:1};
   }});
  }""")
  page.locator("#skillsButton").click()
  page.locator('[data-review-skill="a1"]').click()
  assert page.locator("#skillsPreview pre").inner_text()=='<img src=x onerror=alert(1)>'
  assert page.locator("#skillsPreview img").count()==0
  page.locator('[data-skill-id="a1"]').check()
  page.locator("#skillsClose").click()
  assert page.locator("#skillsShare").is_disabled()
  page.locator("#provider").select_option("freellm")
  page.locator("#skillsShare").check()
  result=page.evaluate("skillui.skillsPayload('freellm')")
  assert result=={"skill_selections":[{"id":"a1","revision":1,"hash":"fakehash"}],"share_skills":True}
  assert not page.locator("#skillsShare").is_checked()
  page.locator("#skillsShare").check()
  page.locator("#provider").select_option("antigravity")
  assert not page.locator("#skillsShare").is_checked() and page.locator("#skillsShare").is_disabled()
  page.locator("#skillsButton").click()
  page.locator("#skillsFile").set_input_files({"name":"SKILL.md","mimeType":"text/plain","buffer":b"synthetic"})
  assert page.locator("#skillsImport").is_disabled()
  page.locator("#skillsImportConsent").check()
  page.locator("#skillsImport").click()
  page.locator('[data-skill-id="b2"]').wait_for()
  page.locator("#skillsZip").set_input_files({"name":"test.zip","mimeType":"application/zip","buffer":b"fixture archive bytes"})
  assert page.locator("#skillsImport").is_disabled()
  page.locator("#skillsImportConsent").check()
  page.locator("#skillsImport").click()
  page.wait_for_function("calls.some(x=>x[0]==='/api/skills/import-zip')")
  page.locator("#skillsClose").click()
  page.evaluate("pkey='b';skillui.syncSkills()")
  assert page.locator("#skillsButton").inner_text()=='Skills'
  assert page.evaluate("skillui.skillsPayload('local')")=={}
  calls=page.evaluate("calls")
  assert any(x[0]=='/api/skills/import' and x[1]['authorized'] is True for x in calls)
  assert any(x[0]=='/api/skills/import-zip' and x[1]=={'file':'test.zip','authorized':'true'} and x[3] is None for x in calls)
  b.close()
 print(json.dumps({"status":"PASS","scope":"mock local UI: text-only review, consent/reset, local/Antigravity gating, markdown/ZIP form and project reset"}))
finally:server.shutdown()
