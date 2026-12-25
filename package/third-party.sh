#!/bin/bash
# The files others made and we pass on (licenses/THIRD-PARTY.txt says whose): package/third-party.sh <folder>
# Taken from the first release's zip, and only if each is the very file named in third-party.sha256. They can be
# compared with AMD's, Intel's, Microsoft's and OptiScaler's own downloads by the same sums.
set -e
sums=$(cd "$(dirname "$0")" && pwd)/third-party.sha256
mkdir -p "$1"; cd "$1"
curl -fsSL --retry 3 -o release.zip https://github.com/cokko22/heatwave/releases/download/release-test/Heatwave-windows.zip
python - "$sums" <<'PY'
import sys, zipfile, os
z = zipfile.ZipFile('release.zip')
for line in open(sys.argv[1]):
    name = line.split(None, 1)[1].strip()
    os.makedirs(os.path.dirname(name), exist_ok=True)
    open(name, 'wb').write(z.read('Heatwave/' + name))
PY
rm release.zip
sha256sum -c "$sums"
