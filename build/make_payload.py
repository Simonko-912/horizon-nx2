"""Packs what the setup program carries inside itself into setup/payload.zip.

    python make_payload.py <horizon.nro> <horizon-prepare.exe> <folder>

The folder holds research-lock.json, the compiled exporters (exporters/, made by
`horizon-prepare compile-exporters`) and the sources horizon-prepare checks them against
(crates/ and mods/ of the Horizon NX checkout). Build
horizon-prepare with the C runtime linked in (RUSTFLAGS="-C target-feature=+crt-static") so the
setup program runs on a Windows without the Visual C++ redistributable.
"""
import os
import sys
import zipfile

nro, prepare, checkout = sys.argv[1:4]
out = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "setup", "payload.zip")
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
    z.write(prepare, "horizon-prepare.exe")
    z.write(nro, "horizon.nro")
    z.write(os.path.join(checkout, "research-lock.json"), "research-lock.json")
    for top in ("exporters", "crates", "mods"):
        base = os.path.join(checkout, top)
        for root, _, files in os.walk(base):
            for name in files:
                full = os.path.join(root, name)
                z.write(full, os.path.relpath(full, checkout).replace(os.sep, "/"))
print(os.path.getsize(out), "bytes")
