"""Exercise actual voiceover module in Chromium with a fake UI endpoint.
No cloud credential or external request; native transport is separately tested in Rust."""
import os,pathlib,tempfile,threading,http.server
from playwright.sync_api import sync_playwright
ROOT=pathlib.Path(__file__).resolve().parents[1]
html="""<html><body><div class="assets"><div class="panelhead"></div></div>
<script type="module">
import {initVoiceoverControls,setVoiceoverAvailable,syncVoiceoverControls} from '/voiceover.mjs';
window.calls=[];window.ready=true;
window.project={fps:30,duration:5,revision:1,clips:[{track:'Scenes',start:0,duration:5,narration:'Exact scene script.',text:'Scene'}]};
initVoiceoverControls({context:()=>({project:window.project,projectId:'project',time:0,selected:null,blocked:false}),
generate:async body=>{window.calls.push(body);throw Error('fake error')},
generateBatch:async body=>{window.calls.push(body);throw Error('fake batch error')}});
setVoiceoverAvailable(false,true);syncVoiceoverControls(false);
window.loaded=true;
</script></body></html>"""
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body=html.encode() if self.path=='/' else (ROOT/'web/voiceover.mjs').read_bytes() if self.path=='/voiceover.mjs' else b''
        self.send_response(200 if body else 404);self.send_header('Content-Type','text/html' if self.path=='/' else 'text/javascript');self.end_headers();self.wfile.write(body)
with http.server.ThreadingHTTPServer(('127.0.0.1',0),H) as srv:
    threading.Thread(target=srv.serve_forever,daemon=True).start()
    with sync_playwright() as pw:
        args=['--no-sandbox','--disable-dev-shm-usage'];args+=['--single-process'] if os.environ.get('EG_TEST_SINGLE_PROCESS') else []
        br=pw.chromium.launch(headless=True,args=args,**({'executable_path':os.environ['EG_CHROMIUM']} if 'EG_CHROMIUM' in os.environ else {}))
        p=br.new_page();p.goto(f'http://127.0.0.1:{srv.server_port}');p.wait_for_function('window.loaded===true')
        p.locator('#voiceoverButton').click();assert p.locator('#voiceoverEngine').input_value()=='piper'
        assert p.locator('#voiceoverGenerate').is_disabled() and p.locator('#voiceoverConsentWrap').is_hidden()
        p.locator('#voiceoverEngine').select_option('elevenlabs');p.locator('#voiceoverText').fill('Exact user text.')
        assert p.locator('#voiceoverGenerate').is_disabled() and p.locator('#voiceoverBatch').is_disabled()
        assert p.locator('#voiceoverConsentWrap').is_visible()
        p.locator('#voiceoverConsent').check();assert p.locator('#voiceoverGenerate').is_enabled()
        p.locator('#voiceoverGenerate').click();p.wait_for_function('window.calls.length===1')
        assert p.evaluate('window.calls[0].engine')=='elevenlabs' and p.evaluate('window.calls[0].cloud_consent') is True
        assert p.evaluate('window.calls[0].text')=='Exact user text.'
        p.wait_for_function("document.querySelector('#voiceoverStatus').textContent==='fake error'")
        assert not p.locator('#voiceoverConsent').is_checked() and p.locator('#voiceoverBatch').is_disabled()
        p.locator('#voiceoverConsent').check();p.locator('#voiceoverBatch').click();p.wait_for_function('window.calls.length===2')
        assert p.evaluate('window.calls[1].cloud_consent') is True and p.evaluate('window.calls[1].engine')=='elevenlabs'
        p.wait_for_function("document.querySelector('#voiceoverStatus').textContent==='fake batch error'")
        p.locator('#voiceoverClose').click();p.locator('#voiceoverButton').click();assert p.locator('#voiceoverEngine').input_value()=='piper'
        assert not p.locator('#voiceoverConsent').is_checked()
        br.close()
    srv.shutdown()
print('PASS explicit opt-in cloud control, default local, exact single and batch request, consent resets on failure/reopen, no real credentials/cloud call')
