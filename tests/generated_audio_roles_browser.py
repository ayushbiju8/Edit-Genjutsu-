"""Chromium regression for generated Voice assets on ordinary generation, reload and project switch."""
import os,pathlib
from playwright.sync_api import sync_playwright
web=pathlib.Path(__file__).resolve().parents[1]/'web'
fixture='''<!doctype html><body><section class="assets"><div class="panelhead"></div></section></body>'''
with sync_playwright() as pw:
    opts={'args':['--no-sandbox','--disable-dev-shm-usage']}
    if os.environ.get('EG_CHROMIUM'):opts['executable_path']=os.environ['EG_CHROMIUM']
    b=pw.chromium.launch(**opts);p=b.new_page()
    def serve(route):
        url=route.request.url
        if url.endswith('.mjs'):route.fulfill(path=str(web/url.rsplit('/',1)[-1]),content_type='text/javascript')
        else:route.fulfill(body=fixture,content_type='text/html')
    p.route('http://generated-audio.test/**',serve)
    init="""async()=>{window.A=await import('./audio.mjs');
    window.first='a'.repeat(32);window.second='b'.repeat(32);window.projectId=first;
    window.generated=Array.from({length:5},(_,i)=>({id:'g'+i,name:'Generated voice '+i,kind:'audio',voiceover:{engine:'piper',synthetic:true,processing:{version:1}}}));
    window.project={assets:[...generated,{id:'normal',name:'Ordinary imported file',kind:'audio'}],clips:generated.map(a=>({asset_id:a.id,track:'Voice'}))};
    A.initAudioControls(()=>project,()=>projectId);A.refreshAudioControls(project)}"""
    def load():
        p.goto('http://generated-audio.test/');p.evaluate(init)
    def roles():return p.evaluate('A.audioRoles(project)')
    def open_dialog():p.click('#audioRolesButton')
    def close_dialog():p.click('#audioRolesDialog button.primary')
    load()
    assert roles()=={**{f'g{i}':'ignore' for i in range(5)},'normal':'ignore'}
    open_dialog()
    for i in range(5):assert p.locator(f'select[data-asset-id="g{i}"]').input_value()=='ignore'
    p.locator('select[data-asset-id="g0"]').select_option('narration')
    assert roles()['g0']=='narration'
    close_dialog();load() # persisted explicit draft survives browser reload
    assert roles()['g0']=='narration' and sum(v=='narration' for v in roles().values())==1
    p.evaluate('projectId=second;A.refreshAudioControls(project)')
    assert all(v=='ignore' for v in roles().values())
    open_dialog();p.locator('select[data-asset-id="g1"]').select_option('narration');p.locator('select[data-asset-id="normal"]').select_option('narration')
    assert roles()['g1']=='ignore' and roles()['normal']=='narration' and sum(v=='narration' for v in roles().values())==1
    close_dialog();p.evaluate('projectId=first;A.refreshAudioControls(project)')
    assert roles()['g0']=='narration' and roles()['normal']=='ignore'
    assert p.evaluate('project.clips.length')==5 # role settings never erase generated tracks
    b.close()
print('Generated scene narration restart, project switch and explicit selection assertions passed.')
