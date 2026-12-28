#!/usr/bin/env python3
"""Bounded offline OpenCV Zoo NanoDet observations, not identity or action recognition.

The exact model is distributed with Apache-2.0 by OpenCV Zoo:
https://github.com/opencv/opencv_zoo/tree/main/models/object_detection_nanodet
Pre/postprocessing adapted from OpenCV Zoo nanodet.py and demo.py (Apache-2.0);
this implementation uses NumPy and ONNX Runtime, normalized source coordinates,
class-separated NMS, and a bounded optional spatial tile pass.
"""
import argparse
import hashlib
import json
import math
import os
import pathlib
import re
import selectors
import signal
import stat
import subprocess
import sys
import tempfile
import time

os.environ["ORT_DISABLE_TELEMETRY"] = "1"
MODEL = "opencv-nanodet-2022nov-fp32-v1"
MODEL_SHA = "4b82da9944b88577175ee23a459dce2e26e6e4be573def65b1055dc2d9720186"
MODEL_BYTES = 3800954
FORMATS = "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm"
SIDE = 416
DECODE_SIDE = 832
MAX_SOURCE = 200 * 1024 * 1024
MAX_DURATION = 300.
MAX_SAMPLES = 120
MAX_BOXES = 12
MAX_TILES = 3
MAX_TILE_FRAMES = 60
TOTAL_SECONDS = 100.
CONF = .35
TILE_CONF = .42
CLASSES = (
    "person","bicycle","car","motorcycle","airplane","bus","train","truck","boat",
    "traffic light","fire hydrant","stop sign","parking meter","bench","bird","cat","dog",
    "horse","sheep","cow","elephant","bear","zebra","giraffe","backpack","umbrella",
    "handbag","tie","suitcase","frisbee","skis","snowboard","sports ball","kite",
    "baseball bat","baseball glove","skateboard","surfboard","tennis racket","bottle",
    "wine glass","cup","fork","knife","spoon","bowl","banana","apple","sandwich",
    "orange","broccoli","carrot","hot dog","pizza","donut","cake","chair","couch",
    "potted plant","bed","dining table","toilet","tv","laptop","mouse","remote",
    "keyboard","cell phone","microwave","oven","toaster","sink","refrigerator","book",
    "clock","vase","scissors","teddy bear","hair drier","toothbrush",
)
# This pinned graph actually exports three FPN levels, unlike the generic
# newer demo's four-level/alternating output assumptions. Bind by verified
# tensor name and shape, not ONNX Runtime's list iteration order.
LEVELS = ((8,"792","795"),(16,"814","817"),(32,"836","839"))
PTS = re.compile(rb"\bn:\s*(\d+)\s+pts:\s*-?\d+\s+pts_time:\s*([-+0-9.eE]+)\s")
def remaining(deadline):
    r = deadline-time.monotonic()
    if r <= 0:
        raise TimeoutError("Local object detection deadline exceeded")
    return r

def file_info(raw, cap, suffixes):
    p = pathlib.Path(raw)
    if not p.is_absolute() or p.suffix.lower() not in suffixes:
        raise ValueError("Use an absolute supported local file")
    s = p.lstat()
    if not stat.S_ISREG(s.st_mode) or not 0 < s.st_size <= cap:
        raise ValueError("Use a bounded regular local file")
    return p,s

def fingerprint(st):
    return (st.st_dev,st.st_ino,st.st_size,st.st_mtime_ns,st.st_ctime_ns)

def check_unchanged(p,st):
    a=p.lstat()
    if not stat.S_ISREG(a.st_mode) or fingerprint(a)!=fingerprint(st):
        raise ValueError("Original local file changed during analysis")

def verified_model(raw):
    p,s = file_info(raw,MODEL_BYTES,{".onnx"})
    with p.open("rb") as f:
        data=f.read(MODEL_BYTES+1)
    check_unchanged(p,s)
    if len(data)!=MODEL_BYTES or hashlib.sha256(data).hexdigest()!=MODEL_SHA:
        raise ValueError("Pinned NanoDet ONNX size or SHA mismatch")
    return data

def parse_classes(s):
    parts=s.split(",")
    if len(parts)>12 or len(set(parts))!=len(parts) or any(x not in CLASSES for x in parts):
        raise ValueError("Unsupported or duplicate detector classes")
    return tuple(CLASSES.index(x) for x in parts)

def display_geometry(stream):
    w,h=int(stream["width"]),int(stream["height"])
    if not 1<=w<=8192 or not 1<=h<=8192:
        raise ValueError("Unsupported video size")
    sar=stream.get("sample_aspect_ratio","1:1")
    if sar in ("N/A","0:1","0:0",""):
        sar="1:1"
    n,d=map(int,sar.split(":"))
    if n<=0 or d<=0 or not .25<=n/d<=4.:
        raise ValueError("Unsupported sample aspect ratio")
    rotation=0.
    for info in stream.get("side_data_list",[]):
        if "rotation" in info:
            rotation=float(info["rotation"])
    if not math.isfinite(rotation) or abs(rotation/90-round(rotation/90))>1e-4:
        raise ValueError("Unsupported video display rotation")
    w=max(1,round(w*n/d))
    if round(rotation/90)%2:
        w,h=h,w
    if not .1<=w/h<=10.:
        raise ValueError("Unsupported display aspect")
    return w,h

def probe(path,duration,deadline):
    cmd=["ffprobe","-v","error","-protocol_whitelist","file,pipe","-format_whitelist",FORMATS,
         "-select_streams","V:0","-show_entries","stream=width,height,sample_aspect_ratio:stream_side_data=rotation:format=duration","-of","json",str(path)]
    r=subprocess.run(cmd,stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,
                     timeout=min(8.,remaining(deadline)),check=False)
    if r.returncode or len(r.stdout)>8192:
        raise ValueError("Local source probe failed")
    j=json.loads(r.stdout)
    if len(j.get("streams",[]))!=1:
        raise ValueError("Unsupported source video stream")
    actual=float(j["format"]["duration"])
    if not math.isfinite(actual) or actual<=0 or abs(actual-duration)>max(.12,duration*.005):
        raise ValueError("Source duration differs from requested timeline")
    return display_geometry(j["streams"][0])

def sized(w,h,limit):
    scale=min(1.,limit/max(w,h))
    return max(1,round(w*scale)),max(1,round(h*scale))

def sample_count(duration,cap):
    return min(cap,max(1,math.ceil(duration*2.)))

def parse_times(log,duration,expected):
    pts=[]
    for m in PTS.finditer(log):
        i,t=int(m.group(1)),float(m.group(2))
        if i!=len(pts) or not math.isfinite(t) or t<-.00001 or t>duration+.05 or (pts and t<=pts[-1]):
            raise ValueError("Invalid local decoded frame timestamps")
        pts.append(max(0.,t))
    if len(pts)!=expected:
        raise ValueError("Incomplete local timestamp evidence")
    return pts

def parse_exact_times(log,duration,requested):
    config=re.findall(rb"Parsed_showinfo[^\n]*config in time_base: (\d+)/(\d+),",log)
    if len(config)!=1:raise ValueError("Missing original timestamp timebase")
    num,den=map(int,config[0])
    if not 1<=num<=1000000000 or not 1<=den<=1000000000:raise ValueError("Invalid original timestamp timebase")
    records=re.findall(rb"Parsed_showinfo[^\n]*\bn:\s*(\d+)\s+pts:\s*(-?\d+)\s+pts_time:([^\s]+)",log)
    if len(records)!=len(requested):raise ValueError("Incomplete exact original timestamp evidence")
    pts=[];last=-1
    for i,((index,tick,shown),want) in enumerate(zip(records,requested)):
        index,tick,shown=int(index),int(tick),float(shown)
        t=tick*num/den
        if index!=i or tick<=last or not math.isfinite(shown) or abs(shown-t)>0.001 or not 0<=t<duration or abs(t-want)>1e-7:
            raise ValueError("Exact original timestamp mismatch")
        last=tick;pts.append(t)
    return pts

def read_frame(pipe,selector,n,deadline):
    out=bytearray()
    while len(out)<n:
        if not selector.select(remaining(deadline)):
            raise TimeoutError("Local video decode deadline exceeded")
        chunk=os.read(pipe.fileno(),min(65536,n-len(out)))
        if not chunk:
            if not out:
                return None
            raise ValueError("Incomplete raw video frame")
        out.extend(chunk)
    return out

def parse_ranges(raw,duration):
    if raw is None:
        return None
    result=json.loads(raw)
    if not isinstance(result,list) or not 1<=len(result)<=24:
        raise ValueError("Invalid bounded detector ranges")
    ranges=[];last=-1.;total=0.
    for pair in result:
        if not isinstance(pair,list) or len(pair)!=2 or any(isinstance(x,bool) or not isinstance(x,(int,float)) for x in pair):
            raise ValueError("Invalid detector range")
        a,b=map(float,pair)
        if not math.isfinite(a) or not math.isfinite(b) or a<0 or a<last-1e-6 or b<=a or b>duration+1e-6:
            raise ValueError("Invalid detector source interval")
        ranges.append((a,b));last=b;total+=b-a
    if total>60.00001:
        raise ValueError("Detector interval budget exceeds 60 seconds")
    return ranges

def parse_foreground_regions(raw,duration):
    if raw is None:return None
    if len(raw)>4096:raise ValueError("Foreground observation request exceeded bound")
    result=json.loads(raw)
    if not isinstance(result,list) or not 5<=len(result)<=16:
        raise ValueError("Invalid foreground observations")
    out=[]
    for item in result:
        if not isinstance(item,list) or len(item)!=5 or any(isinstance(v,bool) or not isinstance(v,(int,float)) or not math.isfinite(v) for v in item):
            raise ValueError("Invalid foreground observation")
        t,l,y,r,b=map(float,item)
        if not 0<=t<duration or (out and not .17-1e-6<=t-out[-1][0]<=.5+1e-6) or not (0<=l<r<=1 and 0<=y<b<=1 and .015<=r-l<=.5+1e-6 and .06<=b-y<=.75+1e-6):
            raise ValueError("Invalid foreground geometry or timestamp")
        out.append((t,l,y,r,b))
    if not .8-1e-6<=out[-1][0]-out[0][0]<=5.0+1e-6:
        raise ValueError("Invalid foreground observation duration")
    return out

def decoded_frames(path,duration,cap,w,h,deadline,consume,ranges=None,exact=None):
    if exact is not None:
        if ranges is not None or not 5<=len(exact)<=min(16,cap):
            raise ValueError("Invalid exact source observation request")
        wanted=output_cap=len(exact)
        # Each target is an independently observed actual original PTS.
        # The first frame at each threshold must verify exactly below.
        expr="+".join(f"eq(selected_n,{i})*gte(t,{max(0.,t-1e-7):.9f})" for i,t in enumerate(exact))
    elif ranges:
        total=sum(b-a for a,b in ranges)
        wanted=min(cap,max(1,math.ceil(total*5.)))
        step=max(0.18,total/wanted)
        # Original timestamps, disjoint selected source intervals only.
        # Do not use an fps filter, duplicate a frame, or reset time per shot.
        inside="+".join(f"between(t,{a:.9f},{b-1e-7:.9f})" for a,b in ranges)
        expr=f"({inside})*if(isnan(prev_selected_t),1,gte(t-prev_selected_t,{step:.9f}))"
        output_cap=cap
    else:
        wanted=sample_count(duration,cap)
        step=duration/wanted
        expr=f"gte(t,selected_n*{step:.9f})"
        output_cap=wanted
    filt=(f"setpts=PTS-STARTPTS,select='{expr}',"
          f"showinfo,scale={w}:{h}:flags=area,setsar=1,format=rgb24")
    cmd=["ffmpeg","-hide_banner","-loglevel","info","-nostats","-nostdin","-threads","2",
         "-protocol_whitelist","file,pipe","-format_whitelist",FORMATS,"-t",f"{duration+.05:.6f}",
         "-i",str(path),"-map","0:V:0","-an","-sn","-dn","-filter_threads","1",
         "-vf",filt,"-frames:v",str(output_cap),"-fps_mode","passthrough",
         "-c:v","rawvideo","-threads:v","1","-f","rawvideo","pipe:1"]
    records=[]
    with tempfile.TemporaryFile() as err:
        child=subprocess.Popen(cmd,stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=err)
        try:
            with selectors.DefaultSelector() as sel:
                sel.register(child.stdout,selectors.EVENT_READ)
                while len(records)<output_cap:
                    raw=read_frame(child.stdout,sel,w*h*3,deadline)
                    if raw is None:
                        break
                    records.append(bytes(raw) if exact is not None else consume(raw))
                if read_frame(child.stdout,sel,1,deadline) is not None:
                    raise ValueError("Unexpected extra raw video output")
            if child.wait(timeout=remaining(deadline)):
                raise ValueError("Local video decoding failed")
            if not records or len(records)<max(1,math.floor(wanted*.65) if ranges else wanted-2):
                raise ValueError("Incomplete local source sample coverage")
            err.seek(0)
            log=err.read(512*1024+1)
            if len(log)>512*1024:
                raise ValueError("Local timestamp log exceeded bound")
            times=parse_exact_times(log,duration,exact) if exact is not None else parse_times(log,duration,len(records))
            if ranges and any(not any(a-1e-6<=t<b+1e-6 for a,b in ranges) for t in times):
                raise ValueError("Detector sample escaped requested source intervals")
        finally:
            if child.poll() is None:
                child.kill()
                child.wait()
            child.stdout.close()
    # Exact original ROI inference is deferred until every timestamp and
    # the bounded complete byte sequence have been independently checked.
    if exact is not None:records=[consume(raw) for raw in records]
    return [{"time":round(t,6),"boxes":box} for t,box in zip(times,records)]

def resize_rgb(np,image,w,h):
    oh,ow=image.shape[:2]
    if (ow,oh)==(w,h):
        return image
    def axis(old,new):
        a=np.clip((np.arange(new,dtype=np.float32)+.5)*old/new-.5,0,old-1)
        lo=np.floor(a).astype(np.int64)
        return lo,np.minimum(lo+1,old-1),a-lo
    x0,x1,xf=axis(ow,w);y0,y1,yf=axis(oh,h)
    row=image[:,x0,:]*(1-xf[None,:,None])+image[:,x1,:]*xf[None,:,None]
    out=row[y0,:,:]*(1-yf[:,None,None])+row[y1,:,:]*yf[:,None,None]
    return np.ascontiguousarray(np.clip(np.rint(out),0,255).astype(np.uint8))

def letterbox(np,image):
    h,w=image.shape[:2]
    sw=max(1,int(w*SIDE/max(w,h)));sh=max(1,int(h*SIDE/max(w,h)))
    left=(SIDE-sw)//2;top=(SIDE-sh)//2
    canvas=np.zeros((SIDE,SIDE,3),dtype=np.uint8)
    canvas[top:top+sh,left:left+sw]=resize_rgb(np,image,sw,sh)
    return canvas,(left,top,sw,sh)

def map_box(coords,pad,region,full):
    left,top,sw,sh=pad;rx,ry,rw,rh=region;fw,fh=full
    x1,y1,x2,y2=coords
    raw_area=max(0.,x2-x1)*max(0.,y2-y1)
    x1=max(left,x1);x2=min(left+sw,x2);y1=max(top,y1);y2=min(top+sh,y2)
    area=max(0.,x2-x1)*max(0.,y2-y1)
    if raw_area<=0 or area/raw_area<.55:
        return None
    v=((rx+(x1-left)*rw/sw)/fw,(ry+(y1-top)*rh/sh)/fh,
       (rx+(x2-left)*rw/sw)/fw,(ry+(y2-top)*rh/sh)/fh)
    v=tuple(max(0.,min(1.,float(x))) for x in v)
    if v[2]-v[0]<.004 or v[3]-v[1]<.004:
        return None
    return v

def iou(a,b):
    inter=max(0.,min(a[2],b[2])-max(a[0],b[0]))*max(0.,min(a[3],b[3])-max(a[1],b[1]))
    union=(a[2]-a[0])*(a[3]-a[1])+(b[2]-b[0])*(b[3]-b[1])-inter
    return inter/union if union>0 else 0.

def nms(items,threshold=.6):
    keep=[]
    for cls,score,b in sorted(items,key=lambda x:(-x[1],x[0],x[2])):
        if not any(cls==c and iou(b,q)>threshold for c,_,q in keep):
            keep.append((cls,score,b))
            if len(keep)>=MAX_BOXES:
                break
    return keep

def tiles(w,h):
    extent=min(w,h,SIDE)
    if max(w,h)<1.25*extent or extent<96:
        return []
    if w>=h:
        return [(x,(h-extent)//2,extent,extent) for x in sorted({0,(w-extent)//2,w-extent})][:MAX_TILES]
    return [((w-extent)//2,y,extent,extent) for y in sorted({0,(h-extent)//2,h-extent})][:MAX_TILES]

class Detector:
    def __init__(self,model,classes,tiled):
        import numpy as np
        import onnxruntime as ort
        ort.disable_telemetry_events()
        self.np=np;self.classes=set(classes);self.tiled=tiled;self.tile_frames=0
        self.primary_tiling=0 if tuple(classes) in ((0,37),(0,1)) else None
        opt=ort.SessionOptions();opt.intra_op_num_threads=2;opt.inter_op_num_threads=1;opt.log_severity_level=3
        self.session=ort.InferenceSession(model,sess_options=opt,providers=["CPUExecutionProvider"])
        ins={x.name:(x.shape,x.type) for x in self.session.get_inputs()}
        outs={x.name:(x.shape,x.type) for x in self.session.get_outputs()}
        wanted={name:([1,(SIDE//stride)**2,n],"tensor(float)") for stride,cl,box in LEVELS for name,n in [(cl,80),(box,32)]}
        if ins!={"input.1":([1,3,SIDE,SIDE],"tensor(float)")} or outs!=wanted:
            raise ValueError("Unexpected pinned detector graph")
        self.names=[name for _,cl,box in LEVELS for name in (cl,box)]
        self.anchors=[]
        for stride,_,_ in LEVELS:
            coords=np.arange(SIDE//stride,dtype=np.float32)*stride+(.5*(stride-1))
            x,y=np.meshgrid(coords,coords);self.anchors.append(np.column_stack((x.ravel(),y.ravel())))
        self.mean=np.array([103.53,116.28,123.675],dtype=np.float32)
        self.std=np.array([57.375,57.12,58.395],dtype=np.float32)

    def detect(self,img,region,full,deadline,conf):
        np=self.np
        remaining(deadline)
        canvas,pad=letterbox(np,img)
        blob=np.ascontiguousarray(((canvas.astype(np.float32)-self.mean)/self.std).transpose(2,0,1)[None])
        outs=self.session.run(self.names,{"input.1":blob})
        remaining(deadline)
        result=[]
        for idx,(stride,_,_) in enumerate(LEVELS):
            c=outs[idx*2][0];d=outs[idx*2+1][0]
            count=(SIDE//stride)**2
            if c.shape!=(count,80) or d.shape!=(count,32) or not np.isfinite(c).all() or not np.isfinite(d).all() or c.min()<-1e-5 or c.max()>1.00001:
                raise ValueError("Invalid detector output")
            cls=np.argmax(c,axis=1);scores=np.max(c,axis=1)
            inds=[i for i in np.argsort(-scores,kind="stable")[:1000] if scores[i]>=conf and int(cls[i]) in self.classes]
            if not inds:
                continue
            dist=d[inds].reshape(-1,4,8)
            ex=np.exp(dist-dist.max(axis=2,keepdims=True))
            dist=(ex/ex.sum(axis=2,keepdims=True))@np.arange(8,dtype=np.float32)*stride
            centers=self.anchors[idx][inds]
            coords=np.column_stack((centers[:,0]-dist[:,0],centers[:,1]-dist[:,1],centers[:,0]+dist[:,2],centers[:,1]+dist[:,3]))
            for i,b in zip(inds,coords):
                v=map_box(b,pad,region,full)
                if v is not None:
                    result.append((int(cls[i]),float(scores[i]),v))
        return nms(result)

    def frame(self,raw,w,h,deadline):
        img=self.np.frombuffer(raw,self.np.uint8).reshape(h,w,3)
        hits=self.detect(img,(0,0,w,h),(w,h),deadline,CONF)
        robust=any(score>=.50 and max(b[2]-b[0],b[3]-b[1])>=.10 and (self.primary_tiling is None or cls==self.primary_tiling) for cls,score,b in hits)
        regions=tiles(w,h)
        if self.tiled and regions and not robust and self.tile_frames<MAX_TILE_FRAMES:
            self.tile_frames+=1
            for x,y,tw,th in regions:
                hits.extend(self.detect(img[y:y+th,x:x+tw],(x,y,tw,th),(w,h),deadline,TILE_CONF))
            hits=nms(hits,.45)
        return [{"class_id":cls,"label":CLASSES[cls],"score":round(score,6),
                 "x1":round(b[0],6),"y1":round(b[1],6),"x2":round(b[2],6),"y2":round(b[3],6)}
                for cls,score,b in hits]

def analyze(a):
    if not math.isfinite(a.duration) or not 0<a.duration<=MAX_DURATION or not 1<=a.max_samples<=MAX_SAMPLES:
        raise ValueError("Use a duration up to 300s and 1–120 samples")
    classes=parse_classes(a.classes)
    path,before=file_info(a.video,MAX_SOURCE,{".mp4",".mov",".mkv",".webm"})
    verified=verified_model(a.model)
    deadline=time.monotonic()+TOTAL_SECONDS
    dw,dh=probe(path,a.duration,deadline);w,h=sized(dw,dh,DECODE_SIDE if a.tiled else SIDE)
    regions=parse_foreground_regions(a.foreground_regions,a.duration)
    if regions is not None:
        # Selection-only independent detector tile on exact original
        # observed geometry, never a rendered crop or a mixed track.
        if a.ranges is not None or classes not in ((0,1),(0,37)) or a.duration>60. or not a.tiled or a.max_samples!=16 or not 1.5<=dw/dh<=2.0:
            raise ValueError("Invalid foreground selection route")
        model=Detector(verified,classes,False)
        i=0
        def tile(raw):
            nonlocal i
            if i>=len(regions):raise ValueError("Unexpected original observation")
            _,l,y,r,b=regions[i];i+=1
            cx,cy=(l+r)*w/2,(y+b)*h/2
            extent=max(round(w*.20),min(w,h,math.ceil(max((r-l)*w,(b-y)*h)*1.6)))
            x=max(0,min(w-extent,round(cx-extent/2)));q=max(0,min(h-extent,round(cy-extent/2)))
            img=model.np.frombuffer(raw,model.np.uint8).reshape(h,w,3)
            hits=model.detect(img[q:q+extent,x:x+extent],(x,q,extent,extent),(w,h),deadline,TILE_CONF)
            return [{"class_id":cls,"label":CLASSES[cls],"score":round(score,6),"x1":round(rect[0],6),"y1":round(rect[1],6),"x2":round(rect[2],6),"y2":round(rect[3],6)} for cls,score,rect in hits if cls==0]
        frames=decoded_frames(path,a.duration,a.max_samples,w,h,deadline,tile,exact=[r[0] for r in regions])
    else:
        model=Detector(verified,classes,a.tiled)
        ranges=parse_ranges(a.ranges,a.duration)
        frames=decoded_frames(path,a.duration,a.max_samples,w,h,deadline,lambda raw:model.frame(raw,w,h,deadline),ranges)
    check_unchanged(path,before)
    return {"model":MODEL,"sample_count":len(frames),"display_width":dw,"display_height":dh,"frames":frames}

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--video",required=True);p.add_argument("--model",required=True)
    p.add_argument("--duration",type=float,required=True)
    p.add_argument("--max-samples",type=int,default=MAX_SAMPLES)
    p.add_argument("--classes",default="person,bicycle,car,motorcycle")
    p.add_argument("--tiled",action="store_true",help="Enable bounded conditional spatial tiling")
    p.add_argument("--ranges",help="Bounded JSON list of selected disjoint source intervals (seconds)")
    p.add_argument("--foreground-regions",help="Internal bounded exact original timestamps and normalized selection-only detector tiles")
    try:
        result=analyze(p.parse_args())
    except ImportError:
        print("Optional local detector runtime unavailable",file=sys.stderr);return 1
    except (OSError,ValueError,KeyError,RuntimeError,TimeoutError,subprocess.SubprocessError):
        print("Local object detection failed; no observations produced",file=sys.stderr);return 1
    print(json.dumps(result,ensure_ascii=True,allow_nan=False,separators=(",",":")));return 0
if __name__=="__main__":
    signal.signal(signal.SIGTERM,lambda *_:sys.exit(1))
    raise SystemExit(main())
