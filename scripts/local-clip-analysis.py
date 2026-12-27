#!/usr/bin/env python3
"""Offline TinyCLIP visual-context hypotheses from a fixed broad prompt set.
This is still-image/text resemblance across sampled footage, NOT temporal action
recognition, proof of events, identity recognition, or an aesthetic score.
"""
import argparse,hashlib,json,math,pathlib,stat,subprocess,sys,time,re
import os
# Set before importing ONNX Runtime, also for direct offline helper use.
os.environ["ORT_DISABLE_TELEMETRY"]="1"

MODEL_ID="tinyclip-vit8m-16-text3m-yfcc15m-int8-v1"
MODEL_SHA="10921310ddef06557ec1598d1260470a0a4db53f70ffe0deb60b946dcad6d27a"
TOKEN_SHA="6d9109cc838977f3ca94a379eec36aecc7c807e1785cd729660ca2fc0171fb35"
MODEL_SIZE=24281512
TOKEN_SIZE=3642073
SIDE=224
FRAME_BYTES=2*SIDE*SIDE*3
MAX_DURATION=300.
MAX_WINDOWS=24
MAX_SOURCE=200*1024*1024
TOTAL_SECONDS=110.
FPS=1.5
FORMATS="mov,mp4,m4a,3gp,3g2,mj2,matroska,webm"
# Broad fixed library; two short visual descriptions per class, independent
# of any user brief or per-file timestamps. Context distractors deliberately
# distinguish people merely present from activity and scenery from a
# visible subject. Visual similarity never confirms motion or identity.
PROMPTS={
 "birthday party":("a birthday party with people, cake and decorations","a group celebrating a birthday indoors"),
 "birthday cake":("a birthday cake on a table with candles","a close-up of a decorated birthday cake"),
 "blowing out candles":("a person leaning forward blowing out lit birthday candles on a cake","someone blowing toward candle flames on a birthday cake"),
 "lighting candles":("a person lighting candles on a cake with a lighter","hands lighting candle flames on a birthday cake"),
 "cutting cake":("hands cutting a birthday cake with a knife","a person slicing a cake at a party"),
 "eating cake":("a person eating a piece of cake","someone taking a bite of cake from a plate"),
 "sharing cake":("one person feeding a piece of cake to another person by hand","people sharing and passing slices of cake at a party"),
 "cake on table":("a cake sitting on a table with no one touching it","a stationary cake and plates on a dining table"),
 "opening present":("someone unwrapping a wrapped gift","a person opening a present box"),
 "family gathering":("a family gathering together indoors","a group of relatives spending time together"),
 "group portrait":("a group of people posing for a photo","people standing together looking at the camera"),
 "celebrating":("people cheering at a celebration","a joyful group with raised hands at a party"),
 "clapping":("people clapping their hands","a person applauding at an event"),
 "hugging":("people hugging each other","two people embracing"),
 "singing":("a person singing into a microphone","people singing together"),
 "talking":("two people having a conversation","a person speaking to someone nearby"),
 "dancing":("people dancing at a party","a person dancing to music"),
 "person standing":("a person standing indoors","someone standing still in a room"),
 "people waiting":("a group of people standing quietly watching someone","people waiting indoors without doing an action"),
 "person sitting":("a person seated on a chair","someone sitting quietly indoors"),
 "person smiling":("a person smiling toward the camera","a happy face in a candid photograph"),
 "hands close up":("a close-up of hands holding an object","human hands photographed very close"),
 "empty indoor room":("an empty room with furniture and no people","an indoor decoration detail without people"),
 "food on table":("a table filled with food and plates","a meal served on a dining table"),
 "cooking":("a person cooking food in a kitchen","hands preparing ingredients in a kitchen"),
 "drinking":("a person drinking from a cup","someone taking a sip from a glass"),
 "restaurant":("people eating in a restaurant","a restaurant dining area"),
 "walking":("a person walking outside","people walking along a path"),
 "running":("a person running outdoors","someone jogging on a path"),
 # Generic adventure/activity cues. Describe visible equipment, posture and
 # setting, not inferred accomplishments or the location of the source.
 "ice climbing":("a climber in helmet and harness using ice axes against a frozen steep wall","a person climbing steep ice with crampons and ice tools"),
 "rock climbing":("a person in climbing gear gripping holds on a steep rock wall","a climber ascending a rock face with a climbing rope"),
 "mountaineering":("mountaineers wearing backpacks and climbing gear on steep alpine terrain","a person in mountaineering gear ascending a snowy mountain slope"),
 "hiking":("a hiker with a backpack walking along an outdoor trail","a person trekking with hiking gear on a mountain path"),
 "cycling":("a cyclist riding a bicycle outdoors","a person in cycling clothing pedaling a bicycle"),
 "mountain biking":("a rider on a mountain bike on an uneven outdoor trail","a cyclist with a mountain bike on rocky terrain"),
 "trail running":("a person running on a rough mountain or forest trail","an outdoor runner on a narrow natural path"),
 "skiing":("a person wearing skis and using ski poles on a snowy slope","a skier on a snow-covered mountain"),
 "snowboarding":("a snowboarder standing sideways on a board on a snowy slope","a person riding a snowboard downhill"),
 "kayaking":("a person sitting in a kayak holding a double-bladed paddle","a kayaker paddling a small boat on water"),
 "surfing":("a surfer standing on a surfboard on an ocean wave","a person balancing on a surfboard in the sea"),
 "person outdoors":("a clearly visible person in the foreground of an outdoor scene","a medium shot of a human subject in natural surroundings"),
 "distant person landscape":("a tiny distant person barely visible in a very wide landscape","a broad scenic view with a very small human figure far away"),
 "empty rocky terrain":("an empty rocky cliff or scree slope without people","a wide view of bare rocks and mountains without a visible subject"),
 "empty snowy landscape":("an empty snowy mountain or frozen cliff without people","a wide winter landscape of snow and ice with no visible human subject"),
 "playing football":("people playing soccer on a football field","a football game with players and a ball"),
 "playing basketball":("people playing basketball on a court","a basketball player with a ball"),
 "exercising":("a person exercising at a gym","someone doing a fitness workout"),
 "playing video games":("a person playing video games","a gaming screen with game controls"),
 "sports event":("a sports competition with spectators","athletes competing at an event"),
 "music performance":("musicians performing on a stage","a person playing a musical instrument"),
 "motorcycle":("a motorcycle parked outside","a close-up of a motorbike"),
 "riding motorcycle":("a person riding a motorcycle on the road","a motorbike rider travelling"),
 "car":("an automobile parked on a street","a close-up of a car"),
 "road travel":("a road through a scenic landscape","a view from a moving vehicle"),
 "city street":("buildings and traffic on a city street","an urban streetscape"),
 "mountain landscape":("mountains and hills in a scenic landscape","a mountain valley outdoors"),
 "forest":("trees in a green forest","a woodland scene with foliage"),
 "beach":("a sandy beach and the ocean","waves on the seashore"),
 "water":("a river or lake in a landscape","a view of water outdoors"),
 "building":("a building exterior and architecture","the outside of a house or building"),
 "animal":("an animal outdoors","a pet or wild animal"),
 "text or screen":("a screen showing text or graphics","a document or slide with written text"),
 "abstract pattern":("an abstract colorful graphic pattern","a geometric synthetic image without people"),
 "blank frame":("a blank plain colored or black image","an empty solid color background"),
}
# Separate fixed prompt sets for exact prospective crop observations.
# Relative image/text resemblance, never action recognition or probability.
CROP_PROMPTS={
 "surfing":{
  "activity":("a clearly visible surfer riding a breaking wave while standing on a surfboard","a person balancing on a surfboard on the face of an ocean wave"),
  "spectator":("a person standing on the beach watching the waves","a beach spectator looking out to sea without a surfboard"),
  "empty":("ocean waves and foam with no person or board visible","a view of open sea and breaking surf without a visible surfer"),
  "obstructed":("an outdoor coastal view blocked by a foreground fence or vegetation","a partial landscape with the action hidden behind a foreground object"),
  "distant":("a tiny faraway person barely visible on water","a very wide coastal view with a tiny indistinct person"),
  "idle":("a person holding a surfboard standing on shore","a surfboard on beach sand with a person not riding it"),
 },
 "cycling":{
  "activity":("a cyclist riding a mountain bicycle along a dirt trail","a person actively riding a bicycle over an outdoor trail or dirt jump"),
  "spectator":("a person standing beside a dirt track watching cyclists","a spectator standing by a bicycle trail without riding"),
  "empty":("an empty woodland dirt trail with no cyclist","a dirt jump and forest scenery without a visible rider"),
  "obstructed":("a view of the trail blocked by foreground foliage or motion blur","an outdoor scene with the bicycle rider hidden by an obstruction"),
  "distant":("a tiny distant bicyclist barely visible in the landscape","a very wide woodland view with an indistinct small rider"),
  "idle":("a parked bicycle or person standing beside a bicycle","a cyclist standing still with a bicycle"),
 },
 "ice climbing":{
  "activity":("a clearly visible ice climber with ice axes and crampons climbing a frozen waterfall","a person climbing a vertical icy wall using ice tools"),
  "spectator":("a person standing at the base of a frozen cliff watching a climber","an idle person standing beside a frozen waterfall"),
  "empty":("a frozen waterfall and snowy cliff with no human subject","an empty wall of ice and rocks"),
  "obstructed":("a winter mountain scene with the person blocked by foreground rocks","a partial snowy landscape with activity obscured by foreground objects"),
  "distant":("a very wide frozen cliff with a tiny distant indistinct person","a very small human figure in a vast icy landscape"),
  "idle":("a person in winter clothing standing still on snow with climbing equipment","a stationary climber resting at the foot of an icy cliff"),
 },
}
MEAN=(0.48145466,0.4578275,0.40821073)
STD=(0.26862954,0.26130258,0.27577711)

def local_file(raw,max_bytes,suffixes):
 p=pathlib.Path(raw)
 if not p.is_absolute() or p.suffix.lower() not in suffixes:raise ValueError("Use absolute local supported files")
 m=p.lstat()
 if not stat.S_ISREG(m.st_mode) or not 0<m.st_size<=max_bytes:raise ValueError("Use a bounded regular local file")
 return p
def verified(raw,size,sha,ext):
 p=local_file(raw,size,{ext})
 with p.open("rb") as f:b=f.read(size+1)
 if len(b)!=size or hashlib.sha256(b).hexdigest()!=sha:raise ValueError("Fixed TinyCLIP asset SHA or size mismatch")
 return b
def windows_for(duration,cap):
 span=min(duration,4.)
 n=min(cap,max(1,math.ceil(max(0.,duration-span)/2.5)+1))
 if n==1:return [((duration-span)/2,(duration+span)/2)]
 return [(i*(duration-span)/(n-1),i*(duration-span)/(n-1)+span) for i in range(n)]
def decode(path,start,end,deadline):
 span=end-start
 rate=max(FPS,1/span);count=min(6,max(1,math.ceil(span*FPS-1e-8)))
 remaining=deadline-time.monotonic()
 if remaining<=0:raise TimeoutError("Local visual context deadline exceeded")
 # Official CLIP center crop plus complete aspect-fitted view with neutral
 # padding. Both views derived from the same actual sampled timestamp.
 filt=(f"[0:V:0]fps=fps={rate:.8f}:start_time=0,split=2[a][b];"
       f"[a]scale={SIDE}:{SIDE}:force_original_aspect_ratio=increase:flags=bicubic,crop={SIDE}:{SIDE},setsar=1[c];"
       f"[b]scale={SIDE}:{SIDE}:force_original_aspect_ratio=decrease:flags=bicubic,pad={SIDE}:{SIDE}:(ow-iw)/2:(oh-ih)/2:color=0x7b7568,setsar=1[d];"
       "[c][d]hstack=inputs=2,format=rgb24[out]")
 cmd=["ffmpeg","-v","error","-nostdin","-threads","2","-protocol_whitelist","file,pipe","-format_whitelist",FORMATS,
      "-ss",f"{start:.6f}","-i",str(path),"-an","-sn","-dn","-filter_complex_threads","1","-t",f"{span:.6f}",
      "-filter_complex",filt,"-map","[out]","-frames:v",str(count),"-pix_fmt","rgb24","-threads:v","1","-f","rawvideo","pipe:1"]
 r=subprocess.run(cmd,stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,timeout=min(10,remaining),check=False)
 if r.returncode or not r.stdout or len(r.stdout)%FRAME_BYTES or len(r.stdout)>count*FRAME_BYTES or len(r.stdout)//FRAME_BYTES+1<count:
  raise ValueError("Local image views did not decode completely")
 return r.stdout
class Clip:
 def __init__(self,model,tokenizer,prompts=None):
  import numpy as np
  import onnxruntime as ort
  ort.disable_telemetry_events()
  from tokenizers import Tokenizer
  self.np=np
  opt=ort.SessionOptions();opt.intra_op_num_threads=2;opt.inter_op_num_threads=1
  self.session=ort.InferenceSession(model,sess_options=opt,providers=["CPUExecutionProvider"])
  if {x.name for x in self.session.get_inputs()}!={"input_ids","attention_mask","pixel_values"} or {x.name for x in self.session.get_outputs()}!={"logits_per_image","logits_per_text","text_embeds","image_embeds"}:raise ValueError("Unexpected fixed TinyCLIP graph")
  tk=Tokenizer.from_str(tokenizer.decode("utf-8"))
  tk.enable_padding(length=77,pad_id=49407,pad_token="<|endoftext|>");tk.enable_truncation(max_length=77)
  prompts=PROMPTS if prompts is None else prompts
  self.names=list(prompts)
  text=[f"a photo of {p}" for pair in prompts.values() for p in pair]
  enc=tk.encode_batch(text)
  ids=np.array([e.ids for e in enc],dtype=np.int64);mask=np.array([e.attention_mask for e in enc],dtype=np.int64)
  # Cache actual text embeddings once. The graph's logits are verified to be
  # its normalized image/text embedding dot product with one learned scale.
  # Later image-only batches reuse these measured model embeddings, not guesses.
  logits,te,ie=self.session.run(["logits_per_image","text_embeds","image_embeds"],{"input_ids":ids,"attention_mask":mask,"pixel_values":np.zeros((1,3,SIDE,SIDE),np.float32)})
  dot=ie@te.T;valid=np.abs(dot)>1e-5
  scale=float(np.median(logits[valid]/dot[valid]))
  if te.shape!=(len(text),512) or not np.isfinite(te).all() or not 1<=scale<=150 or not np.allclose(logits,dot*scale,atol=1e-3,rtol=1e-4):
   raise ValueError("Unexpected actual TinyCLIP embedding/logit relation")
  self.te=te;self.scale=scale;self.dummy={"input_ids":ids[:1],"attention_mask":mask[:1]}
 def classify(self,raw,deadline):
  np=self.np
  paired=np.frombuffer(raw,np.uint8).reshape(-1,SIDE,2*SIDE,3);n=len(paired)
  # Interleaved actual center-crop and fit views of each sampled frame.
  frames=np.stack((paired[:,:,:SIDE,:],paired[:,:,SIDE:,:]),axis=1).reshape(-1,SIDE,SIDE,3).astype(np.float32)/255.
  frames=(frames-np.asarray(MEAN,np.float32))/np.asarray(STD,np.float32)
  frames=np.ascontiguousarray(frames.transpose(0,3,1,2))
  out=[]
  for off in range(0,len(frames),6):
   if time.monotonic()>deadline:raise TimeoutError("Local visual context deadline exceeded")
   embedding=self.session.run(["image_embeds"],{**self.dummy,"pixel_values":frames[off:off+6]})[0]
   if embedding.shape!=(len(frames[off:off+6]),512) or not np.isfinite(embedding).all():raise ValueError("Invalid actual TinyCLIP output")
   out.append(embedding@self.te.T*self.scale)
  scores=np.concatenate(out,axis=0).reshape(n,2,len(self.names),2).mean(axis=3)
  # Blend the complete frame and official crop, then average the two strongest
  # actual sampled times for each prompt; brief events need not fill 4s.
  per_frame=.45*scores[:,0,:]+.55*scores[:,1,:]
  strongest=np.sort(per_frame,axis=0)[-min(2,n):].mean(axis=0)
  z=strongest-strongest.max();p=np.exp(z);p/=p.sum()
  idx=np.argsort(-p,kind="stable")
  return [{"label":self.names[int(i)],"score":round(float(p[i]),9)} for i in idx],n
def parse_crop_request(raw,duration):
 if len(raw)>16384:raise ValueError("Crop probe request exceeds size limit")
 req=json.loads(raw)
 if not isinstance(req,dict) or set(req)!={"version","activity","frames"} or type(req["version"]) is not int or req["version"]!=1 or type(req["activity"]) is not str or req["activity"] not in CROP_PROMPTS:
  raise ValueError("Invalid fixed crop activity request")
 fs=req["frames"]
 if not isinstance(fs,list) or not 1<=len(fs)<=24:raise ValueError("Invalid crop observations count")
 ids=set()
 for f in fs:
  if not isinstance(f,dict) or set(f)!={"id","time","rect"} or type(f["id"]) is not int or not 0<=f["id"]<=65535 or f["id"] in ids:
   raise ValueError("Invalid crop observation identity")
  ids.add(f["id"])
  t=f["time"];r=f["rect"]
  if type(t) not in (float,int) or not math.isfinite(t) or not 0<=t<duration or not isinstance(r,list) or len(r)!=4 or any(type(x) not in (float,int) or not math.isfinite(x) or not 0<=x<=1 for x in r):
   raise ValueError("Invalid crop time or rectangle")
  l,top,ri,bo=r
  if ri-l<.08 or bo-top<.08:raise ValueError("Crop aperture too small")
 return req
def crop_geometry(path,duration,deadline):
 cmd=["ffprobe","-v","error","-protocol_whitelist","file,pipe","-format_whitelist",FORMATS,
      "-select_streams","V:0","-show_entries","stream=width,height,sample_aspect_ratio,start_time:stream_side_data=rotation:format=duration,start_time","-of","json",str(path)]
 r=subprocess.run(cmd,stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,timeout=min(6,max(.2,deadline-time.monotonic())),check=False)
 if r.returncode or len(r.stdout)>8192:raise ValueError("Local crop geometry unavailable")
 j=json.loads(r.stdout)
 if len(j.get("streams",[]))!=1:raise ValueError("Unsupported display geometry")
 st=j["streams"][0];w=int(st["width"]);h=int(st["height"])
 if not 1<=w<=8192 or not 1<=h<=8192 or w*h>32_000_000:raise ValueError("Unsupported source dimensions")
 sar=st.get("sample_aspect_ratio","1:1")
 if sar in ("N/A","0:1","0:0",""):sar="1:1"
 n,d=map(int,sar.split(":"))
 if n<=0 or d<=0 or not .25<=n/d<=4:raise ValueError("Unsupported display sample ratio")
 rot=0.
 for v in st.get("side_data_list",[]):
  if "rotation" in v:rot=float(v["rotation"])
 if not math.isfinite(rot) or abs(rot/90-round(rot/90))>1e-4:raise ValueError("Unsupported display rotation")
 w=max(1,round(w*n/d))
 if round(rot/90)%2:w,h=h,w
 if not .1<=w/h<=10:raise ValueError("Unsupported display aspect")
 if "start_time" not in j["format"] or "start_time" not in st:raise ValueError("Missing common original crop timestamp origin")
 actual=float(j["format"]["duration"]);start=float(j["format"]["start_time"]);video_start=float(st["start_time"])
 # The dense original detector uses first-video-frame-relative times.
 # Only probe sources with an unambiguous near-zero common origin; other
 # stream/edit-list offsets safely leave visual evidence unavailable.
 if not math.isfinite(actual) or abs(actual-duration)>max(.12,duration*.005) or not math.isfinite(start) or not math.isfinite(video_start) or abs(start)>.005 or abs(video_start-start)>.005:raise ValueError("Ambiguous original crop timestamp origin")
 return w,h,start
def decode_exact_crop(path,t,rect,w,h,start,deadline):
 # Numeric aperture in normalized displayed pixels, rounded conservatively.
 # Scale the display image to bounded square pixels first, then take the
 # prospective aperture only; no full-frame blending or outside pixels.
 scale=min(1.,1024/max(w,h));dw=max(2,round(w*scale));dh=max(2,round(h*scale))
 l,top,ri,bo=rect
 x=max(0,min(dw-2,math.ceil(l*dw)));y=max(0,min(dh-2,math.ceil(top*dh)))
 rw=min(dw-x,math.floor(ri*dw)-x);rh=min(dh-y,math.floor(bo*dh)-y)
 if rw<16 or rh<16:raise ValueError("Prospective aperture too small in display pixels")
 ratio=rw/rh
 if min(abs(ratio/(9/16)-1),abs(ratio/(16/9)-1),abs(ratio-1))>.035:raise ValueError("Unexpected prospective aperture aspect")
 vf=f"scale={dw}:{dh}:flags=area,setsar=1,format=rgb24,showinfo,crop={rw}:{rh}:{x}:{y}:exact=1,scale=224:224:force_original_aspect_ratio=decrease:flags=area,pad=224:224:(ow-iw)/2:(oh-ih)/2:color=0x808080,format=rgb24"
 remaining=deadline-time.monotonic()
 if remaining<.2:raise TimeoutError("Local crop analysis deadline exceeded")
 seek=max(0.,math.floor((t-0.000001)*1e6)/1e6)
 cmd=["ffmpeg","-hide_banner","-nostats","-v","info","-nostdin","-threads","2","-protocol_whitelist","file,pipe","-format_whitelist",FORMATS,"-ss",f"{seek:.6f}","-copyts","-i",str(path),"-map","0:V:0","-an","-sn","-dn","-filter_threads","1","-vf",vf,"-frames:v","1","-f","rawvideo","pipe:1"]
 r=subprocess.run(cmd,stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.PIPE,timeout=min(4,remaining),check=False)
 if r.returncode or len(r.stdout)!=SIDE*SIDE*3 or len(r.stderr)>65536:raise ValueError("Prospective crop decode failed")
 times=re.findall(rb"n:\s*0\s+pts:\s*[-0-9]+\s+pts_time:([-0-9.eE]+)",r.stderr)
 if len(times)!=1:raise ValueError("Missing or ambiguous crop timestamp evidence")
 actual=float(times[0])-start
 if not math.isfinite(actual) or abs(actual-t)>.075:raise ValueError("Crop timestamp not close to observed source sample")
 return r.stdout,actual
def analyze_crops(a):
 if not math.isfinite(a.duration) or not 0<a.duration<=MAX_DURATION:raise ValueError("Invalid source duration")
 req=parse_crop_request(a.crop_probe,a.duration)
 video=local_file(a.video,MAX_SOURCE,{".mp4",".mov",".mkv",".webm"});before=video.stat()
 model=verified(a.model,MODEL_SIZE,MODEL_SHA,".onnx");tok=verified(a.tokenizer,TOKEN_SIZE,TOKEN_SHA,".json")
 deadline=time.monotonic()+40.
 w,h,start=crop_geometry(video,a.duration,deadline)
 clip=Clip(model,tok,CROP_PROMPTS[req["activity"]]);np=clip.np
 raw=[];actual=[]
 for f in req["frames"]:
  img,t=decode_exact_crop(video,f["time"],f["rect"],w,h,start,deadline)
  raw.append(np.frombuffer(img,np.uint8).reshape(SIDE,SIDE,3));actual.append(t)
 frames=np.ascontiguousarray(((np.stack(raw).astype(np.float32)/255.-np.asarray(MEAN,np.float32))/np.asarray(STD,np.float32)).transpose(0,3,1,2))
 scores=[]
 for off in range(0,len(frames),6):
  if time.monotonic()>deadline:raise TimeoutError("Crop model deadline exceeded")
  emb=clip.session.run(["image_embeds"],{**clip.dummy,"pixel_values":frames[off:off+6]})[0]
  if emb.shape!=(len(frames[off:off+6]),512) or not np.isfinite(emb).all():raise ValueError("Invalid crop embeddings")
  scores.append((emb@clip.te.T).reshape(-1,len(clip.names),2).mean(axis=2))
 scores=np.concatenate(scores)
 if not np.isfinite(scores).all() or np.max(np.abs(scores))>1.00001:raise ValueError("Invalid crop similarities")
 after=video.lstat()
 if not stat.S_ISREG(after.st_mode) or (before.st_dev,before.st_ino,before.st_size,before.st_mtime_ns,before.st_ctime_ns)!=(after.st_dev,after.st_ino,after.st_size,after.st_mtime_ns,after.st_ctime_ns):raise ValueError("Original video changed during crop analysis")
 return {"model":MODEL_ID,"version":1,"activity":req["activity"],"display_width":w,"display_height":h,"observations":[{"id":f["id"],"time":f["time"],"actual_time":round(t,6),"scores":[round(float(x),8) for x in v]} for f,t,v in zip(req["frames"],actual,scores)]}
def analyze(a):
 if not math.isfinite(a.duration) or not 0<a.duration<=MAX_DURATION or not 1<=a.max_windows<=MAX_WINDOWS:raise ValueError("Use a duration up to 300s and 1–24 windows")
 video=local_file(a.video,MAX_SOURCE,{".mp4",".mov",".mkv",".webm"});before=video.stat()
 model=verified(a.model,MODEL_SIZE,MODEL_SHA,".onnx")
 tok=verified(a.tokenizer,TOKEN_SIZE,TOKEN_SHA,".json")
 deadline=time.monotonic()+TOTAL_SECONDS;clip=Clip(model,tok);out=[];count=0
 for start,end in windows_for(a.duration,a.max_windows):
  labels,n=clip.classify(decode(video,start,end,deadline),deadline);count+=n
  out.append({"start":round(start,6),"end":round(end,6),"labels":labels})
 after=video.lstat()
 if not stat.S_ISREG(after.st_mode) or (before.st_dev,before.st_ino,before.st_size,before.st_mtime_ns)!=(after.st_dev,after.st_ino,after.st_size,after.st_mtime_ns):raise ValueError("Original video changed during local context analysis")
 return {"model":MODEL_ID,"sample_count":count,"windows":out}
def main():
 p=argparse.ArgumentParser(description=__doc__)
 p.add_argument("--video","--input",dest="video",required=True)
 p.add_argument("--model",required=True);p.add_argument("--tokenizer","--labels",dest="tokenizer",required=True)
 p.add_argument("--duration",type=float,required=True);p.add_argument("--max-windows",type=int,default=MAX_WINDOWS);p.add_argument("--crop-probe")
 try:
  a=p.parse_args();out=analyze_crops(a) if a.crop_probe is not None else analyze(a)
 except ImportError:print("Optional trusted ONNX Runtime/tokenizer unavailable",file=sys.stderr);return 1
 except (OSError,ValueError,RuntimeError,TimeoutError,subprocess.SubprocessError) as e:print("Local visual context unavailable: "+str(e)[:240],file=sys.stderr);return 1
 print(json.dumps(out,allow_nan=False,ensure_ascii=False,separators=(",",":")));return 0
if __name__=="__main__":raise SystemExit(main())
