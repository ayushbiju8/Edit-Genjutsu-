#!/usr/bin/env python3
"""Bounded CPU-local U2-Netp soft-mask evidence, not semantic recognition.

The caller supplies an authorized, exact original interval. No fetch, runtime
setup, external URL, audio, creative instruction, or crop decision is accepted.
Masks are unnormalized model sigmoid probabilities in a fixed 320x320 grid
covering the entire original image. No per-frame min/max normalization.
"""
import argparse
import hashlib
import json
import math
import os
import pathlib
import re
import selectors
import stat
import subprocess
import sys
import time
from fractions import Fraction

os.environ["ORT_DISABLE_TELEMETRY"] = "1"
for variable in ("OMP_NUM_THREADS", "OPENBLAS_NUM_THREADS", "MKL_NUM_THREADS", "NUMEXPR_NUM_THREADS"):
    os.environ[variable] = "2"

MODEL_BYTES = 4574861
MODEL_SHA = "309c8469258dda742793dce0ebea8e6dd393174f89934733ecc8b14c76f4ddd8"
SIDE = 320
LOW = .5
HIGH = .75
MAX_SOURCE_BYTES = 16 * 1024 * 1024
MAX_SOURCE_DURATION = 30.1
MAX_PIXELS = 1920 * 1080
MAX_EDGE = 1920
MAX_SAMPLES = 24
MIN_SAMPLES = 8
MAX_GAP = .35
END_MARGIN = .2
TOTAL_SECONDS = 45.
SHOWINFO = rb"(?m)^\[Parsed_showinfo_[0-9]+ @ 0x[0-9a-fA-F]+\] "
PTS = re.compile(SHOWINFO + rb"n:\s*(\d+)\s+pts:\s*(-?\d+)\s+pts_time:\s*([-+0-9.eE]+)\s.*?\bfmt:(\S+)\s+(?:cl:\S+\s+)?sar:(\S+)\s+s:(\d+)x(\d+)\s+i:(\S+)")
TB = re.compile(SHOWINFO + rb"config in time_base:\s*(\d+)/(\d+),")
COLOR = re.compile(SHOWINFO + rb"color_range:(\S+)\s+color_space:(\S+)\s+color_primaries:(\S+)\s+color_trc:(\S+)")
SDR = {
    "color_range": {"unknown", "unspecified", "tv", "pc"},
    "color_space": {"unknown", "unspecified", "bt709", "bt470bg", "smpte170m", "smpte240m", "fcc"},
    "color_transfer": {"unknown", "unspecified", "bt709", "gamma22", "gamma28", "smpte170m", "smpte240m", "iec61966-2-1"},
    "color_primaries": {"unknown", "unspecified", "bt709", "bt470bg", "smpte170m", "smpte240m", "bt470m"},
}


def remaining(deadline):
    seconds = deadline - time.monotonic()
    if seconds <= 0:
        raise TimeoutError("Local saliency deadline exceeded")
    return seconds


def fingerprint(st):
    return (st.st_dev, st.st_ino, st.st_size, st.st_mtime_ns, st.st_ctime_ns)


def local_file(raw, cap, suffixes):
    path = pathlib.Path(raw)
    if not path.is_absolute() or path.suffix.lower() not in suffixes:
        raise ValueError("Expected an absolute supported local regular file")
    before = path.lstat()
    if not stat.S_ISREG(before.st_mode) or not 0 < before.st_size <= cap:
        raise ValueError("Local file type or size unsupported")
    return path, before


def same_file(st, before):
    return stat.S_ISREG(st.st_mode) and fingerprint(st) == fingerprint(before)


def check_path(path, before):
    if not same_file(path.lstat(), before):
        raise ValueError("Original local file changed during saliency analysis")


def open_pinned(path, before):
    # Reopen for each child to obtain an independent seekable offset.
    # Reject final-component symlinks, FIFOs and replaced files.
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC | os.O_NONBLOCK)
    try:
        if not same_file(os.fstat(fd), before):
            raise ValueError("Original local file descriptor changed")
        return os.fdopen(fd, "rb")
    except BaseException:
        os.close(fd)
        raise


def verified_model(raw):
    path, before = local_file(raw, MODEL_BYTES, {".onnx"})
    with open_pinned(path, before) as file:
        data = file.read(MODEL_BYTES + 1)
        if not same_file(os.fstat(file.fileno()), before):
            raise ValueError("Pinned model changed")
    check_path(path, before)
    if len(data) != MODEL_BYTES or hashlib.sha256(data).hexdigest() != MODEL_SHA:
        raise ValueError("Pinned U2-Netp model size or SHA256 differs")
    return data


def child_output(command, path, before, deadline, out_cap, err_cap):
    """Bound both pipes while consuming them concurrently; never use a shell."""
    with open_pinned(path, before) as source:
        child = subprocess.Popen(command, stdin=source, stdout=subprocess.PIPE,
                                 stderr=subprocess.PIPE, close_fds=True)
        try:
            buffers = {"out": bytearray(), "err": bytearray()}
            caps = {"out": out_cap, "err": err_cap}
            with selectors.DefaultSelector() as selector:
                selector.register(child.stdout, selectors.EVENT_READ, "out")
                selector.register(child.stderr, selectors.EVENT_READ, "err")
                while selector.get_map():
                    events = selector.select(remaining(deadline))
                    if not events:
                        raise TimeoutError("Local decode deadline exceeded")
                    for key, _ in events:
                        block = os.read(key.fd, 65536)
                        if not block:
                            selector.unregister(key.fileobj)
                            continue
                        buf = buffers[key.data]
                        if len(buf) + len(block) > caps[key.data]:
                            raise ValueError("Local decoder output exceeded bound")
                        buf.extend(block)
            if child.wait(timeout=remaining(deadline)):
                raise ValueError("Local source decoding failed")
            if not same_file(os.fstat(source.fileno()), before):
                raise ValueError("Local source descriptor changed during decoding")
            check_path(path, before)
            return buffers["out"], buffers["err"]
        finally:
            if child.poll() is None:
                child.kill()
                child.wait(timeout=2)
            child.stdout.close()
            child.stderr.close()


def demux_args(path):
    if path.suffix.lower() == ".webm":
        return ["-protocol_whitelist", "fd", "-f", "matroska"]
    if path.suffix.lower() == ".mp4":
        return ["-protocol_whitelist", "fd", "-f", "mov", "-enable_drefs", "0", "-use_absolute_path", "0"]
    raise ValueError("Unsupported original video format")


def probe(path, before, deadline):
    cmd = ["ffprobe", "-v", "error", *demux_args(path), "-max_streams", "2",
           "-threads", "1", "-max_pixels", str(MAX_PIXELS),
           "-show_entries", "stream=codec_type,codec_name,width,height,pix_fmt,sample_aspect_ratio,field_order,start_time,time_base,avg_frame_rate,color_range,color_space,color_transfer,color_primaries:stream_side_data:stream_tags=rotate,alpha_mode:stream_disposition=attached_pic:format=start_time,duration,nb_streams",
           "-of", "json", "-fd", "0", "fd:"]
    data, err = child_output(cmd, path, before, min(deadline, time.monotonic()+8), 16384, 16384)
    if err:
        raise ValueError("Original probe reported decoder errors")
    obj = json.loads(data)
    streams = obj["streams"]
    f = obj["format"]
    if len(streams) != 1 or f["nb_streams"] != 1:
        raise ValueError("Requires exactly one video stream, no audio or other tracks")
    s = streams[0]
    expected_codec = "vp8" if path.suffix.lower() == ".webm" else "h264"
    if (s["codec_type"] != "video" or s["codec_name"] != expected_codec
            or s["pix_fmt"] != "yuv420p" or s["sample_aspect_ratio"] != "1:1"
            or s.get("field_order", "unknown") not in ("progressive", "unknown")
            or s.get("disposition", {}).get("attached_pic") != 0
            or s.get("side_data_list") or s.get("tags")
            or any(s.get(key, "unknown") not in allowed for key, allowed in SDR.items())):
        raise ValueError("Unsupported original video stream geometry, color or codec")
    w, h = int(s["width"]), int(s["height"])
    if not (64 <= w <= MAX_EDGE and 64 <= h <= MAX_EDGE and w*h <= MAX_PIXELS):
        raise ValueError("Original frame dimensions exceed supported bound")
    duration = float(f["duration"])
    if (not math.isfinite(duration) or not .5 <= duration <= MAX_SOURCE_DURATION
            or float(s["start_time"]) != 0 or float(f["start_time"]) != 0):
        raise ValueError("Unsupported original duration or nonzero presentation origin")
    rate = Fraction(s["avg_frame_rate"])
    tb = Fraction(s["time_base"])
    if not 1 <= rate <= 60 or not 0 < tb.numerator <= 1_000_000_000 or not 0 < tb.denominator <= 1_000_000_000:
        raise ValueError("Unsupported original frame timing")
    # Keep the actual stream time base, including a possibly unreduced ratio.
    num, den = map(int, s["time_base"].split("/"))
    if not 0 < num <= 1_000_000_000 or not 0 < den <= 1_000_000_000:
        raise ValueError("Unsupported original time base")
    return w, h, duration, (num, den)


def sample_spec(start, duration, source_duration):
    if (not math.isfinite(start) or not math.isfinite(duration)
            or start < 0 or duration <= 0 or start + duration > source_duration + 1e-8):
        raise ValueError("Requested interval leaves its original media")
    n = max(MIN_SAMPLES, math.ceil(duration / .27) + 1)
    if n > MAX_SAMPLES:
        raise ValueError("Requested interval exceeds 24-sample coverage bound")
    # Aim at exact interval start and ~0.1 seconds inside its end. The
    # decoder chooses the first real presentation at or after each target;
    # strict achieved gap/endpoint validation rejects sparse frames.
    tail = min(.1, duration / 4)
    step = (duration - tail) / (n - 1)
    return n, step


def decoded_samples(path, before, start, duration, geometry, deadline):
    w, h, source_duration, time_base = geometry
    count, step = sample_spec(start, duration, source_duration)
    end = start + duration
    expr = f"gte(t,{start:.9f})*lt(t,{end:.9f})*gte(t,{start:.9f}+selected_n*{step:.9f})"
    filt = f"select='{expr}',showinfo,scale={SIDE}:{SIDE}:flags=lanczos,setsar=1,format=rgb24"
    cmd = ["ffmpeg", "-hide_banner", "-loglevel", "info", "-nostats", "-nostdin", "-xerror",
           *demux_args(path), "-max_streams", "2", "-threads", "2", "-max_pixels", str(MAX_PIXELS),
           "-copyts", "-noautorotate", "-fd", "0", "-i", "fd:", "-map", "0:V:0", "-an", "-sn", "-dn",
           "-filter_threads", "1", "-vf", filt, "-frames:v", str(count),
           "-fps_mode", "passthrough", "-c:v", "rawvideo", "-pix_fmt", "rgb24", "-threads:v", "1",
           "-f", "rawvideo", "pipe:1"]
    frame_bytes = SIDE*SIDE*3
    raw, log = child_output(cmd, path, before, min(deadline, time.monotonic()+14),
                            count*frame_bytes, 512*1024)
    if len(raw) % frame_bytes or not MIN_SAMPLES <= len(raw)//frame_bytes <= MAX_SAMPLES:
        raise ValueError("Incomplete original frame sample")
    tbs = TB.findall(log)
    if len(tbs) != 1 or tuple(map(int, tbs[0])) != time_base:
        raise ValueError("Decoded timestamps differ from exact source time base")
    colors = COLOR.findall(log)
    fields = ("color_range","color_space","color_primaries","color_transfer")
    if len(colors) != len(raw)//frame_bytes or any(
            any(v.decode("ascii") not in SDR[k] for k,v in zip(fields, color))
            for color in colors):
        raise ValueError("Decoded color evidence missing or unsupported")
    observations = []
    for m in PTS.finditer(log):
        index, pts = int(m[1]), int(m[2])
        exact = pts * time_base[0] / time_base[1]
        reported = float(m[3])
        if (index != len(observations) or not math.isfinite(exact)
                or not math.isfinite(reported) or abs(exact - reported) > .00006
                or not start-1e-8 <= exact < end or pts < 0
                or m[4] != b"yuv420p" or m[5] != b"1/1"
                or (int(m[6]), int(m[7])) != (w, h) or m[8] != b"P"):
            raise ValueError("Invalid original decoded presentation timestamp or geometry")
        if observations and not 0 < exact-observations[-1][1] <= MAX_GAP+1e-8:
            raise ValueError("Original frame samples have excessive or duplicate presentation gaps")
        observations.append((pts, exact))
    if (len(observations) != len(raw)//frame_bytes
            or len(observations) < MIN_SAMPLES
            or observations[0][1]-start > END_MARGIN+1e-8
            or end-observations[-1][1] > END_MARGIN+1e-8):
        raise ValueError("Original presentation samples do not cover the exact interval")
    return raw, observations


class Saliency:
    def __init__(self, model):
        import numpy as np
        import onnxruntime as ort
        ort.disable_telemetry_events()
        self.np = np
        opts = ort.SessionOptions()
        opts.intra_op_num_threads = 2
        opts.inter_op_num_threads = 1
        opts.execution_mode = ort.ExecutionMode.ORT_SEQUENTIAL
        opts.log_severity_level = 3
        self.session = ort.InferenceSession(model, sess_options=opts, providers=["CPUExecutionProvider"])
        inputs, outputs = self.session.get_inputs(), self.session.get_outputs()
        if (self.session.get_providers() != ["CPUExecutionProvider"]
                or len(inputs) != 1 or inputs[0].name != "input.1"
                or inputs[0].shape != [1, 3, SIDE, SIDE] or inputs[0].type != "tensor(float)"
                or [output.name for output in outputs] != [str(i) for i in range(1959,1966)]
                or any(output.shape != [1,1,SIDE,SIDE] or output.type != "tensor(float)" for output in outputs)):
            raise ValueError("Pinned U2-Netp model tensor contract differs")
        self.mean = np.array([.485,.456,.406], dtype=np.float32)
        self.std = np.array([.229,.224,.225], dtype=np.float32)

    def infer(self, rgb):
        np = self.np
        img = np.frombuffer(rgb, dtype=np.uint8).reshape(SIDE,SIDE,3).astype(np.float32)/255.
        x = np.ascontiguousarray(((img-self.mean)/self.std).transpose(2,0,1)[None], dtype=np.float32)
        result = self.session.run(["1959"], {"input.1":x})[0]
        if result.shape != (1,1,SIDE,SIDE) or result.dtype != np.float32:
            raise ValueError("Unexpected saliency result tensor")
        mask = result[0,0]
        if not np.isfinite(mask).all() or mask.min()<0 or mask.max()>1:
            raise ValueError("Unexpected saliency probability range")
        low = mask >= LOW
        high = mask >= HIGH
        ys, xs = np.where(low)
        bbox = None if not len(xs) else [float(xs.min()/SIDE),float(ys.min()/SIDE),
                                        float((xs.max()+1)/SIDE),float((ys.max()+1)/SIDE)]
        return {"raw_max":float(mask.max()), "low_area":float(low.mean()),
                "high_area":float(high.mean()), "low_bbox":bbox,
                "mass_cols":mask.sum(axis=0, dtype=np.float64).tolist(),
                "low_cols":low.sum(axis=0, dtype=np.int32).tolist()}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--model", required=True, help="absolute pinned U2-Netp ONNX file")
    parser.add_argument("--source", required=True, help="absolute original VP8 WebM or H.264 MP4 (sole silent square-pixel video)")
    parser.add_argument("--start", required=True, type=float, help="exact zero-based source interval start in seconds")
    parser.add_argument("--duration", required=True, type=float, help="exact source interval duration in seconds; 8–24 verified samples")
    args = parser.parse_args()
    deadline = time.monotonic()+TOTAL_SECONDS
    if sys.platform != "linux":
        raise ValueError("Local saliency requires Linux seekable file-descriptor decoding")
    model = verified_model(args.model)
    source, before = local_file(args.source, MAX_SOURCE_BYTES, {".mp4",".webm"})
    geometry = probe(source, before, deadline)
    raw, observations = decoded_samples(source, before, args.start, args.duration, geometry, deadline)
    detector = Saliency(model)
    frame_bytes = SIDE*SIDE*3
    frames = []
    for i, (pts, t) in enumerate(observations):
        remaining(deadline)
        values = detector.infer(memoryview(raw)[i*frame_bytes:(i+1)*frame_bytes])
        frames.append({"pts":pts,"time":t,**values})
        remaining(deadline)
    check_path(source, before)
    w,h,_,tb = geometry
    result = {"schema":1,"model":"u2netp","width":w,"height":h,"mask_size":SIDE,
              "start":args.start,"duration":args.duration,"time_base":list(tb),"frames":frames}
    encoded = json.dumps(result, separators=(",",":"), allow_nan=False)
    if len(encoded.encode("utf-8")) + 1 > 512*1024:
        raise ValueError("Saliency evidence exceeds bounded JSON output")
    print(encoded)


if __name__ == "__main__":
    try:
        main()
    except Exception as exc:
        # No source pathname, model contents, diagnostics or partial evidence
        # are printed. Nonzero exit is a conservative caller failure.
        print(f"Local saliency failed ({type(exc).__name__})", file=sys.stderr)
        sys.exit(1)
