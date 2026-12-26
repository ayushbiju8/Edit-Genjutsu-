#!/usr/bin/env python3
"""Explicitly install the alternative local TinyCLIP context classifier."""
import importlib.util
from pathlib import Path
import subprocess
import sys

# Shared setup implementation, pinned source-controlled sibling only.
path=Path(__file__).resolve().with_name('setup-local-action.py')
spec=importlib.util.spec_from_file_location('genjutsu_local_setup',path)
module=importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)
try:
    module.configure_clip()
    sys.exit(module.main())
except (RuntimeError,OSError,ValueError,subprocess.SubprocessError) as e:
    print(f'Local TinyCLIP setup: {e}',file=sys.stderr)
    sys.exit(1)
