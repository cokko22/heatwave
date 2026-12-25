# Draws art/title.png: the name on the first page, slanted, blue to mint, cut through by two waves.
import math, os
from PIL import Image, ImageDraw, ImageFont, ImageFilter
K = 3  # drawn three times as large for clean edges
size, lean = 146, 0.2
font = ImageFont.truetype('C:/Windows/Fonts/seguibl.ttf', size * K)
w = int(font.getlength('HEATWAVE'))
W, H, base, pad = w + int(size * K * lean) + 80 * K, 200 * K, 150 * K, 30 * K
m = Image.new('L', (W, H), 0)
d = ImageDraw.Draw(m)
d.text((pad, base), 'HEATWAVE', font=font, fill=255, anchor='ls')
for up in (50, 24):
    mid = [(x, base - up * K + 9 * K * math.sin((x - pad) / (52 * K))) for x in range(0, W, 2)]
    d.polygon([(x, y - 4.5 * K) for x, y in mid] + [(x, y + 4.5 * K) for x, y in reversed(mid)], fill=0)
m = m.transform(m.size, Image.AFFINE, (1, lean, -lean * base, 0, 1, 0), Image.BICUBIC)
grad = Image.new('RGBA', (W, 1))
a, b = (40, 128, 255), (226, 249, 201)
for x in range(W):
    t = min(1, max(0, (x - pad) / w))
    grad.putpixel((x, 0), tuple(int(p + (q - p) * t) for p, q in zip(a, b)) + (255,))
word = grad.resize((W, H))
word.putalpha(m)
out = Image.new('RGBA', (W, H), (0, 0, 0, 0))
shade = Image.new('RGBA', (W, H), (0, 0, 0, 0))
shade.paste((0, 0, 0, 200), (3 * K, 5 * K), m)
out.alpha_composite(shade.filter(ImageFilter.GaussianBlur(8 * K)))
out.alpha_composite(word)
out = out.resize((W // K, H // K), Image.LANCZOS)
out.save(os.path.join(os.path.dirname(os.path.abspath(__file__)), 'title.png'))
print(out.size)
