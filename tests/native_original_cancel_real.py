"""Cancel actual native decoder with original VP8 batch in flight.
Input supplied by authorized user/CC0 test fixture; no timeline mutation."""
import os,sys,json,time,pathlib,subprocess,urllib.request,urllib.error,threading,shutil
root=pathlib.Path(sys.argv[1]).resolve();binary=pathlib.Path(sys.argv[2]).resolve()
data=root/'cancel-native-data';data.mkdir(exist_ok=False)
for n in ['projects','media']:shutil.copytree(root/'v032-baseline/native-data'/n,data/n)
shutil.copyfile(root/'v032-baseline/native-data/active.json',data/'active.json')
port=17994;base=f'http://127.0.0.1:{port}'
app=subprocess.Popen([str(binary)],env=dict(os.environ,EG_DATA=str(data),EG_PORT=str(port),EG_OPEN_BROWSER='0'),stdout=(root/'native-cancel-server.log').open('w'),stderr=subprocess.STDOUT)
def get(path):return json.load(urllib.request.urlopen(base+path,timeout=5))
def req(path,body):
 r=urllib.request.Request(base+path,json.dumps(body).encode(),headers={'x-eg-token':token,'x-eg-project':project,'content-type':'application/json'},method='POST')
 try:
  with urllib.request.urlopen(r,timeout=40) as f:return f.status,f.headers.get('content-type'),f.read()
 except urllib.error.HTTPError as e:return e.code,e.headers.get('content-type'),e.read()
try:
 for _ in range(120):
  try:token=get('/api/session')['token'];state=get('/api/state');break
  except OSError:time.sleep(.1)
 else:raise RuntimeError('native app unavailable')
 project=state['project_id'];p=state['project'];status,_,b=req('/api/export',dict(revision=p['revision'],quality='720p',original_decoder='native'));assert status==200,b
 job=json.loads(b);clip=next(c for c in p['clips'] if c['track']=='Media' and c['start']==0);timing=job['video_timing'][clip['asset_id']]
 import bisect
 idx=bisect.bisect_right(timing['pts'],clip['source_in']+.00125)-1
 outcome=[]
 def request():outcome.append(req(f"/api/export/{job['id']}/original-frame",dict(output_frame=0,composition_frame=0,clip_id=clip['id'],expected_index=idx)))
 t=threading.Thread(target=request);t.start();time.sleep(.12)
 start=time.monotonic();status,_,b=req(f"/api/export/{job['id']}/abort",{})
 t.join(timeout=10);elapsed=time.monotonic()-start
 assert status==200 and not t.is_alive() and len(outcome)==1,(status,b,outcome)
 native_status,ctype,body=outcome[0];assert native_status!=200 and ctype!='image/png',(native_status,ctype,len(body))
 assert not list((data/'exports').glob('*.mp4')) and not list((data/'frames').glob('*/render.mp4'))
 result=dict(native_status=native_status,error=body.decode(errors='replace'),abort_seconds=elapsed,no_committed_output=True)
 (root/'native-cancel-result.json').write_text(json.dumps(result,indent=2));print('PASS actual native original cancellation',result,flush=True)
finally:app.terminate();app.wait(timeout=15)
