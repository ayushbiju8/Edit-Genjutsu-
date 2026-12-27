"""Actual native browser test of cfg(test)-generated fictional comparison.
No live research, source fetching, runtime injection or manual timeline edits."""
import json,os,pathlib,subprocess,time,threading,shutil,http.server
import numpy as np
from PIL import Image,ImageDraw
from playwright.sync_api import sync_playwright
import data_story_browser as q
q.NARRATE=True
fixture=pathlib.Path(os.environ['EG_COMPARE_QA_FIXTURE'])
initial=json.loads(fixture.read_text());synth=initial['research_comparison']
assert [r['source']['label'] for r in synth['rows']]==['Synthetic Tower A','Synthetic Tower B','Synthetic Tower C']
assert [r['source']['facts'][0]['value'] for r in synth['rows']]==['25.25','50.50','100.75']
assert not initial.get('data_story') and not initial.get('fact_research') and initial['fps']==30
shutil.copy2(fixture,q.DATA/'project.json')
proxy=http.server.ThreadingHTTPServer(('127.0.0.1',0),q.RejectProxy);proxy.daemon_threads=True
threading.Thread(target=proxy.serve_forever,daemon=True).start()
url=f'http://127.0.0.1:{proxy.server_address[1]}'
env=dict(os.environ,EG_DATA=str(q.DATA),EG_PORT=str(q.PORT),EG_OPEN_BROWSER='0',HTTP_PROXY=url,HTTPS_PROXY=url,ALL_PROXY=url,http_proxy=url,https_proxy=url,all_proxy=url,NO_PROXY='127.0.0.1,localhost',no_proxy='127.0.0.1,localhost')
for k in ['EG_LLM_KEY','EG_ALLOW_AGY','EG_PEXELS_KEY','EG_ELEVENLABS_KEY','EG_ELEVENLABS_API_KEY']:env.pop(k,None)
assert env.get('EG_PIPER_BIN') and env.get('EG_PIPER_MODEL')
app=subprocess.Popen([q.BIN],env=env)
try:
 for _ in range(200):
  try:q.TOKEN=q.req('/api/session',include_context=False)['token'];break
  except OSError:time.sleep(.1)
 else:raise RuntimeError('Native app unavailable')
 base=q.state();p=base['project'];assert p==initial
 scenes=q.track(p,'Scenes');cards=[c for c in q.track(p,'Graphics') if c['style']=='fact_card']
 chart=next(c for c in q.track(p,'Graphics') if c.get('graphic') and c['graphic']['kind']=='comparison')
 assert len(scenes)==5 and len(cards)==4 and p['duration']<=45 and not q.track(p,'Voice')
 frame=0
 for s in scenes:
  assert round(s['start']*30)==frame and s['narration'];frame+=round(s['duration']*30)
 assert frame==round(p['duration']*30)
 assert 'not independently verified' in scenes[0]['narration'] and 'Wikidata' in scenes[-1]['narration']
 for s,c,r in zip(scenes[1:-1],cards[1:],synth['rows']):
  source=r['source'];f=source['facts'][0]
  assert c['text']==f"{source['label']}\n{f['value']} m\nWikidata · {source['entity_id']} · rev {source['entity_revision']}"
  assert s['narration']==f"{source['label']}: {f['value']} m. Wikidata."
 assert 'not independently verified' in chart['graphic']['source']
 assert chart['graphic']['items']==[{'label':r['source']['label'],'value':r['hundredths']/100} for r in synth['rows']]
 with sync_playwright() as pw:
  opts={'args':['--no-sandbox','--disable-dev-shm-usage']}
  if os.environ.get('EG_TEST_SINGLE_PROCESS')=='1':opts['args'].append('--single-process')
  if os.environ.get('EG_CHROMIUM'):opts['executable_path']=os.environ['EG_CHROMIUM']
  b=pw.chromium.launch(**opts);page=b.new_page(viewport={'width':1440,'height':900});outside=[];errors=[]
  page.on('pageerror',lambda e:errors.append(str(e)))
  page.on('request',lambda r:outside.append(r.url) if r.url.startswith(('http:','https:')) and not r.url.startswith(q.BASE+'/') else None)
  page.goto(q.BASE);page.wait_for_selector(f'.clip[data-id="{chart["id"]}"]')
  assert page.locator('#localDesign').input_value()=='research_comparison' and page.locator('#refine').is_disabled()
  # Persisted snapshot cannot count as fresh authorization or lookup.
  page.click('#researchComparisonButton')
  assert all(v=='' for v in page.locator('.comparison-qid').evaluate_all('xs=>xs.map(x=>x.value)'))
  assert not page.locator('#comparisonAuthorize').is_checked() and page.locator('#comparisonGenerate').is_disabled()
  page.click('#comparisonClose');page.click('#voiceoverButton');page.locator('#voiceoverEngine').select_option('piper')
  assert page.locator('#voiceoverBatch').is_enabled()
  with page.expect_response('**/api/voiceover/scenes',timeout=180000) as vr:page.click('#voiceoverBatch')
  response=vr.value;assert response.ok,response.text()
  assert response.request.post_data_json['engine']=='piper' and not response.request.post_data_json['cloud_consent']
  q.wait_for_revision(page,base['revision']+1)
  voiced=q.state()['project'];assert voiced['research_comparison']==synth and len(q.track(voiced,'Voice'))==5
  print('Actual local Piper batch committed; native strict export next',flush=True)
  probe={}
  for i,c in enumerate(cards):
   f=round((c['start']+1.2)*30);probe[f]=q.preview(page,f);probe[f].save(q.ROOT/f'card-{i}.png')
  f=round(chart['start']*30)+max(40,chart['graphic']['entry_frames']+10)
  late=q.preview(page,f);probe[f]=late;late.save(q.ROOT/'chart-preview.png')
  geometry=q.check_chart_geometry(page,chart,f/30);preview_bars=q.bar_heights(late,chart,geometry)
  page.screenshot(path=str(q.ROOT/'native-editor.png'));page.locator('#exportQuality').select_option('720p')
  with page.expect_response(lambda r:'/api/export/' in r.url and '/finish' in r.url,timeout=600000) as er:page.click('#export')
  assert er.value.ok,er.value.text();report=er.value.json();mp4=q.DATA/report['url'].lstrip('/');n=round(voiced['duration']*30)
  assert report['frames']==n and mp4.exists()
  streams=json.loads(subprocess.check_output(['ffprobe','-v','error','-show_entries','stream=codec_type,width,height,nb_frames,duration','-of','json',str(mp4)]))['streams']
  video=next(s for s in streams if s['codec_type']=='video');assert (video['width'],video['height'],int(video['nb_frames']))==(720,1280,n)
  assert any(s['codec_type']=='audio' for s in streams)
  subprocess.run(['ffmpeg','-v','error','-xerror','-i',str(mp4),'-f','null','-'],check=True)
  raw=subprocess.check_output(['ffmpeg','-v','error','-xerror','-i',str(mp4),'-an','-vf','scale=90:160:flags=area','-pix_fmt','rgb24','-threads','1','-f','rawvideo','pipe:1'])
  frames=np.frombuffer(raw,np.uint8).reshape(-1,160,90,3);assert len(frames)==n
  metrics=[];contact=Image.new('RGB',(288*len(probe),542),'#101014');draw=ImageDraw.Draw(contact)
  for i,(k,im) in enumerate(probe.items()):
   mae=float(np.mean(abs(frames[k].astype(np.int16)-np.asarray(im.resize((90,160),Image.Resampling.LANCZOS),dtype=np.int16))))
   assert mae<12,(k,mae);metrics.append({'frame':k,'preview_decode_mae':mae})
   name=q.ROOT/f'decoded-{i}.png'
   subprocess.run(['ffmpeg','-v','error','-xerror','-i',str(mp4),'-vf',f'select=eq(n\\,{k})','-frames:v','1','-threads','1','-y',str(name)],check=True)
   im=Image.open(name).convert('RGB')
   if i==len(probe)-1:decoded_bars=q.bar_heights(im,chart,geometry,22)
   im.thumbnail((288,512));contact.paste(im,(i*288,0));draw.text((i*288+12,518),f'Fictional native | frame {k}',fill='white')
  contact.save(q.ROOT/'actual-decoded-contact-sheet.png')
  voice=q.check_audio(voiced,scenes,mp4,report)
  credits=(q.DATA/report['credits_url'].lstrip('/')).read_text()
  assert 'REVIEWED WIKIDATA STRUCTURED DATA' in credits and 'Not independently verified' in credits and 'matching original comparison chart' in credits
  for row in synth['rows']:
   p=row['source'];f=p['facts'][0]
   for exact in [p['label'],f['value'],p['entity_id'],f['statement_id'],p['data_url'],f['source_url']]:assert exact in credits,(exact,credits)
  assert 'user-supplied' not in credits.lower()
  assert not outside and not errors and not q.external_backend,(outside,errors,q.external_backend)
  result={'synthetic_fixture_not_live':True,'frames':n,'duration':voiced['duration'],'preview_decode':metrics,'chart_preview':preview_bars,'chart_decoded':decoded_bars,'voices':voice,'audio_quality':report.get('audio_quality'),'browser_external_requests':outside,'backend_proxy_requests':q.external_backend}
  (q.ROOT/'result.json').write_text(json.dumps(result,indent=2));(q.ROOT/'credits.txt').write_text(credits);(q.ROOT/'project.json').write_text(json.dumps(voiced,indent=2))
  rev=q.state()['revision'];page.click('#undo');q.wait_for_revision(page,rev+1);assert q.same_without_rev(q.state()['project'],initial)
  page.click('#redo');q.wait_for_revision(page,rev+2);assert q.same_without_rev(q.state()['project'],voiced)
  if os.environ.get('EG_TEST_OUTPUT'):
   dest=pathlib.Path(os.environ['EG_TEST_OUTPUT']);dest.mkdir(parents=True,exist_ok=True)
   for f in q.ROOT.iterdir():
    if f.is_file():shutil.copy2(f,dest/f.name)
   shutil.copy2(mp4,dest/'synthetic-native-comparison.mp4')
  print('PASS cfg(test)-generated fictional comparison actual native browser + Piper + strict full decode + provenance + undo/redo',json.dumps(result),q.ROOT,flush=True)
  b.close()
finally:app.terminate();app.wait(timeout=10);proxy.shutdown();proxy.server_close()
