"""Actual Chromium test of local Data Story input/review with mocked project state."""
import json,os
from pathlib import Path
from playwright.sync_api import sync_playwright
web=Path(__file__).resolve().parents[1]/'web'
fixture='''<!doctype html><html><head><link rel="stylesheet" href="/style.css"></head><body>
<div><select id="provider"><option value="local">Local</option><option value="external">External</option></select>
<select id="localDesign"><option value="classic">Classic</option></select></div>
<label><input id="shareLabels" type="checkbox">Share labels</label><button id="run">Generate</button><button id="refine">Refine</button>
<button id="skillsButton">Skills</button><label><input id="skillsShare" type="checkbox">Share</label><button id="findWebMedia">Web</button><button id="audioRolesButton">Audio</button>
<input id="factAutoNarrate" type="checkbox"></body></html>'''
story={'title':'Fictional workshop','metric':'Completed units','unit':'units','as_of':'Synthetic test','rows':[
 {'label':'Alpha','value':120.25,'source_title':'Original fixture A','source_url':'https://www.iana.org/domains/reserved'},
 {'label':'Beta','value':30,'source_title':'Original fixture B'},
 {'label':'Gamma','value':0,'source_title':'Original fixture C'}]}
assertions=0
with sync_playwright() as pw:
    opts={'args':['--no-sandbox','--disable-dev-shm-usage']}
    if os.environ.get('EG_CHROMIUM'):opts['executable_path']=os.environ['EG_CHROMIUM']
    browser=pw.chromium.launch(**opts);page=browser.new_page(viewport={'width':1280,'height':800})
    requested=[]
    def serve(route):
        url=route.request.url;requested.append(url)
        if url.endswith('.mjs'):
            route.fulfill(path=str(web/url.rsplit('/',1)[-1]),content_type='text/javascript')
        elif url.endswith('.css'):
            route.fulfill(path=str(web/'style.css'),content_type='text/css')
        else:route.fulfill(body=fixture,content_type='text/html')
    page.route('http://data-story.test/**',serve)
    page.route('https://**',lambda route: route.abort())
    page.goto('http://data-story.test/')
    page.evaluate("""async()=>{window.D=await import('./data-story.mjs');window.V=await import('./voiceover.mjs');window.projectKey='p';window.project={revision:2,width:1080,height:1920};window.calls=[];window.context=()=>({project,projectId:projectKey,blocked:false});window.sync=()=>{for(const id of ['run','refine','skillsButton','findWebMedia','audioRolesButton'])document.getElementById(id).disabled=false;D.syncDataStory();V.syncAutoNarrationControl(false)};D.initDataStory({getContext:context,changed:sync,generate:async(title)=>calls.push({title,payload:D.dataStoryPayload()})});V.setAutoNarrationAvailable(true);sync()}""")
    assert page.locator('#dataStoryButton').is_hidden()
    page.select_option('#localDesign','data_story')
    assert page.locator('#dataStoryButton').is_visible() and page.locator('#run').is_disabled()
    assert page.locator('#shareLabels').is_disabled() and page.locator('#skillsButton').is_disabled()
    page.click('#dataStoryButton');assert page.locator('#dataStoryDialog').is_visible()
    assert page.locator('#dataStoryRows .data-story-row').count()==2
    page.click('#dataStoryAdd')
    assert page.locator('#dataStoryRows .data-story-row').count()==3
    page.locator('.data-row-remove').last.click()
    assert page.locator('.data-story-row').count()==2
    page.click('#dataStorySample')
    assert 'synthetic' in page.locator('#dataStorySummary').inner_text().lower()
    assert not page.locator('#dataStoryReview').is_checked()
    page.locator('#dataStoryImport').set_input_files({'name':'story.json','mimeType':'application/json','buffer':json.dumps(story).encode()})
    page.wait_for_function("document.getElementById('dataStoryTitle').value==='Fictional workshop'")
    assert page.locator('.data-story-row').count()==3
    assert page.locator('.data-row-value').nth(0).input_value()=='120.25'
    assert '120.25 units' in page.locator('#dataStorySummary').inner_text()
    assert 'https://www.iana.org/domains/reserved' in page.locator('#dataStorySummary').inner_text()
    assert not page.locator('#dataStoryReview').is_checked() and page.locator('#dataStoryGenerate').is_disabled()
    page.check('#dataStoryReview')
    assert page.locator('#run').is_enabled() and page.locator('#dataStoryGenerate').is_enabled() and page.locator('#dataAutoNarrate').is_enabled()
    expected={'data_story':story,'data_story_confirmed':True,'data_story_project_id':'p','data_story_revision':2}
    assert page.evaluate('D.dataStoryPayload()')==expected
    page.check('#dataAutoNarrate')
    page.locator('.data-row-value').first.fill('123.5')
    assert not page.locator('#dataStoryReview').is_checked() and not page.locator('#dataAutoNarrate').is_checked()
    assert page.locator('#run').is_disabled()
    page.locator('.data-row-value').first.fill('120.25')
    page.check('#dataStoryReview');page.evaluate('project.revision++;sync()')
    assert not page.locator('#dataStoryReview').is_checked() and page.locator('#run').is_disabled()
    page.check('#dataStoryReview');assert page.evaluate('D.dataStoryPayload().data_story_revision')==3
    page.locator('#dataStoryImport').set_input_files({'name':'invalid.json','mimeType':'application/json','buffer':b'{"title":"Invalid"}'})
    page.wait_for_function("document.getElementById('dataStoryStatus').textContent.includes('Could not import JSON')")
    assert not page.locator('#dataStoryReview').is_checked()
    page.locator('#dataStoryImport').set_input_files({'name':'story.json','mimeType':'application/json','buffer':json.dumps(story).encode()})
    page.wait_for_function("!document.getElementById('dataStoryStatus').textContent.includes('Could not import JSON')")
    page.check('#dataStoryReview')
    page.click('#dataStoryGenerate')
    assert page.evaluate('calls[0].payload')=={**expected,'data_story_revision':3}
    assert page.locator('#dataStoryDialog').is_hidden()
    page.evaluate('projectKey="other";project={revision:1,width:1080,height:1920};sync()')
    assert page.locator('#run').is_disabled()
    page.click('#dataStoryButton');assert page.locator('#dataStoryTitle').input_value()==''
    page.click('#dataStoryClose')
    page.evaluate('(s)=>{projectKey="saved";project={revision:5,width:1080,height:1920,data_story:s};sync()}',story)
    page.click('#dataStoryButton')
    assert page.locator('#dataStoryTitle').input_value()==story['title'] and not page.locator('#dataStoryReview').is_checked()
    assert page.locator('#refine').is_disabled() and page.locator('#run').is_disabled()
    page.evaluate('project.width=1920;project.height=1080;project.revision++;sync()')
    assert page.locator('#dataStoryOrientation').is_visible() and page.locator('#dataStoryReview').is_disabled()
    page.click('#dataStoryClose');page.select_option('#provider','external')
    assert page.locator('#dataStoryButton').is_hidden() and page.evaluate('D.dataStoryPayload()') is None
    assert all(url.startswith('http://data-story.test/') for url in requested)
    browser.close()
print('Data Story browser assertions passed')
