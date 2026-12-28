#!/usr/bin/env python3
"""Explicit optional YOLOX weight setup; never downloads on normal launch."""
import argparse
import importlib.util
import pathlib
import sys
import subprocess

root=pathlib.Path(__file__).resolve().parents[1]
p=argparse.ArgumentParser(description=__doc__)
mode=p.add_mutually_exclusive_group()
mode.add_argument("--download",action="store_true",help="Explicitly fetch only the pinned 35.86 MB official FP32 weight")
mode.add_argument("--check-ready",action="store_true",help="Verify already installed weight and TinyCLIP runtime; no download")
a=p.parse_args()
spec=importlib.util.spec_from_file_location("genjutsu_local_setup",root/"scripts/setup-local-action.py")
module=importlib.util.module_from_spec(spec);spec.loader.exec_module(module)
model=dict(filename="object_detection_yolox_2022nov.onnx",bytes=35858002,
           sha256="c5c2d13e59ae883e6af3b45daea64af4833a4951c92d116ec270d9ddbe998063",
           source="https://huggingface.co/opencv/object_detection_yolox/resolve/78c368f74ce73ee28fc7a1be418a598c71b58b52/object_detection_yolox_2022nov.onnx")
try:
    module.configure_clip()
    if not module.installed():
        raise RuntimeError("First install the existing verified optional TinyCLIP/CPU runtime.")
    if a.download:
        module.DATA={"models":[model]}
        module.fetch_missing_model_assets()
    module.verify(root/"models",[model])
    if not (root/"scripts/local-yolox-analysis.py").is_file():
        raise RuntimeError("Local YOLOX helper missing")
    if not a.check_ready:
        # Verify the actual CPU graph with the existing pinned local runtime;
        # no original source video is used in setup.
        module.command([root/".clip-venv/bin/python","-I","-c",
           "import sys,numpy as np,onnxruntime as ort;ort.disable_telemetry_events();"
           "s=ort.SessionOptions();s.intra_op_num_threads=2;s.inter_op_num_threads=1;"
           "m=ort.InferenceSession(sys.argv[1],sess_options=s,providers=['CPUExecutionProvider']);"
           "assert [(x.name,x.shape,x.type) for x in m.get_inputs()]==[('images',[1,3,640,640],'tensor(float)')];"
           "assert [(x.name,x.shape,x.type) for x in m.get_outputs()]==[('output',[1,8400,85],'tensor(float)')];"
           "assert np.isfinite(m.run(['output'],{'images':np.full((1,3,640,640),114.,np.float32)})[0]).all();",
           root/"models"/model["filename"]])
        print("Optional verified YOLOX local recovery ready. Run ./run.sh normally. No startup downloads.")
except (RuntimeError,OSError,ValueError,subprocess.SubprocessError) as e:
    if not a.check_ready: print(f"Optional YOLOX setup: {e}",file=sys.stderr)
    sys.exit(1)
