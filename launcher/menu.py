# Writes menu.tsv, the F10 menu's settings for the launcher, from the game's own list: page, key, name, about, choices.
import re, json, os
here = os.path.dirname(os.path.abspath(__file__))
src = open(os.path.join(here, '../crates/larp-game/src/settings.rs'), encoding='utf-8').read()
en = json.load(open(os.path.join(here, '../locales/en.json'), encoding='utf-8-sig'))
def text(key, default):
    if key in en: return en[key]
    d = en
    for p in key.split('.'):
        if not isinstance(d, dict) or p not in d: return default
        d = d[p]
    return d
CH = r'\b(?:c|choice)\(\s*"([^"]*)"'
named = {m[1]: re.findall(CH, m[2]) for m in re.finditer(r'const ([A-Z0-9_]+): &\[Choice\] =\s*&\[(.*?)\];', src, re.S)}
S = r'"((?:[^"\\]|\\.)*)"'
table = src[src.index('pub const SETTINGS'):]
rows = []
for m in re.finditer(r'Setting \{\s*key: "(\w+)",\s*page: Page::(\w+),\s*label: ' + S + r',\s*about: ' + S + r'(.*?)when:|untested\(\s*"(\w+)",\s*' + S + r',\s*' + S + r'(.*?)When::', table, re.S):
    if 'no reader of it was found' in m[0]: continue  # (the game never reads it: not offered)
    if m[1]: key, page, label, about, rest = m[1], m[2], m[3], m[4], m[5]
    else: key, page, label, about, rest = m[6], 'Untested', m[7], m[8], m[9]
    own = re.search(r'choices: &\[(.*?)\]', rest, re.S)
    choices = re.findall(CH, own[1] if own else rest)
    if not choices:
        for n, v in named.items():
            if re.search(r'\b' + n + r'\b', rest): choices = v
    if not choices: print('no choices:', key); continue
    rows.append('\t'.join([page, key, text('setting.%s.label' % key, label), text('setting.%s.about' % key, about).replace('\t', ' ').replace('\n', ' '), '|'.join(choices)]))
open(os.path.join(here, 'menu.tsv'), 'w', encoding='utf-8', newline='\n').write('\n'.join(rows) + '\n')
print(len(rows), 'settings;', sum(r.startswith('Picture') for r in rows), 'on Picture')
