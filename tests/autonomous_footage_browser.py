"""Native import + brief + generate + export smoke on two original synthetic clips.
Requires Playwright, NumPy, FFmpeg, Chromium and a built editor. No user media.
"""
import os,sys,json,tempfile,time,subprocess,urllib.request,pathlib,contextlib,wave
from collections import Counter
from playwright.sync_api import sync_playwright
import numpy as np
REPO=pathlib.Path(os.environ.get('EG_QA_REPO',pathlib.Path(__file__).resolve().parents[1])).resolve()
BIN=pathlib.Path(os.environ.get('EG_TEST_BINARY',REPO/'target/debug/edit-genjutsu')).resolve()
WORK=pathlib.Path(tempfile.mkdtemp(prefix='eg-autonomous-footage-test-'))
PORT=int(os.getenv('EG_QA_PORT','17854')); BASE=f'http://127.0.0.1:{PORT}'
def ff(*args):
 return subprocess.check_output(['ffmpeg','-v','error',*map(str,args)])
def decode(path):
 return np.frombuffer(ff('-i',path,'-map','0:a:0','-ac','1','-ar','8000','-f','s16le','pipe:1'),dtype='<i2').astype(np.float64)
def test(fixture,silent,brief,expected_title):
 is_portrait=silent and True
 out=WORK/fixture;out.mkdir()
 src=out/'fixture.mp4';wav=out/'calibration.wav';data=out/'data'
 rng=np.random.default_rng(1543)
 ts=np.arange(16*16000)/16000
 amp=(.2+.8*(np.sin(ts*2.3)**2))
 freq=np.repeat(rng.choice([120,179,302,432,883],64),4000)
 y=.2*np.sin(np.cumsum(freq)*2*np.pi/16000)*amp
 y+=rng.normal(0,.06,len(ts));y[0:3200]=0; y[-3200:]=0
 with wave.open(str(wav),'wb') as wf:
  wf.setparams((1,2,16000,len(ts),'NONE','not compressed')); wf.writeframes((y*32767).astype('<i2').tobytes())
 specs=[('testsrc2=s=320x180:r=30:d=4','eq=brightness=-0.30'),('smptebars=s=320x180:r=30:d=4','null'),('testsrc2=s=320x180:r=30:d=4','hue=h=90'),('testsrc2=s=320x180:r=30:d=4','eq=brightness=0.10')]
 av=[]
 for source,_ in specs: av+=['-f','lavfi','-i',source]
 av+=['-i',wav] if not silent else []
 av+=['-filter_complex_threads','1','-filter_complex',';'.join(f'[{i}:v]{f}{",transpose=1" if is_portrait else ""}[v{i}]' for i,(_,f) in enumerate(specs))+';' + ''.join(f'[v{i}]' for i in range(len(specs)))+'concat=n=4:v=1:a=0[v]','-map','[v]']
 av+=['-map','4:a','-c:a','aac'] if not silent else []
 ff(*av,'-c:v','libx264','-pix_fmt','yuv420p','-threads','1','-t','16',src)
 log=(out/'app.log').open('w')
 proc=subprocess.Popen([str(BIN)],env=dict(os.environ,EG_DATA=str(data),EG_PORT=str(PORT),EG_LLM_URL='http://127.0.0.1:1/v1',EG_LLM_KEY='never-use-test',EG_LLM_MODEL='never-use-test'),stdout=log,stderr=subprocess.STDOUT)
 def state():
  return json.load(urllib.request.urlopen(BASE+'/api/state',timeout=3))
 try:
  for _ in range(100):
   try:state();break
   except OSError:time.sleep(.1)
  else:raise AssertionError('app start failed')
  with sync_playwright() as pw:
   browser=pw.chromium.launch(executable_path=os.environ['EG_CHROMIUM'],headless=True,args=['--no-sandbox','--disable-dev-shm-usage','--single-process'])
   page=browser.new_page(viewport={'width':1440,'height':900})
   errors=[]; outside=[]
   page.on('pageerror',lambda e:errors.append(str(e)))
   page.on('request',lambda request: outside.append(request.url) if request.url.startswith(('http://','https://')) and not request.url.startswith(BASE+'/') else None)
   page.goto(BASE)
   page.wait_for_selector('#assetGrid .asset-card')
   page.locator('#import').set_input_files(str(src))
   page.wait_for_function("document.querySelectorAll('#assetGrid .asset-card').length === 1")
   assert page.locator('#provider').input_value()=='local'
   assert page.locator('#localDesign').input_value()=='classic'
   assert page.locator('#duration').input_value()=='30'
   page.locator('#brief').fill(brief); page.locator('#run').click()
   page.wait_for_function("document.querySelectorAll('.clip').length > 0 && !document.querySelector('#run').disabled",timeout=150000)
   page.screenshot(path=str(out/'timeline.png'))
   snap=state()
   (out/'state.json').write_text(json.dumps(snap,indent=2)); assert not errors and not outside,(errors,outside)
   browser.close()
  p=snap['project']; clips=p['clips']; assets=p['assets']
  if True:
   expect=(1080,1920) if is_portrait else (1920,1080)
   assert (p['width'],p['height'])==expect, (p['width'],p['height'],expect)
  print(fixture,'assets',[(a['name'],a['kind'],a.get('source')) for a in assets],'tracks',Counter(c['track'] for c in clips),flush=True)
  print('events',[(x.get('worker'),x.get('message')) for x in snap['events']],flush=True)
  original=next(a for a in assets if a['name']=='fixture.mp4')
  media=sorted((c for c in clips if c['track']=='Media'),key=lambda c:c['start'])
  voice=sorted((c for c in clips if c['track']=='Voice'),key=lambda c:c['start'])
  text=[c['text'] for c in clips if c['track']!='Media' and c['track']!='Voice' and c.get('text')]
  assert media and all(c['asset_id']==original['id'] for c in media),media
  assert all(c['source_in']+c['duration']<=original['duration']+1/30 for c in media),media
  assert all(b['source_in']>=a['source_in']+a['duration']-1/30 for a,b in zip(media,media[1:])),media
  assert all(abs(b['start']-a['start']-a['duration'])<1/30 for a,b in zip(media,media[1:])),media
  assert media[-1]['start']+media[-1]['duration']<=original['duration']+1/30
  assert bool(voice)==(not silent),voice
  assert media[0]['start']==0
  assert all(abs(c['source_in']*30-round(c['source_in']*30))<1e-5 for c in media),media
  if expected_title: assert any('birthday' in t.lower() for t in text),text
  else: assert not any('birthday' in t.lower() for t in text),text
  assert not any(c['track']=='Captions' for c in clips),text
  assert set(t.lower() for t in text) <= ({'happy birthday'} if expected_title else {'highlights'}),text
  msg=' '.join(e['message'].lower() for e in snap['events']); assert 'bounded frame samples' in msg and 'chronological source cuts' in msg and 'media stayed local' in msg,msg
  assert not any(e['phase']=='failed' for e in snap['events'])
  if not silent:
   assert len(voice)==len(media),(voice,media)
   assert all(all(abs(v[key]-m[key])<1/30 for key in ['start','source_in','duration']) for v,m in zip(voice,media)),(voice,media)
  # Both orientations go through the real native renderer.
  rendered=out/'render.mp4'
  cmd=[sys.executable,str(REPO/'scripts/headless-export.py'),'--connect-port',str(PORT),'--quality','720p','--output',str(rendered),'--timeout','300','--chromium',os.environ['EG_CHROMIUM'],'--chromium-arg=--no-sandbox','--chromium-arg=--single-process']
  subprocess.run(cmd,check=True)
  ff('-i',rendered,'-f','null','-')
  probe=json.loads(subprocess.check_output(['ffprobe','-v','error','-show_entries','stream=codec_type,codec_name,width,height,nb_frames,duration','-of','json',str(rendered)]))
  if silent:
   v=next(c for c in probe['streams'] if c['codec_type']=='video')
   assert (v['width'],v['height'])==(720,1280) and int(v['nb_frames'])==round((media[-1]['start']+media[-1]['duration'])*30),probe
   print('SILENT PORTRAIT DECODE PASS',probe,flush=True)
   return
  v=next(c for c in probe['streams'] if c['codec_type']=='video'); a=next(c for c in probe['streams'] if c['codec_type']=='audio')
  assert v['codec_name']=='h264' and a['codec_name']=='aac',probe
  assert int(v['nb_frames'])==round((media[-1]['start']+media[-1]['duration'])*30),probe
  if True: assert (v['width'],v['height'])==(1280,720),probe
  (out/'ffprobe.json').write_text(json.dumps(probe,indent=2))
  source_audio=decode(src); rendered_audio=decode(rendered)
  results=[]
  for mc in media:
   # Correlate the middle of each chosen window against nearby output (tolerance: AAC and browser timestamps).
   center=min(.6,mc['duration']*.30);win=min(.4,mc['duration']*.30)
   if win<.09: continue
   sr=8000; a=round((mc['source_in']+center)*sr); b=round((mc['start']+center)*sr); n=round(win*sr)
   x=source_audio[a:a+n]; x=x-np.mean(x)
   candidate=[]
   for lag in range(-480,481):
    if b+lag<0 or b+lag+n>len(rendered_audio):continue
    y=rendered_audio[b+lag:b+lag+n];y=y-np.mean(y)
    candidate.append((float(np.dot(x,y)/(np.linalg.norm(x)*np.linalg.norm(y)+1e-7)),lag))
   if candidate: results.append(max(candidate))
  print('DECODE PASS',probe,'audio (correlation,lag_8k_samples)',results,flush=True)
  assert results and min(q[0] for q in results)>.46,results
  (out/'audio-check.json').write_text(json.dumps([dict(correlation=c,lag_samples=lag,sample_rate=8000) for c,lag in results],indent=2))
 finally:
  proc.terminate(); proc.wait(timeout=10);log.close()
test('sound-birthday',False,'Edit this video. Birthday video. Hard cuts, no transitions. No decorative effects.',True)
test('silent-generic',True,'Edit this video. Hard cuts, no transitions.',False)
print('PASS',WORK)
