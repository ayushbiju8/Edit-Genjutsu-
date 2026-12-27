"""Actual Chromium modal fixture; all request routes mocked local."""
import io,os
from pathlib import Path
from PIL import Image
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
    pic=io.BytesIO();Image.new('RGB',(160,90),'purple').save(pic,'JPEG')
    def serve(route):
        url=route.request.url;requested.append(url)
        if url.endswith('.mjs'):route.fulfill(path=str(web/url.rsplit('/',1)[-1]),content_type='text/javascript')
        elif url.endswith('.css'):route.fulfill(path=str(web/'style.css'),content_type='text/css')
        elif '/media/' in url:route.fulfill(body=pic.getvalue(),content_type='image/jpeg')
        else:route.fulfill(body=fixture,content_type='text/html')
    p.route('http://images.test/**',serve);p.route('https://**',lambda route:route.abort())
    p.goto('http://images.test/')
    p.evaluate("""async()=>{window.D=await import('./data-story.mjs');window.V=await import('./voiceover.mjs');window.projectKey='p';
    window.img=n=>({id:String(n).padStart(32,'0'),name:'Synthetic swatch '+n,kind:'image',url:'/media/'+String(n).padStart(32,'0')+'.jpg'});
    window.project={revision:2,width:1080,height:1920,assets:[img(1),img(2),{...img(3),url:'https://example.com/remote.jpg'}]};window.calls=[];window.context=()=>({project,projectId:projectKey,blocked:false});
    window.sync=()=>{for(const id of ['run','refine','skillsButton','findWebMedia','audioRolesButton'])document.getElementById(id).disabled=false;D.syncDataStory();V.syncAutoNarrationControl(false)};
    D.initDataStory({getContext:context,changed:sync,generate:async(title)=>calls.push({title,payload:D.dataStoryPayload()})});V.setAutoNarrationAvailable(true);sync()}""")
    p.select_option('#localDesign','data_story');p.click('#dataStoryButton');p.click('#dataStorySample')
    assert p.locator('.data-story-image-select').count()==3
    choice=p.locator('.data-story-image-select')
    assert choice.first.locator('option').count()==3 # none + two local items, not remote
    assert p.locator('#dataStoryImagesReview').is_disabled()
    p.check('#dataStoryReview');assert p.locator('#run').is_enabled()
    id1=f'{1:032d}';id2=f'{2:032d}'
    choice.nth(0).select_option(id1)
    assert not p.locator('#dataStoryReview').is_checked()
    assert p.locator('#run').is_disabled()
    assert choice.nth(1).locator(f'option[value="{id1}"]').evaluate('e=>e.disabled')
    choice.nth(1).select_option(id2)
    p.check('#dataStoryReview');assert p.locator('#run').is_disabled()
    p.check('#dataStoryImagesReview');assert p.locator('#run').is_enabled()
    p.wait_for_function("document.querySelectorAll('.data-story-image-thumb')[1].naturalWidth===160")
    assert p.evaluate('D.dataStoryPayload().data_story_images')==[{'row_index':0,'asset_id':id1},{'row_index':1,'asset_id':id2}]
    assert p.evaluate('D.dataStoryPayload().data_story_images_confirmed')
    if os.environ.get('EG_IMAGE_UI_SCREENSHOT'):p.screenshot(path=os.environ['EG_IMAGE_UI_SCREENSHOT'])
    p.locator('.data-row-value').first.fill('121')
    assert not p.locator('#dataStoryReview').is_checked() and not p.locator('#dataStoryImagesReview').is_checked()
    assert choice.first.input_value()==''
    choice.first.select_option(id1);p.check('#dataStoryImagesReview');p.check('#dataStoryReview')
    p.evaluate('project.revision++;sync()')
    assert choice.first.input_value()=='' and p.locator('#run').is_disabled()
    p.check('#dataStoryReview')
    assert 'data_story_images' not in p.evaluate('D.dataStoryPayload()')
    choice.first.select_option(id1);p.check('#dataStoryImagesReview');p.check('#dataStoryReview')
    p.click('#dataStoryGenerate')
    assert p.evaluate('calls[0].payload.data_story_images')==[{'row_index':0,'asset_id':id1}]
    assert all(url.startswith('http://images.test/') for url in requested)
    b.close()
print('Data Story image modal assertions passed.')
