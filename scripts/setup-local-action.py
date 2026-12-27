#!/usr/bin/env python3
"""Explicit local MoViNet setup. Never executed as an installer at app startup."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tempfile
import urllib.request
import urllib.error
from urllib.parse import urlsplit

ROOT=Path(__file__).resolve().parents[1]
MANIFEST=ROOT/'scripts/action-assets.json'
REQUIREMENTS=ROOT/'scripts/action-requirements.txt'
DATA=json.loads(MANIFEST.read_text())
MODELS=ROOT/'models'
VENV=ROOT/'.action-venv'
READY=VENV/'genjutsu-action-ready'
MARKER=hashlib.sha256(MANIFEST.read_bytes()+REQUIREMENTS.read_bytes()).hexdigest()
MAX_FILE=64*1024*1024
BACKEND='movinet'
HELPER='local-action-analysis.py'
DISPLAY='Local action recognition'

def digest(path):
    h=hashlib.sha256()
    with path.open('rb') as f:
        for chunk in iter(lambda:f.read(1024*1024),b''):
            h.update(chunk)
    return h.hexdigest()

def verify(folder,files):
    for item in files:
        p=folder/item['filename']
        if p.is_symlink() or not p.is_file() or p.stat().st_size!=item['bytes'] or p.stat().st_size>MAX_FILE or digest(p)!=item['sha256']:
            raise RuntimeError(f"Missing or unverified asset: {item['filename']}")

# Exact official public endpoints only; TFHub redirects to Kaggle then
# signed Google storage. Never preserve the temporary signed URL in logs.
ALLOWED_HOSTS={'tfhub.dev','www.kaggle.com','storage.googleapis.com','raw.githubusercontent.com','huggingface.co','cas-bridge.xethub.hf.co','cdn-lfs.huggingface.co','cdn-lfs-us-1.hf.co'}

def configure_clip():
    global MANIFEST,REQUIREMENTS,DATA,VENV,READY,MARKER,BACKEND,HELPER,DISPLAY
    MANIFEST=ROOT/'scripts/clip-assets.json'; REQUIREMENTS=ROOT/'scripts/clip-requirements.txt'
    DATA=json.loads(MANIFEST.read_text()); VENV=ROOT/'.clip-venv'; READY=VENV/'genjutsu-clip-ready'
    MARKER=hashlib.sha256(MANIFEST.read_bytes()+REQUIREMENTS.read_bytes()).hexdigest()
    BACKEND='clip'; HELPER='local-clip-analysis.py'; DISPLAY='Local TinyCLIP context'

class SafeRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self,req,fp,code,msg,headers,newurl):
        u=urlsplit(newurl)
        if u.scheme!='https' or u.hostname not in ALLOWED_HOSTS or u.username or u.password:
            raise RuntimeError('Unexpected model download redirect; obtain exact official file manually.')
        return super().redirect_request(req,fp,code,msg,headers,newurl)

def fetch_missing_model_assets():
    MODELS.mkdir(exist_ok=True)
    if MODELS.is_symlink():raise RuntimeError('Refusing symlinked model directory.')
    opener=urllib.request.build_opener(SafeRedirect())
    for item in DATA['models']+([DATA['label_license']] if 'label_license' in DATA else []):
        dest=MODELS/item['filename']
        if dest.exists() or dest.is_symlink():
            verify(MODELS,[item])
            continue
        print('Downloading exact official asset:',item['filename'])
        req=urllib.request.Request(item['source'],headers={'User-Agent':'EditGenjutsu-ActionSetup/0.15','Accept':'application/octet-stream, */*'})
        try:
            with opener.open(req,timeout=45) as response:
                data=response.read(item['bytes']+1)
        except (urllib.error.URLError,TimeoutError,OSError) as exc:
            raise RuntimeError('Official model/label download unavailable. Obtain exact file from documented source; no retry or substitute.') from None
        if len(data)!=item['bytes'] or hashlib.sha256(data).hexdigest()!=item['sha256']:
            raise RuntimeError('Official download did not match pinned asset; no unverified file installed.')
        # Exclusive candidate; do not overwrite another local file.
        with tempfile.NamedTemporaryFile(prefix='.action-asset-',dir=MODELS,delete=False) as tmp:
            temp=Path(tmp.name)
            try:
                tmp.write(data);tmp.flush();os.fsync(tmp.fileno())
                os.link(temp,dest)
            finally:temp.unlink(missing_ok=True)

def installed():
    try:
        verify(MODELS,DATA['models'])
        return (not VENV.is_symlink() and READY.is_file() and not READY.is_symlink()
                and READY.stat().st_size<200 and READY.read_text().strip()==MARKER
                and (VENV/'bin/python').is_file()
                and 'include-system-site-packages = false' in (VENV/'pyvenv.cfg').read_text().lower())
    except (OSError,RuntimeError):return False

def clean_env():
    env={k:v for k,v in os.environ.items() if not k.startswith('PIP_') and k not in ('PYTHONPATH','PYTHONHOME','PYTHONSTARTUP')}
    env.update(PIP_CONFIG_FILE=os.devnull,PIP_DISABLE_PIP_VERSION_CHECK='1',PIP_NO_CACHE_DIR='1',PYTHONNOUSERSITE='1',ORT_DISABLE_TELEMETRY='1')
    return env

def command(argv,**kw):
    return subprocess.run([str(a) for a in argv],env=clean_env(),check=True,timeout=180,**kw)

def check_platform():
    if (platform.python_implementation()!='CPython' or sys.version_info[:2]!=(3,12)
        or sys.platform!='linux' or platform.machine()!='x86_64'):
        raise RuntimeError('Bundled dependency pins support CPython 3.12 on x86_64 Linux only; normal editor still works.')
    libc,ver=platform.libc_ver()
    if libc!='glibc' or tuple(int(x) for x in ver.split('.')[:2])<(2,28 if BACKEND=='clip' else 27):
        raise RuntimeError('Pinned wheels need compatible glibc; see setup documentation. Normal editor still works.')

def setup(wheel_dir,download):
    check_platform()
    if download:fetch_missing_model_assets()
    verify(MODELS,DATA['models'])
    if not (ROOT/'scripts'/HELPER).is_file():
        raise RuntimeError('Local action helper missing from this editor package.')
    if installed():
        print(DISPLAY+' already installed (pinned model/runtime marker).')
        return
    if VENV.exists() or VENV.is_symlink():
        raise RuntimeError(f'Existing {VENV.name} is incomplete or not from this package. Move it aside manually, then retry.')
    # A private temporary wheelhouse prevents extra wheel files or paths from
    # entering pip resolution. Only the exact pinned hashes can be installed.
    with tempfile.TemporaryDirectory(prefix='.action-wheels-',dir=ROOT) as d:
        cache=Path(d)
        if not download:
            verify(wheel_dir,DATA['wheels'])
            for item in DATA['wheels']:
                shutil.copyfile(wheel_dir/item['filename'],cache/item['filename'])
            verify(cache,DATA['wheels'])
        # Create the final venv only after all existing assets pass validation.
        # CPython's standard ensurepip supplies pip without using system pip.
        # Any later failure removes only the environment this invocation made.
        VENV.mkdir(mode=0o700)
        committed=False
        try:
            command([sys.executable,'-I','-m','venv',VENV])
            python=VENV/'bin/python'
            if download:
                print(f'Downloading pinned official runtime wheels from PyPI ({sum(w["bytes"] for w in DATA["wheels"])/1e6:.2f} MB).')
                command([python,'-I','-m','pip','--isolated','download','--index-url','https://pypi.org/simple',
                         '--only-binary=:all:','--no-deps','--require-hashes','--no-cache-dir','--disable-pip-version-check',
                         '--dest',cache,'-r',REQUIREMENTS])
            verify(cache,DATA['wheels'])
            command([python,'-I','-m','pip','--isolated','install','--no-index','--find-links',cache,
                     '--only-binary=:all:','--no-deps','--require-hashes','--no-cache-dir','--disable-pip-version-check',
                     '-r',REQUIREMENTS])
            command([python,'-I','-m','pip','--isolated','check'])
            # Only the verified official model is loaded; no external media,
            # model download, web service, or inference on personal data.
            if BACKEND=='clip':
                command([python,'-I','-c',
                         'import onnxruntime as ort; ort.disable_telemetry_events(); from tokenizers import Tokenizer; import sys; '
                         's=ort.SessionOptions(); s.intra_op_num_threads=2; s.inter_op_num_threads=1; '
                         'm=ort.InferenceSession(sys.argv[1],sess_options=s,providers=["CPUExecutionProvider"]); '
                         'assert {x.name for x in m.get_inputs()}=={"input_ids","attention_mask","pixel_values"}; '
                         'Tokenizer.from_file(sys.argv[2]); print("Verified CPU TinyCLIP runtime and tokenizer")',
                         MODELS/'model_quantized.onnx',MODELS/'tokenizer.json'])
            else:
                command([python,'-I','-c',
                         'from ai_edge_litert.interpreter import Interpreter; import sys; '
                         'm=Interpreter(model_path=sys.argv[1],num_threads=1); m.allocate_tensors(); '
                         'assert "serving_default" in m.get_signature_list(); print("Verified CPU model runtime")',
                         MODELS/'movinet_a0_stream_int8.tflite'])
            READY.write_text(MARKER+'\n')
            committed=True
        finally:
            if not committed:shutil.rmtree(VENV,ignore_errors=True)
    print(DISPLAY+' ready. Run ./run.sh normally. No startup downloads.')

def stage(model_dir,dest):
    # Label text is Apache-2.0 under the pinned repository's /official
    # directory. The model card does not state a weight-specific license,
    # so never redistribute weights or wheels in public release packages.
    files=(DATA['models']+DATA['notices']) if BACKEND=='clip' else [DATA['models'][1],DATA['label_license']]
    verify(model_dir,files)
    target=dest/'models';target.mkdir(parents=True,exist_ok=True)
    for item in files:
        shutil.copyfile(model_dir/item['filename'],target/item['filename'])
    verify(target,files)
    print('Copied exact pinned TinyCLIP weights, tokenizer and MIT provenance notices.' if BACKEND=='clip' else 'Copied exact pinned action labels and their Apache-2.0 license. Weight downloads only during explicit user setup.')

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    mode=parser.add_mutually_exclusive_group()
    mode.add_argument('--download',action='store_true',help='Explicitly download official pinned model, labels and runtime wheels.')
    mode.add_argument('--wheels-dir',type=Path,help='Install using a supplied exact offline wheelhouse; no network.')
    mode.add_argument('--check-ready',action='store_true',help=argparse.SUPPRESS)
    mode.add_argument('--stage-models',nargs=2,type=Path,metavar=('SOURCE','DEST'),help=argparse.SUPPRESS)
    args=parser.parse_args()
    if args.check_ready:
        return 0 if installed() else 1
    if args.stage_models:
        stage(*args.stage_models);return 0
    if not args.download and args.wheels_dir is None:
        raise RuntimeError('Choose --download for pinned PyPI wheels, or --wheels-dir PATH for offline install; no automatic download.')
    setup(args.wheels_dir,args.download)
    return 0

if __name__=='__main__':
    try:sys.exit(main())
    except (RuntimeError,OSError,ValueError,subprocess.SubprocessError) as e:
        print(f'Local action setup: {e}',file=sys.stderr);sys.exit(1)
