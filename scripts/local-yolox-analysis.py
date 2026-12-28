#!/usr/bin/env python3
"""Optional local OpenCV Zoo YOLOX-s FP32 visual box recovery.

Model: OpenCV Zoo object_detection_yolox_2022nov.onnx, Apache-2.0.
Preprocessing/grid decode follows the public OpenCV Zoo demo (also
Apache-2.0), implemented with the existing NumPy/ONNX Runtime stack.
No network, user prompts, identities, or inferred event claims.
"""
import argparse
import hashlib
import importlib.util
import json
import math
import os
import pathlib
import signal
import subprocess
import sys
import time

os.environ["ORT_DISABLE_TELEMETRY"]="1"
MODEL="opencv-yolox-s-2022nov-fp32-v1"
MODEL_SHA="c5c2d13e59ae883e6af3b45daea64af4833a4951c92d116ec270d9ddbe998063"
MODEL_BYTES=35858002
SIDE=640
BASE=pathlib.Path(__file__).resolve().with_name("local-nanodet-analysis.py")
if BASE.is_symlink() or not BASE.is_file() or BASE.stat().st_size>1_000_000:
    raise SystemExit("Trusted local decoder helper unavailable")
spec=importlib.util.spec_from_file_location("bounded_local_detector",BASE)
base=importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)

def verified_model(raw):
    p,s=base.file_info(raw,MODEL_BYTES,{".onnx"})
    with p.open("rb") as f:
        data=f.read(MODEL_BYTES+1)
    base.check_unchanged(p,s)
    if len(data)!=MODEL_BYTES or hashlib.sha256(data).hexdigest()!=MODEL_SHA:
        raise ValueError("Pinned YOLOX ONNX mismatch")
    return data

class Detector:
    def __init__(self,model):
        import numpy as np
        import onnxruntime as ort
        ort.disable_telemetry_events()
        self.np=np
        opt=ort.SessionOptions();opt.intra_op_num_threads=2;opt.inter_op_num_threads=1;opt.log_severity_level=3
        self.session=ort.InferenceSession(model,sess_options=opt,providers=["CPUExecutionProvider"])
        ins={x.name:(x.shape,x.type) for x in self.session.get_inputs()}
        outs={x.name:(x.shape,x.type) for x in self.session.get_outputs()}
        if ins!={"images":([1,3,640,640],"tensor(float)")} or outs!={"output":([1,8400,85],"tensor(float)")}:
            raise ValueError("Unexpected pinned YOLOX graph")
        xy=[];stride=[]
        for s in (8,16,32):
            x,y=np.meshgrid(np.arange(SIDE//s,dtype=np.float32),np.arange(SIDE//s,dtype=np.float32))
            xy.append(np.column_stack([x.ravel(),y.ravel()]))
            stride.append(np.full((x.size,1),s,np.float32))
        self.grid=np.concatenate(xy);self.stride=np.concatenate(stride)

    def frame(self,raw,w,h,deadline):
        np=self.np
        base.remaining(deadline)
        img=np.frombuffer(raw,np.uint8).reshape(h,w,3)
        r=SIDE/max(w,h);nw,nh=max(1,int(w*r)),max(1,int(h*r))
        # Official model uses RGB float values 0..255 and top-left padding.
        canvas=np.full((SIDE,SIDE,3),114,np.float32)
        canvas[:nh,:nw]=base.resize_rgb(np,img,nw,nh)
        blob=np.ascontiguousarray(canvas.transpose(2,0,1)[None])
        out=self.session.run(["output"],{"images":blob})[0][0]
        base.remaining(deadline)
        if out.shape!=(8400,85) or not np.isfinite(out).all() or out[:,4:].min()<-1e-5 or out[:,4:].max()>1.00001:
            raise ValueError("Invalid detector result")
        scores=out[:,4:5]*out[:,5:]
        classes=scores.argmax(axis=1);confidence=scores.max(axis=1)
        ids=[i for i in np.argsort(-confidence,kind="stable")[:1000] if confidence[i]>=.35 and int(classes[i])==0]
        if not ids:return []
        if np.any(np.abs(out[ids,2:4])>12):raise ValueError("Unbounded predicted box")
        centers=(out[ids,:2]+self.grid[ids])*self.stride[ids]
        dims=np.exp(out[ids,2:4])*self.stride[ids]
        coords=np.concatenate([centers-dims/2,centers+dims/2],axis=1)
        hits=[]
        for i,b in zip(ids,coords):
            rect=base.map_box(b,(0,0,nw,nh),(0,0,w,h),(w,h))
            if rect is not None:hits.append((0,float(confidence[i]),rect))
        return [dict(class_id=0,label="person",score=round(score,6),x1=round(box[0],6),y1=round(box[1],6),x2=round(box[2],6),y2=round(box[3],6)) for _,score,box in base.nms(hits,.50)]

def analyze(a):
    limit=60. if a.portrait_recovery else 30.
    if not math.isfinite(a.duration) or not 0<a.duration<=limit or not 1<=a.max_samples<=96 or a.classes!="person" or not a.ranges:
        raise ValueError("Optional recovery is bounded to short local person intervals")
    ranges=base.parse_ranges(a.ranges,a.duration)
    if a.portrait_recovery:
        if not ranges or len(ranges)>3 or sum(b-a for a,b in ranges)>18.000001 or any(not 0.8<=b-a<=7.000001 for a,b in ranges):raise ValueError("Invalid portrait recovery ranges")
    elif not ranges or len(ranges)>6 or sum(b-a for a,b in ranges)>30.00001:raise ValueError("Invalid recovery ranges")
    original,before=base.file_info(a.video,base.MAX_SOURCE,{".mp4",".mov",".mkv",".webm"})
    model=verified_model(a.model)
    deadline=time.monotonic()+100.
    dw,dh=base.probe(original,a.duration,deadline)
    w,h=base.sized(dw,dh,832)
    detector=Detector(model)
    frames=base.decoded_frames(original,a.duration,a.max_samples,w,h,deadline,lambda raw:detector.frame(raw,w,h,deadline),ranges)
    base.check_unchanged(original,before)
    return dict(model=MODEL,sample_count=len(frames),display_width=dw,display_height=dh,frames=frames)

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--video",required=True);p.add_argument("--model",required=True)
    p.add_argument("--duration",required=True,type=float);p.add_argument("--max-samples",type=int,default=96)
    p.add_argument("--classes",default="person");p.add_argument("--ranges",required=True)
    p.add_argument("--tiled",action="store_true",help="Compatibility flag; YOLOX recovery uses full display frames only")
    p.add_argument("--portrait-recovery",action="store_true",help="At most three exact original interior portrait cores")
    try:result=analyze(p.parse_args())
    except ImportError:
        print("Optional local YOLOX runtime unavailable",file=sys.stderr);return 1
    except (OSError,ValueError,KeyError,RuntimeError,TimeoutError,subprocess.SubprocessError):
        print("Optional local YOLOX recovery failed; no observations produced",file=sys.stderr);return 1
    print(json.dumps(result,allow_nan=False,ensure_ascii=True,separators=(",",":")));return 0
if __name__=="__main__":
    signal.signal(signal.SIGTERM,lambda *_:sys.exit(1))
    raise SystemExit(main())
