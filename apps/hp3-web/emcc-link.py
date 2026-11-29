#!/usr/bin/env python3
"""Linker for the browser build (cargo's `linker` for wasm32-unknown-emscripten).

`hp3` is built as an rlib and as a cdylib (the Android library); on Emscripten the cdylib becomes a side module, which the
engine's C dependencies (SDL3, not built as position independent code) cannot link into, and nothing wants it there. This
wrapper writes an empty file for that one link and hands every other link to emcc."""
import os, subprocess, sys


def expand(args):
    """The arguments with `@file` response files (long command lines) read in."""
    out = []
    for a in args:
        if a.startswith('@') and os.path.isfile(a[1:]):
            raw = open(a[1:], 'rb').read()
            text = raw.decode('utf-16') if raw[:2] in (b'\xff\xfe', b'\xfe\xff') else raw.decode('utf-8', 'replace')
            out += [t.strip('"') for t in text.split()]
        else:
            out.append(a)
    return out


args = sys.argv[1:]
flat = expand(args)
if any(a in ('-sSIDE_MODULE=2', '-sSIDE_MODULE=1', 'SIDE_MODULE=2', 'SIDE_MODULE=1') for a in flat):
    out = flat[flat.index('-o') + 1] if '-o' in flat else None
    if out:
        open(out, 'wb').close()
    sys.exit(0)
sys.exit(subprocess.call(['emcc'] + args, shell=os.name == 'nt'))
