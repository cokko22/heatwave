import re
import sys; t=open(sys.argv[1],encoding='utf-8-sig').read()  # the package's bin/launch.ps1
for m in re.finditer(r"^\$env:(LARP_\w+) = '([^']*)'",t,re.M):
    if m[1] not in('LARP_TRAINER',): print(f"export {m[1]}='{m[2]}'")
