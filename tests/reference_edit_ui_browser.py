"""Real Chromium test of native Reference Edit panel with mocked backend profile."""
import os,re
from pathlib import Path
from playwright.sync_api import sync_playwright
web=Path(__file__).resolve().parents[1]/'web'
html=web.joinpath('index.html').read_text()
panel=re.search(r'<section id="referenceEditPanel".*?</section>',html).group()
fixture='<meta charset="utf-8"><select id="provider"><option value="local">Local</option><option value="external">External</option></select><select id="localDesign"><option value="classic">Classic</option><option value="reference_edit">Reference Edit</option></select><input id="import" type="file"><button id="run">Generate</button>'+panel
with sync_playwright() as pw:
    opts={'args':['--no-sandbox','--disable-dev-shm-usage']}
    if os.environ.get('EG_CHROMIUM'):opts['executable_path']=os.environ['EG_CHROMIUM']
    browser=pw.chromium.launch(**opts);page=browser.new_page()
    page.route('http://reference-edit.test/**',lambda r:r.fulfill(path=str(web/'reference-edit.mjs'),content_type='text/javascript') if r.request.url.endswith('.mjs') else r.fulfill(body=fixture,content_type='text/html'))
    page.goto('http://reference-edit.test/')
    page.evaluate("""async()=>{window.R=await import('./reference-edit.mjs');window.projectKey='p';window.blocked=false;window.project={revision:2,assets:[{id:'a',kind:'video',name:'Ref'},{id:'b',kind:'video',name:'Raw'},{id:'c',kind:'video',source:{name:'remote'},name:'Remote'}]};window.calls=[];window.sync=()=>{document.getElementById('run').disabled=false;R.syncReferenceEdit()};R.initReferenceEdit({getContext:()=>({project,projectId:projectKey,blocked:window.blocked}),changed:sync,notice:()=>{},api:async(url,body)=>{calls.push({url,body});return {profile:{display_aspect:'9:16',duration_seconds:12,cadence:{median_shot_seconds:3,shots_per_minute:20,cut_candidates:4},transitions:{abrupt_candidates:2,fade_dip_candidates:1,dissolve_candidates:1,confidence:.6},look:{global_motion:.1},sampling_fps:8,sample_count:96,motion:{median:.18,p75:.25,usable_pairs:12,total_pairs:16},rhythm:{cut_count:5,matched_cuts:4,chance_fraction:.3,confidence:.5}}}}});sync()}""")
    assert page.locator('#referenceEditPanel').is_hidden()
    page.select_option('#localDesign','reference_edit');page.evaluate('sync()')
    assert page.locator('#referenceEditPanel').is_visible()
    assert page.locator('#run').is_disabled()
    page.select_option('#referenceAsset','a');page.select_option('#referenceRaw','b')
    assert page.locator('#referenceRaw option').all_text_contents()==['Choose a local video','Raw']
    assert page.locator('#referenceAnalyze').is_disabled()
    page.check('#referenceAuthorized');assert page.locator('#run').is_enabled()
    assert page.evaluate('R.referencePayload(project)')=={'reference_asset_id':'a','footage_asset_id':'b','reference_authorized':True,'preserve_original_audio':True}
    assert not page.locator('#referenceSoftBackdrop').is_checked()
    page.check('#referenceSoftBackdrop'); assert page.evaluate('R.referencePayload(project).reference_soft_backdrop') is True
    smart=page.locator('#referenceSmartFit')
    assert smart.is_disabled() and not smart.is_checked()
    page.check('#referenceShortForm');assert smart.is_disabled()
    page.check('#referenceFillCrop'); assert smart.is_enabled() and not smart.is_checked()
    assert not page.locator('#referenceSoftBackdrop').is_checked()
    assert page.evaluate('R.referencePayload(project)')=={'reference_asset_id':'a','footage_asset_id':'b','reference_authorized':True,'preserve_original_audio':True,'reference_short_form':True,'reference_fill_crop':True}
    smart.check()
    assert page.evaluate('R.referencePayload(project).reference_smart_fit') is True
    page.evaluate('blocked=true;sync()');assert smart.is_disabled() and smart.is_checked()
    page.evaluate('blocked=false;sync()');assert smart.is_enabled() and smart.is_checked()
    page.uncheck('#referenceFillCrop');assert smart.is_disabled() and not smart.is_checked()
    assert page.evaluate("'reference_smart_fit' in R.referencePayload(project)") is False
    page.check('#referenceFillCrop');smart.check()
    page.uncheck('#referenceShortForm');assert smart.is_disabled() and not smart.is_checked()
    assert not page.locator('#referenceFillCrop').is_checked()
    assert page.evaluate("'reference_smart_fit' in R.referencePayload(project)") is False
    page.check('#referenceShortForm');page.check('#referenceFillCrop');smart.check()
    page.check('#referenceSoftBackdrop');assert smart.is_disabled() and not smart.is_checked()
    assert not page.locator('#referenceFillCrop').is_checked()
    assert page.evaluate('R.referencePayload(project).reference_soft_backdrop') is True
    assert page.evaluate("'reference_smart_fit' in R.referencePayload(project)") is False
    page.uncheck('#referenceShortForm')
    page.click('#referenceAnalyze')
    page.wait_for_function("calls.length===1&&!document.getElementById('referenceProfile').hidden")
    assert page.evaluate('calls[0]')=={'url':'/api/reference/analyze','body':{'reference_asset_id':'a','footage_asset_id':'b','reference_authorized':True,'project_id':'p','revision':2}}
    assert '9:16' in page.locator('#referenceProfile').inner_text()
    assert '4/5 estimated cuts near audio onsets' in page.locator('#referenceProfile').inner_text()
    assert 'chance coverage 30%' in page.locator('#referenceProfile').inner_text()
    assert 'Measured 12/16 reliable pairs at 8 fps' in page.locator('#referenceProfile').inner_text()
    assert 'mobile reference evidence; raw-shot check during Generate' in page.locator('#referenceProfile').inner_text()
    assert 'Legacy global-motion proxy' in page.locator('#referenceProfile').inner_text()
    assert 'No crop, speed, source or audio change.' in page.locator('#referenceEditPanel').inner_text()
    assert 'Request “no motion” or “no zoom”' in page.locator('#referenceEditPanel').inner_text()
    assert '2 abrupt · 1 fade/dip · 1 dissolve · evidence 0.60' in page.locator('#referenceProfile').inner_text()
    assert '2/4 gradual (~50%) · 2 abrupt; potential native dissolve target, subject to safe raw handles' in page.locator('#referenceProfile').inner_text()
    assert 'Request hard cuts to override.' in page.locator('#referenceEditPanel').inner_text()
    assert 'During generation, cuts may be adjusted' in page.locator('#referenceEditPanel').inner_text()
    assert 'Reference soundtrack and timestamps are never copied.' in page.locator('#referenceEditPanel').inner_text()
    # Analysis does not promise adoption, including when raw audio is disabled.
    page.uncheck('#referencePreserveAudio')
    assert 'estimated cuts' in page.locator('#referenceProfile').inner_text()
    assert page.evaluate('R.referencePayload(project).preserve_original_audio') is False
    page.evaluate('project.revision++;sync()');assert page.locator('#referenceProfile').is_hidden()
    page.check('#referenceShortForm');page.check('#referenceFillCrop');smart.check()
    page.evaluate("projectKey='other';sync()"); assert not page.locator('#referenceSoftBackdrop').is_checked()
    assert smart.is_disabled() and not smart.is_checked()
    assert not page.locator('#referenceShortForm').is_checked() and not page.locator('#referenceFillCrop').is_checked()
    page.select_option('#provider','external');page.evaluate('sync()')
    assert page.locator('#referenceEditPanel').is_hidden() and page.evaluate('R.referencePayload(project)')=={}
    browser.close()
print('Reference Edit browser assertions passed')
