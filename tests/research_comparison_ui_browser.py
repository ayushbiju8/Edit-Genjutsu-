"""Actual Chromium review workflow; mocked acquisition and no external egress."""
import os
from pathlib import Path
from playwright.sync_api import sync_playwright
web=Path(__file__).resolve().parents[1]/'web'
fixture='''<html><head><link rel="stylesheet" href="/style.css"></head><body>
<div><select id="provider"><option value="local">Local</option><option value="external">External</option></select><select id="localDesign"><option value="classic">Classic</option></select></div>
<label><input id="shareLabels" type="checkbox">Share labels</label><button id="run">Generate</button><button id="refine">Refine</button>
<button id="skillsButton">Skills</button><label><input id="skillsShare" type="checkbox">Share</label><button id="findWebMedia">Web</button><button id="audioRolesButton">Audio</button></body></html>'''
with sync_playwright() as pw:
    opts={'args':['--no-sandbox','--single-process','--disable-dev-shm-usage'],'executable_path':os.environ['EG_CHROMIUM']}
    b=pw.chromium.launch(**opts);p=b.new_page(viewport={'width':1280,'height':900})
    requested=[]
    def serve(route):
        url=route.request.url;requested.append(url)
        if url.endswith('.mjs'):route.fulfill(path=str(web/url.rsplit('/',1)[-1]),content_type='text/javascript')
        elif url.endswith('.css'):route.fulfill(path=str(web/'style.css'),content_type='text/css')
        else:route.fulfill(body=fixture,content_type='text/html')
    p.route('http://comparison.test/**',serve);p.route('https://**',lambda route:route.abort());p.goto('http://comparison.test/')
    p.evaluate("""async()=>{window.C=await import('./research-comparison.mjs');window.V=await import('./voiceover.mjs');window.projectKey='p';window.project={revision:2,width:1080,height:1920};window.calls=[];window.generations=[];window.context=()=>({project,projectId:projectKey,blocked:false});
    window.sync=()=>{for(const id of ['run','refine','skillsButton','findWebMedia','audioRolesButton'])document.getElementById(id).disabled=false;C.syncResearchComparison();V.syncAutoNarrationControl(false)};
    window.api=async(url,body)=>{calls.push({url,body});return {review_id:'review',project_id:body.project_id,revision:body.revision,disclosure:'Reviewed Wikidata entries · not independently verified',comparisons:[{property_id:'P2048',metric:'Height',unit:'m',rows:body.entity_ids.map((id,i)=>({hundredths:1200+i,source:{entity_id:id,label:'Synthetic '+id,entity_revision:101,facts:[{property_id:'P2048',value:(12+i/100).toFixed(2),unit:'m',statement_id:id+'$abcdef01',reference_count:1}]}}))}]}};
    C.initResearchComparison({api,getContext:context,changed:sync,generate:async(title)=>generations.push({title,payload:C.researchComparisonPayload(),narrate:V.takeAutoNarrationIntent(false,false,true)})});V.setAutoNarrationAvailable(true);sync()}""")
    p.select_option('#localDesign','research_comparison')
    assert p.locator('#run').is_disabled() and p.locator('#shareLabels').is_disabled()
    p.click('#researchComparisonButton');assert p.locator('#comparisonLookup').is_disabled()
    p.locator('.comparison-qid').nth(0).fill('Q243');p.locator('.comparison-qid').nth(1).fill('Q42')
    assert p.locator('#comparisonLookup').is_disabled()
    p.check('#comparisonAuthorize');p.click('#comparisonLookup');p.wait_for_selector('input[name=comparison-property]')
    assert p.evaluate('calls[0]')=={'url':'/api/research-comparison/research','body':{'entity_ids':['Q243','Q42'],'authorized':True,'project_id':'p','revision':2}}
    assert not p.locator('input[name=comparison-property]').is_checked()
    p.locator('input[name=comparison-property]').check()
    assert '12.00 m' in p.locator('#comparisonDetails').inner_text() and 'Q243$abcdef01' in p.locator('#comparisonDetails').inner_text()
    assert p.locator('#comparisonGenerate').is_disabled()
    p.check('#comparisonReview');assert p.locator('#run').is_enabled() and p.locator('#comparisonAutoNarrate').is_enabled()
    p.check('#comparisonAutoNarrate')
    if os.environ.get('EG_COMPARISON_SCREENSHOT'):p.screenshot(path=os.environ['EG_COMPARISON_SCREENSHOT'])
    p.evaluate('project.revision++;sync()')
    assert not p.locator('#comparisonReview').is_checked() and not p.locator('#comparisonAutoNarrate').is_checked() and p.locator('#run').is_disabled()
    p.check('#comparisonAuthorize');p.click('#comparisonLookup')
    p.locator('input[name=comparison-property]').check();p.check('#comparisonReview');p.check('#comparisonAutoNarrate')
    p.click('#comparisonGenerate')
    assert p.evaluate('generations[0]')=={'title':'Height','payload':{'research_comparison_review_id':'review','research_comparison_property_id':'P2048','research_comparison_confirmed':True,'research_comparison_project_id':'p','research_comparison_revision':3},'narrate':True}
    assert not p.locator('#comparisonAutoNarrate').is_checked()
    p.evaluate('projectKey="saved";project={revision:8,width:1080,height:1920,research_comparison:{}};sync()')
    assert p.locator('#refine').is_disabled() and p.locator('#run').is_disabled()
    p.click('#researchComparisonButton');assert p.locator('.comparison-qid').first.input_value()==''
    p.click('#comparisonClose');p.select_option('#provider','external')
    assert p.locator('#researchComparisonButton').is_hidden() and p.evaluate('C.researchComparisonPayload()') is None
    assert all(url.startswith('http://comparison.test/') for url in requested)
    b.close()
print('Research Comparison UI assertions passed.')
