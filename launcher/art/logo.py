"""Draws Heatwave's logo, a sun over two long, tapering heat waves, in two colours: logo.svg, logo.png
and heatwave.ico. Run in this folder: python logo.py (needs Pillow)."""
import math
from PIL import Image, ImageDraw

BLUE, MINT = "#0F65F2", "#E2F9C9"
S = 256.0                       # the drawing's side
CX, CY, R = 128.0, 128.0, 78.0  # the sun
# The waves cut out of it: middle height at the sun's middle, greatest thickness, swing.
CUTS = [(136.0, 11.0, 11.0), (168.0, 15.0, 11.0)]
FEW = [(150.0, 24.0, 13.0)]     # for the smallest icons


def cut(y, thick, swing, n=72):
    """One slow S across the sun, thin where it enters and full where it leaves."""
    x0, x1 = CX - R - 4, CX + R + 4
    top, low = [], []
    for i in range(n + 1):
        t = i / n
        mid = y - swing * math.sin(2 * math.pi * t)
        half = thick * (0.12 + 0.88 * t * t * (3 - 2 * t)) / 2
        x = x0 + (x1 - x0) * t
        top.append((x, mid - half))
        low.append((x, mid + half))
    return top + low[::-1]


def tile():
    """The ground: a plain square."""
    return [(0, 0), (S, 0), (S, S), (0, S)]


def picture(size, cuts):
    over = 8
    k = size * over / S
    im = Image.new("RGBA", (size * over,) * 2, (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    at = lambda ps: [(x * k, y * k) for x, y in ps]
    d.polygon(at(tile()), BLUE)
    d.ellipse(((CX - R) * k, (CY - R) * k, (CX + R) * k, (CY + R) * k), MINT)
    for c in cuts:
        d.polygon(at(cut(*c, n=400)), BLUE)
    return im.resize((size, size), Image.LANCZOS)


def path(points):
    return "M" + "L".join(f"{x:.1f} {y:.1f}" for x, y in points) + "Z"


with open("logo.svg", "w", encoding="utf-8", newline="\n") as f:
    f.write(f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256"><title>Heatwave</title>'
            f'<path fill="{BLUE}" d="{path(tile())}"/><circle cx="{CX:g}" cy="{CY:g}" r="{R:g}" fill="{MINT}"/>'
            f'<path fill="{BLUE}" d="{"".join(path(cut(*c)) for c in CUTS)}"/></svg>\n')
picture(512, CUTS).save("logo.png")
sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
pictures = [picture(s, FEW if s <= 20 else CUTS) for s in sizes]
pictures[-1].save("heatwave.ico", sizes=[(s, s) for s in sizes], append_images=pictures[:-1])
