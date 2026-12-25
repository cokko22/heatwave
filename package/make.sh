#!/bin/bash
# Puts the package together: package/make.sh <folder to make> <folder with AMD's, Microsoft's and OptiScaler's files>
# The program comes from target/x86_64-pc-windows-msvc/play, the launcher from launcher/. No zip is left if a check fails.
set -e
cd "$(dirname "$0")/.."
out=$1; bin=$2/Larp/bin; opti=$2/optiscaler-removed-2026-12-25
[ -n "$out" ] && [ ! -e "$out" ] || { echo "the folder to make must not be there yet: $out"; exit 1; }
H="$out/Heatwave"; mkdir -p "$H/bin"/{D3D12,fsr,dlss,optiscaler} "$H/licenses" "$H/mods"
cp package/{README.txt,options.ini,controls.example.ini,configure.cmd,series-s.cmd,series-x.cmd} "$H/"
cp package/bin/{launch,configure}.ps1 "$H/bin/"
cp launcher/Heatwave.exe "$H/"
cp target/x86_64-pc-windows-msvc/play/larp.exe "$H/bin/"
cp "$bin"/{msvcp140,vcruntime140,vcruntime140_1}.dll "$H/bin/"
cp "$bin/D3D12/D3D12Core.dll" "$H/bin/D3D12/"
cp "$bin"/fsr/*.dll "$H/bin/fsr/"
cp -r "$bin/shader-replace-55" "$H/bin/shader-replace"
cp "$opti/dxgi.dll" "$H/bin/optiscaler/OptiScaler.dll"
cp "$opti"/{libxess,libxess_fg,libxell,fakenvapi}.dll "$H/bin/optiscaler/"
cp package/bin/OptiScaler.ini "$H/bin/optiscaler/"
sed 's/^enable_logs=1/enable_logs=0/' "$opti/fakenvapi.ini" > "$H/bin/optiscaler/fakenvapi.ini"
printf 'NVIDIA'"'"'s nvngx_dlss.dll and nvngx_dlssg.dll go here, if you have them. See README.txt.\r\n' > "$H/bin/dlss/put-dlss-here.txt"
cp package/licenses/* "$H/licenses/"
cp LICENSE "$H/licenses/Heatwave-GPL-3.0.txt"
cp crates/larp-gpu/d3d12ma/LICENSE.txt "$H/licenses/D3D12MemoryAllocator.txt"
cp crates/larp-gpu/d3d12ma/NOTICES.txt "$H/licenses/D3D12MemoryAllocator-notices.txt"
cp crates/larp-gpu/src/nis/LICENSE.txt "$H/licenses/NVIDIA-Image-Scaling.txt"
cp third-party/libdeflate-1.27/COPYING "$H/licenses/libdeflate.txt"
# The source it was built from, as it is on disk (without git's history).
{ git ls-files; git ls-files -o --exclude-standard; } | sort -u | while read -r f; do [ -f "$f" ] && echo "$f"; done > "$out/source.txt"
python - "$out/source.txt" "$H/heatwave-source.zip" <<'PY'
import sys, zipfile
with zipfile.ZipFile(sys.argv[2], 'w', zipfile.ZIP_DEFLATED) as z:
    for f in open(sys.argv[1], encoding='utf-8').read().split('\n'):
        if f: z.write(f, 'heatwave-source/' + f)
PY
# Nothing of this PC or its user, no game file, no save.
# (HEATWAVE_PRIVATE: more names that must not go out, as "a|b".)
me="$(basename "$USERPROFILE")${HEATWAVE_PRIVATE:+|$HEATWAVE_PRIVATE}"
bad=$( { python - "$H" "$out/source.txt" "$me" <<'PY'
import sys, os
words = [w.lower() for w in sys.argv[3].split('|')]
words = [w.encode() for w in words] + [w.encode('utf-16-le') for w in words]
files = [os.path.join(d, f) for d, _, fs in os.walk(sys.argv[1]) for f in fs]
files += ["setup/HeatwaveSetup.exe"] + [f for f in open(sys.argv[2], encoding='utf-8').read().split('\n') if f]
for f in files:
    b = open(f, 'rb').read().lower()
    if any(w in b for w in words) or any(w in f.replace(sys.argv[1], '').lower().encode() for w in words): print(f)
PY
find "$H" -iname 'game*' -o -iname '*.rpf' -o -iname 'user.ps1' -o -iname 'heatwave.ini' -o -iname 'game-dir.txt' -o -iname 'nvngx*' -o -iname '*SDKLayers*'; } )
rm "$out/source.txt"
[ -z "$bad" ] || { echo "NOT PACKED, these must not go out:"; echo "$bad"; exit 1; }
python - "$out" <<'PY'
import sys, os, zipfile, hashlib
out = sys.argv[1]; z = os.path.join(out, 'Heatwave-windows.zip')
with zipfile.ZipFile(z, 'w', zipfile.ZIP_DEFLATED, compresslevel=6) as p:
    for d, ds, fs in os.walk(os.path.join(out, 'Heatwave')):
        rel = os.path.relpath(d, out)
        if not fs and not ds: p.writestr(rel.replace('\\', '/') + '/', '')
        for f in fs: p.write(os.path.join(d, f), os.path.join(rel, f))
s = hashlib.sha256(open(z, 'rb').read()).hexdigest()
open(z + '.sha256', 'w', newline='\n').write(s + '  Heatwave-windows.zip\n')
print(os.path.getsize(z) // 1000000, 'MB', s)
PY
cp setup/HeatwaveSetup.exe "$out/"
