"""Actual native app/GUI source selection comparison with local synthetic fixtures.

Test-only mock helper exercises process/schema boundaries; it is not a fake
replacement for measured real LiteRT helper execution.
"""
import os,sys,pathlib,json,time,subprocess,tempfile,urllib.request,hashlib,wave,random,math
from playwright.sync_api import sync_playwright
import numpy as np
Q=pathlib.Path(__file__).resolve().parent
WORK=pathlib.Path(tempfile.mkdtemp(prefix='eg-semantic-qa-'))
REPO=pathlib.Path(os.environ.get('EG_QA_REPO',Q.parent)).resolve()
BIN=pathlib.Path(os.environ.get('EG_TEST_BINARY',REPO/'target/debug/edit-genjutsu')).resolve()
PORT=int(os.getenv('EG_QA_PORT','17868'));BASE=f'http://127.0.0.1:{PORT}'
for name,data in [('model.tflite',b'mock fixture only'),('labels.txt',b'blowing out candles\nabseiling\n')]:
 (WORK/name).write_bytes(data)
fixture=WORK/'synthetic.mp4'; wav=WORK/'calibration.wav'
rng=np.random.default_rng(1543); ts=np.arange(16*16000)/16000
freq=np.repeat(rng.choice([120,179,302,432,883],64),4000)
y=.2*np.sin(np.cumsum(freq)*2*np.pi/16000)*(.2+.8*np.sin(ts*2.3)**2)+rng.normal(0,.06,len(ts));y[0:3200]=0;y[-3200:]=0
with wave.open(str(wav),'wb') as w:
 w.setparams((1,2,16000,len(ts),'NONE','not compressed'));w.writeframes((y*32767).astype('<i2').tobytes())
def ff(*args):
 return subprocess.check_output(['ffmpeg','-v','error',*map(str,args)])
specs=[('testsrc2=s=320x180:r=30:d=4','eq=brightness=-0.30'),('smptebars=s=320x180:r=30:d=4','null'),('testsrc2=s=320x180:r=30:d=4','hue=h=90'),('testsrc2=s=320x180:r=30:d=4','eq=brightness=0.10')]
args=[]
for src,_ in specs:args+=['-f','lavfi','-i',src]
ff(*args,'-i',wav,'-filter_complex_threads','1','-filter_complex',';'.join(f'[{i}:v]{fx}[v{i}]' for i,(_,fx) in enumerate(specs))+';' + ''.join(f'[v{i}]' for i in range(4))+'concat=n=4:v=1:a=0[v]','-map','[v]','-map','4:a','-c:a','aac','-c:v','libx264','-pix_fmt','yuv420p','-threads','1','-t','16',fixture)
digest=hashlib.sha256(fixture.read_bytes()).hexdigest()
def request():
 return json.load(urllib.request.urlopen(BASE+'/api/state',timeout=3))
def ranges(snap,track='Media'):
 return sorted((c for c in snap['project']['clips'] if c['track']==track),key=lambda c:c['start'])
def intervals(clips):
 return [(c['source_in'],c['duration']) for c in clips]
def coverage(clips,lo,hi):return sum(max(0,min(hi,c['source_in']+c['duration'])-max(lo,c['source_in'])) for c in clips)
def events(snap):return '\n'.join(e['message'] for e in snap['events'])
def run(name,helper=None,export=False,stop=False,partial=False):
 d=WORK/name;d.mkdir();data=d/'data'
 env=dict(os.environ)
 for k in ('EG_ACTION_PYTHON','EG_ACTION_HELPER','EG_ACTION_MODEL','EG_ACTION_LABELS','EG_ACTION_BACKEND'):env.pop(k,None)
 env.update(EG_DATA=str(data),EG_PORT=str(PORT),EG_OPEN_BROWSER='0',EG_LLM_URL='http://127.0.0.1:1/v1',EG_LLM_KEY='never-use-test',EG_LLM_MODEL='never-use-test')
 if os.getenv('EG_QA_LAUNCHER'):
  for k in ('EG_LLM_URL','EG_LLM_KEY','EG_LLM_MODEL','OPENAI_API_KEY','GEMINI_API_KEY','ANTHROPIC_API_KEY'): env.pop(k,None)
 if helper:
  env.update(EG_ACTION_PYTHON=str(pathlib.Path(sys.executable).resolve()),EG_ACTION_HELPER=str(helper),EG_ACTION_MODEL=str(WORK/'model.tflite'),EG_ACTION_LABELS=str(WORK/'labels.txt'))
 if helper and os.getenv('EG_QA_MOCK_CLIP')=='1':
  (WORK/'model.onnx').write_bytes(b'mock fixture only');(WORK/'tokenizer.json').write_text('{}')
  env.update(EG_ACTION_BACKEND='clip',EG_ACTION_MODEL=str(WORK/'model.onnx'),EG_ACTION_LABELS=str(WORK/'tokenizer.json'))
 if name=='real-model' and not os.getenv('EG_QA_LAUNCHER'):
  env.update({k:os.environ[k] for k in ['EG_ACTION_PYTHON','EG_ACTION_HELPER','EG_ACTION_MODEL','EG_ACTION_LABELS']})
  if os.environ.get('EG_ACTION_BACKEND'):env['EG_ACTION_BACKEND']=os.environ['EG_ACTION_BACKEND']
 if partial:env['EG_ACTION_MODEL']=str(WORK/'model.tflite')
 with open(d/'app.log','w') as f:
  proc=subprocess.Popen([os.getenv('EG_QA_LAUNCHER') or str(BIN)],env=env,stdout=f,stderr=subprocess.STDOUT)
  try:
   for _ in range(100):
    try:request();break
    except OSError:time.sleep(.1)
   else:raise AssertionError('app launch failed')
   with sync_playwright() as pw:
    browser=pw.chromium.launch(executable_path=os.environ['EG_CHROMIUM'],headless=True,args=['--no-sandbox','--disable-dev-shm-usage','--single-process'])
    page=browser.new_page(viewport={'width':1440,'height':900});outside=[];errors=[]
    page.on('pageerror',lambda e:errors.append(str(e)))
    page.on('request',lambda r:outside.append(r.url) if r.url.startswith(('http://','https://')) and not r.url.startswith(BASE+'/') else None)
    page.goto(BASE);page.wait_for_selector('#assetGrid .asset-card')
    page.locator('#import').set_input_files(str(fixture));page.wait_for_function("document.querySelectorAll('#assetGrid .asset-card').length===1",timeout=20000)
    before=request()['project'];page.locator('#brief').fill('Edit this video. Birthday video. Hard cuts, no transitions. No decorative effects.')
    if export:
     if os.getenv('EG_QA_720')=='1': page.locator('#exportQuality').select_option('720p')
     page.locator('#autoExport').check()
    page.locator('#run').click()
    if stop:
     started=time.monotonic()
     while time.monotonic()-started<40:
      s=request()
      if (WORK/'cancel-entered').exists() and s['running']:break
      page.wait_for_timeout(50)
     else:raise AssertionError(events(request()))
     page.locator('#stop').click()
    page.wait_for_function("!document.querySelector('#run').disabled",timeout=180000)
    if not stop:page.wait_for_selector('.clip',timeout=150000)
    snap=request()
    if export:
     page.wait_for_function("!document.querySelector('#resultLink').hidden || document.querySelector('#exportProgress').textContent.toLowerCase().includes('fail')",timeout=600000)
     url=page.locator('#resultLink').get_attribute('href');assert url and url.endswith('.mp4'),page.locator('#exportProgress').text_content()
     video=data/url.lstrip('/')
     ff('-i',video,'-f','null','-')
     p=json.loads(subprocess.check_output(['ffprobe','-v','error','-show_entries','stream=codec_type,codec_name,width,height,nb_frames,duration','-of','json',str(video)]))
     assert next(c for c in p['streams'] if c['codec_type']=='video')['width']>next(c for c in p['streams'] if c['codec_type']=='video')['height'],p
     assert int(next(c for c in p['streams'] if c['codec_type']=='video')['nb_frames'])==round(sum(c['duration'] for c in ranges(snap))*30),p
     assert any(c['codec_type']=='audio' and c['codec_name']=='aac' for c in p['streams'])
     def pcm(v):return np.frombuffer(ff('-i',v,'-map','0:a:0','-ac','1','-ar','8000','-f','s16le','pipe:1'),dtype='<i2').astype(float)
     orig,rendered=pcm(fixture),pcm(video);checks=[]
     for c in ranges(snap):
      a=round((c['source_in']+.3)*8000);b=round((c['start']+.3)*8000);n=min(2400,round(c['duration']*4000))
      x=orig[a:a+n];x-=x.mean();cor=[]
      for lag in range(-480,481):
       if b+lag<0 or b+lag+n>len(rendered):continue
       z=rendered[b+lag:b+lag+n].copy();z-=z.mean();cor.append((float(np.dot(x,z)/(np.linalg.norm(x)*np.linalg.norm(z)+1e-8)),lag))
      if cor:checks.append(max(cor))
     assert checks and min(x[0] for x in checks)>.46,checks
     (d/'decode.json').write_text(json.dumps({'ffprobe':p,'source_correlations':checks},indent=2));print('AUTO EXPORT DECODE',p,'AUDIO',checks,flush=True)
    page.screenshot(path=str(d/'timeline.png'));browser.close();assert not errors and not outside,(errors,outside)
   (d/'state.json').write_text(json.dumps(snap,indent=2));(d/'events.txt').write_text(events(snap))
   if stop:
    assert before['clips']==snap['project']['clips'],(before['clips'],snap['project']['clips'])
    assert len(before['assets'])==len(snap['project']['assets'])
   else:
    m=ranges(snap);v=ranges(snap,'Voice');original=next(a for a in snap['project']['assets'] if a['kind']=='video')
    assert m and len(m)==len(v) and all(c['asset_id']==original['id'] for c in m)
    assert all(abs(a[k]-b[k])<1/30 for a,b in zip(m,v) for k in ('start','source_in','duration'))
    assert all(b['source_in']>=a['source_in']+a['duration']-1/30 for a,b in zip(m,m[1:]))
    assert all(a['source_in']+a['duration']<=original['duration']+1/30 for a in m)
    assert not any(c['track']=='Captions' for c in snap['project']['clips'])
    assert all(e['phase']!='failed' for e in snap['events'])
    assert (snap['project']['width'],snap['project']['height'])==(1920,1080)
    assert sum(c['duration'] for c in m)<=original['duration']+1/30
    assert hashlib.sha256(fixture.read_bytes()).hexdigest()==digest
   print(name,intervals(ranges(snap)),events(snap),flush=True); return snap
  finally:proc.terminate();proc.wait(timeout=10)
def helper(name,body):
 p=WORK/(name+'.py');p.write_text('import argparse,json,time,sys,os,pathlib\n'+body);return p
if __name__=='__main__':
 if os.getenv('EG_QA_REAL')=='1':
  s=run('real-model',export=True); expected='relative visual hypotheses, not action probabilities or confirmed events' if os.getenv('EG_ACTION_BACKEND')=='clip' else 'model predictions, not confirmed events'; assert expected in events(s),events(s)
  print('REAL MODEL NO SEMANTIC ACCURACY ASSERTED',WORK,flush=True);sys.exit(0)
 base=run('baseline')
 assert 'not configured' in events(base).lower() and 'signal-only' in events(base).lower(),events(base)
 bm=ranges(base); points=[0.]+[t for c in bm for t in (c['source_in'],c['source_in']+c['duration'])]+[16.]
 gaps=[(a,b) for a,b in zip([0.]+[c['source_in']+c['duration'] for c in bm],[c['source_in'] for c in bm]+[16.]) if b-a>.5]
 assert gaps,bm
 lo,hi=max(gaps,key=lambda z:z[1]-z[0]);assert hi-lo>=1,(lo,hi)
 print('TARGET UNSELECTED WINDOW',lo,hi,flush=True)
 initial=helper('semantic_mock',f"""
args=argparse.ArgumentParser()
for k in ('video','model','labels','duration','max-windows'):args.add_argument('--'+k,required=True)
x=args.parse_args()
assert int(x.max_windows)==24
assert not any(k in os.environ for k in ('EG_LLM_KEY','EG_LLM_URL','HTTPS_PROXY','HTTP_PROXY','ALL_PROXY'))
pathlib.Path({str(WORK/'helper-observed.json')!r}).write_text(json.dumps(dict(args=vars(x),env_keys=sorted(os.environ))))
windows=[]
for i in range(16):
 label='blowing out candles' if i+.5>={lo} and i+.5<={hi} else 'abseiling'
 windows.append(dict(start=float(i),end=float(i+1),labels=[dict(label=label,score=.99)]))
print(json.dumps(dict(model='test calibrated state fixture',sample_count=80,windows=windows)))
""")
 if os.getenv('EG_QA_MOCK_CLIP')=='1':
  initial=helper('semantic_clip_mock',f"""
args=argparse.ArgumentParser()
for k in ('video','model','labels','duration','max-windows'):args.add_argument('--'+k,required=True)
x=args.parse_args()
assert not any(k in os.environ for k in ('EG_LLM_KEY','EG_LLM_URL','HTTPS_PROXY','HTTP_PROXY','ALL_PROXY'))
windows=[]
for i in range(16):
 target={lo}<=i+.5<={hi}
 graphic=i==0
 # Event hypothesis peaks only in excluded gap while family context dominates.
 # A graphic frame with stronger event scores must still be suppressed.
 labels=[('cutting cake',.10 if graphic else .085 if target else .019),('family gathering',.27),('person standing',.22),('blank frame',.65 if graphic else .01)]
 windows.append(dict(start=float(i),end=float(i+1),labels=[dict(label=k,score=v) for k,v in labels]))
print(json.dumps(dict(model='test visual peak state fixture',sample_count=80,windows=windows)))
""")
 sem=run('scored',initial,export=True)
 expected='relative visual hypotheses, not action probabilities or confirmed events' if os.getenv('EG_QA_MOCK_CLIP')=='1' else 'model predictions, not confirmed events'
 assert expected in events(sem),events(sem)
 assert ('cutting cake' if os.getenv('EG_QA_MOCK_CLIP')=='1' else 'blowing out candles') in events(sem),events(sem)
 old,new=coverage(bm,lo,hi),coverage(ranges(sem),lo,hi)
 assert new>old+.50,(old,new,intervals(bm),intervals(ranges(sem)))
 print('SEMANTIC SELECTION GAIN',old,new,flush=True)
 for name,runner in [('invalid-json',helper('bad_json','print("{bad")')),('invalid-score',helper('bad_score','print(json.dumps(dict(model="test",sample_count=2,windows=[dict(start=1,end=3,labels=[dict(label="blowing out candles",score=4.)]) ])))')),('failed-helper',helper('bad_process','sys.exit(2)'))]:
  s=run(name,runner);assert 'signal-only' in events(s).lower(),events(s);assert intervals(ranges(s))==intervals(bm),(name,intervals(ranges(s)),intervals(bm))
 s=run('partial-config',partial=True);assert 'invalid or incomplete' in events(s).lower() and 'signal-only' in events(s).lower();assert intervals(ranges(s))==intervals(bm)
 waiter=helper('slow',f"pathlib.Path({str(WORK/'cancel-entered')!r}).write_text(str(os.getpid()))\ntime.sleep(30)")
 c=run('cancel',waiter,stop=True)
 assert 'cancel' in events(c).lower(),events(c)
 pid=int((WORK/'cancel-entered').read_text())
 for _ in range(20):
  if not pathlib.Path(f'/proc/{pid}').exists():break
  time.sleep(.1)
 else:raise AssertionError(f'cancelled helper PID {pid} still exists')
 print('PASS',WORK,flush=True)
