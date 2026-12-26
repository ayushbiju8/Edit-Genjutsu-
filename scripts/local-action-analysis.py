#!/usr/bin/env python3
"""Optional OFFLINE temporal action hypotheses from a fixed official MoViNet.
Only local imported source bytes; no network, upload, learned identity or
guarantee that the predicted action actually occurred. No model downloads.
"""
import argparse
import hashlib
import json
import math
import os
import pathlib
import stat
import subprocess
import sys
import time

MODEL_ID="movinet-a0-stream-kinetics600-int8-v1"
MODEL_SHA="6125b36e2485eeb5cc1fd6206cf5e5d70235593fbc84610d1dce97fe3aa9c2ac"
LABEL_SHA="8dfca4202520ea8291ce0242ef33b006d0a0772b409663c090a2876bc1978dcf"
MODEL_SIZE=3276048
LABEL_SIZE=9209
SIDE=172
FRAME_BYTES=SIDE*SIDE*3
SAMPLE_FPS=5
MAX_WINDOWS=24
MAX_DURATION=300.0
MAX_SOURCE_BYTES=200*1024*1024
TOTAL_SECONDS=100.0
TOP_LABELS=12
FORMATS="mov,mp4,m4a,3gp,3g2,mj2,matroska,webm"

def local_regular(raw,max_bytes,suffixes):
 p=pathlib.Path(raw)
 if not p.is_absolute() or p.suffix.lower() not in suffixes:
  raise ValueError("Use an absolute local file of the supported format")
 info=p.lstat()
 if not stat.S_ISREG(info.st_mode) or not 0<info.st_size<=max_bytes:
  raise ValueError("File must be an ordinary bounded local file")
 return p

def trusted_file(raw,size,sha,suffix):
 p=local_regular(raw,size,{suffix})
 with p.open("rb") as f:data=f.read(size+1)
 if len(data)!=size or hashlib.sha256(data).hexdigest()!=sha:
  raise ValueError("Official action-model asset failed exact size/SHA verification")
 return data

def windows_for(duration,max_windows):
 # Independent 4s temporal windows, ~2.5s spacing when possible. Long
 # sources are sampled evenly across their extent; >96s has coverage gaps.
 # Never claim dense event localization outside sampled windows.
 span=min(duration,4.0)
 n=min(max_windows,max(1,math.ceil(max(0.,duration-span)/2.5)+1))
 if n==1:return [(0.,span)] if duration<=span else [((duration-span)/2,(duration+span)/2)]
 return [(i*(duration-span)/(n-1),i*(duration-span)/(n-1)+span) for i in range(n)]

def decode_window(path,start,end,deadline):
 remaining=deadline-time.monotonic()
 if remaining<=0:raise TimeoutError("Local action analysis exceeded total deadline")
 duration=end-start
 # The official 172x172 / 5fps model expects a center-cropped square
 # RGB input. Keep all actual sampled frame order, no optical interpolation.
 count=min(20,max(1,math.ceil(duration*SAMPLE_FPS-1e-8)))
 rate=max(SAMPLE_FPS,1/duration)
 filt=f"fps=fps={rate:.8f}:start_time=0,scale={SIDE}:{SIDE}:force_original_aspect_ratio=increase:flags=bilinear,crop={SIDE}:{SIDE},format=rgb24"
 cmd=["ffmpeg","-v","error","-nostdin","-threads","2","-protocol_whitelist","file,pipe","-format_whitelist",FORMATS,
      "-ss",f"{start:.6f}","-i",str(path),"-map","0:V:0","-an","-sn","-dn","-filter_threads","1",
      "-t",f"{duration:.6f}","-vf",filt,"-frames:v",str(count),"-pix_fmt","rgb24","-threads:v","1","-f","rawvideo","pipe:1"]
 r=subprocess.run(cmd,stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,timeout=min(10.,remaining),check=False)
 if r.returncode or not r.stdout or len(r.stdout)%FRAME_BYTES or len(r.stdout)>count*FRAME_BYTES:
  raise ValueError("Local video window did not decode within expected bounds")
 if len(r.stdout)//FRAME_BYTES+2<count:
  raise ValueError("Local video window has an incomplete sample sequence")
 return r.stdout

class Model:
 def __init__(self,model_bytes,label_bytes):
  import numpy as np
  from ai_edge_litert.interpreter import Interpreter
  self.np=np
  self.labels=label_bytes.decode("utf-8").splitlines()
  if len(self.labels)!=600 or len(set(self.labels))!=600 or any(not s.strip() for s in self.labels):
   raise ValueError("Invalid official action label vocabulary")
  if model_bytes[4:8]!=b"TFL3":
   raise ValueError("Invalid fixed TensorFlow Lite FlatBuffer")
  # Use verified bytes in memory, not a path re-read after validation.
  self.interpreter=Interpreter(model_content=model_bytes,num_threads=2)
  sig=self.interpreter.get_signature_list()
  if set(sig)!={"serving_default"}:
   raise ValueError("Unexpected fixed model signature")
  self.runner=self.interpreter.get_signature_runner("serving_default")
  self.inputs=self.runner.get_input_details()
  if set(sig["serving_default"]["outputs"])!=set(self.inputs)-{"image"}|{"logits"}:
   raise ValueError("Unexpected streaming-state identity")
  image=self.inputs["image"]
  if tuple(image["shape"])!=(1,1,SIDE,SIDE,3) or image["dtype"]!=np.float32:
   raise ValueError("Unexpected official model input shape/type")
  if len(self.inputs)!=44 or any(v["dtype"] not in (np.float32,np.int32) or v["quantization"]!=(0.0,0) for v in self.inputs.values()):
   raise ValueError("Unexpected official model state tensor contract")
  if sum(int(np.prod(v["shape"]))*np.dtype(v["dtype"]).itemsize for v in self.inputs.values())>16*1024*1024:
   raise ValueError("Fixed streaming model states exceed memory bound")

 def classify(self,raw,deadline):
  np=self.np
  frames=np.frombuffer(raw,dtype=np.uint8).reshape(-1,SIDE,SIDE,3)
  # Explicit fresh zero states for each independently timed window.
  states={name:np.zeros(d["shape"],dtype=d["dtype"]) for name,d in self.inputs.items() if name!="image"}
  for frame in frames:
   if time.monotonic()>deadline:
    raise TimeoutError("Local action analysis exceeded total deadline")
   rgb=frame.astype(np.float32)[None,None,...]/255.0
   output=self.runner(image=rgb,**states)
   logits=output.pop("logits")
   if set(output)!=set(states) or any(output[k].shape!=states[k].shape or output[k].dtype!=states[k].dtype for k in states):
    raise ValueError("Unexpected streaming state output")
   states=output
  z=np.asarray(logits,dtype=np.float64)
  if z.shape!=(1,600) or not np.isfinite(z).all():
   raise ValueError("Invalid local action model logits")
  z=z[0];p=np.exp(z-z.max());p/=p.sum()
  indices=np.argsort(-p,kind="stable")[:TOP_LABELS]
  return [{"label":self.labels[int(i)],"score":round(float(p[i]),9)} for i in indices],len(frames)

def analyze(args):
 duration=args.duration
 if not math.isfinite(duration) or not 0<duration<=MAX_DURATION or not 1<=args.max_windows<=MAX_WINDOWS:
  raise ValueError("Use a duration up to 300 seconds and 1–24 windows")
 video=local_regular(args.video,MAX_SOURCE_BYTES,{".mp4",".mov",".webm",".mkv"})
 before=video.stat()
 model_bytes=trusted_file(args.model,MODEL_SIZE,MODEL_SHA,".tflite")
 label_bytes=trusted_file(args.labels,LABEL_SIZE,LABEL_SHA,".txt")
 deadline=time.monotonic()+TOTAL_SECONDS
 model=Model(model_bytes,label_bytes)
 result=[];sample_count=0
 for start,end in windows_for(duration,args.max_windows):
  raw=decode_window(video,start,end,deadline)
  hypotheses,n=model.classify(raw,deadline)
  sample_count+=n
  result.append({"start":round(start,6),"end":round(end,6),"labels":hypotheses})
 after=video.lstat()
 if not stat.S_ISREG(after.st_mode) or (before.st_dev,before.st_ino,before.st_size,before.st_mtime_ns)!=(after.st_dev,after.st_ino,after.st_size,after.st_mtime_ns):
  raise ValueError("Original video changed during local action analysis")
 return {"model":MODEL_ID,"windows":result,"sample_count":sample_count}

def main():
 p=argparse.ArgumentParser(description=__doc__)
 p.add_argument("--video","--input",dest="video",required=True)
 p.add_argument("--model",required=True)
 p.add_argument("--labels",required=True)
 p.add_argument("--duration",type=float,required=True)
 p.add_argument("--max-windows",type=int,default=MAX_WINDOWS)
 a=p.parse_args()
 try:res=analyze(a)
 except ImportError:print("Optional trusted local LiteRT runtime is unavailable; see setup",file=sys.stderr);return 1
 except (OSError,ValueError,RuntimeError,TimeoutError,subprocess.SubprocessError) as e:
  # Error text stays local stderr; caller fails closed, no partial JSON.
  print("Local action analysis unavailable: "+str(e)[:240],file=sys.stderr);return 1
 print(json.dumps(res,ensure_ascii=False,allow_nan=False,separators=(",",":")))
 return 0
if __name__=="__main__":raise SystemExit(main())
