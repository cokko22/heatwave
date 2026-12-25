# Paints art/scene.jpg, the launcher's background: a bay city at blue hour.
# The city is a small 3D model (plans in metres, walls raised from them), drawn wall by wall into a
# depth buffer, then lit per pixel. A second view from under the water gives the true reflection.
# All light is linear until the grade at the end. Needs numpy and Pillow only.
import numpy as np, random, os, time
from concurrent.futures import ThreadPoolExecutor
from PIL import Image, ImageDraw

W, H = 2240, 1400
HZ = 806            # horizon row
F = 2400.0          # focal length in picture pixels
CX = 1120.0
SHOWN = (410, 0, 2240, 1208)     # what the launcher has room for: right of its side bar, over its button row (2x)
CAM = 6.0           # eye height over the water, metres
SUN = -0.135        # where the afterglow sits, as x/F from the middle
OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'scene.jpg')
random.seed(5); rng = np.random.default_rng(5)
pool = ThreadPoolExecutor(min(12, os.cpu_count() or 4))
T0 = time.time()
f32 = np.float32


# ---------------------------------------------------------------- helpers
def lin(*c):
    c = np.array(c, f32) / 255
    return np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4).astype(f32)

def smooth(a, b, x):
    t = np.clip((x - a) / (b - a), 0, 1); return t * t * (3 - 2 * t)

def ramp(x, stops):
    p = [s[0] for s in stops]; c = np.array([lin(*s[1]) for s in stops])
    return np.stack([np.interp(x, p, c[:, i]) for i in range(3)], -1).astype(f32)

def h(*k):
    """repeatable 0..1 noise from whole numbers"""
    v = np.uint32(2166136261)
    with np.errstate(over='ignore'):
        for a in k:
            a = np.asarray(a).astype(np.int64).astype(np.uint32)
            v = (v ^ a) * np.uint32(16777619); v = v ^ (v >> np.uint32(15)); v = v * np.uint32(2246822519)
        v = v ^ (v >> np.uint32(13)); v = v * np.uint32(3266489917); v = v ^ (v >> np.uint32(16))
    return v.astype(f32) / f32(4294967296)

def perlin(x, y, seed):
    ix, iy = np.floor(x), np.floor(y); fx, fy = (x - ix).astype(f32), (y - iy).astype(f32)
    def g(dx, dy):
        a = h(ix + dx, iy + dy, seed) * 6.2831853
        return np.cos(a) * (fx - dx) + np.sin(a) * (fy - dy)
    u, v = fx * fx * fx * (fx * (fx * 6 - 15) + 10), fy * fy * fy * (fy * (fy * 6 - 15) + 10)
    a, b, c, d = g(0, 0), g(1, 0), g(0, 1), g(1, 1)
    return (a + (b - a) * u) * (1 - v) + (c + (d - c) * u) * v

def rows(fn, n, step=48):
    """run fn(first, last) over bands on all threads and stack the answers"""
    return np.concatenate(list(pool.map(lambda a: fn(a, min(n, a + step)), range(0, n, step))))

def resize(a, w, hh, how=Image.BICUBIC):
    if a.ndim == 2: return np.asarray(Image.fromarray(a.astype(f32)).resize((w, hh), how), f32)
    return np.stack(list(pool.map(lambda i: resize(a[..., i], w, hh, how), range(a.shape[2]))), -1)

def conv(a, sig, axis):
    if sig < 0.3: return a
    r = int(sig * 3 + 1); k = np.exp(-0.5 * (np.arange(-r, r + 1) / sig) ** 2); k = (k / k.sum()).astype(f32)
    p = [(0, 0)] * a.ndim; p[axis] = (r, r); b = np.pad(a, p, 'edge'); n = a.shape[axis]; out = np.zeros_like(a)
    for i, w in enumerate(k):
        s = [slice(None)] * a.ndim; s[axis] = slice(i, i + n); out += b[tuple(s)] * w
    return out

def blur(a, sx, sy=None):
    sy = sx if sy is None else sy; hh, w = a.shape[:2]
    kx, ky = max(1, int(sx / 3)), max(1, int(sy / 3))
    b = resize(a, max(2, w // kx), max(2, hh // ky), Image.BOX) if kx * ky > 1 else a
    b = conv(conv(b, sx / kx, 1), sy / ky, 0)
    return resize(b, w, hh, Image.BILINEAR) if kx * ky > 1 else b


# ---------------------------------------------------------------- sky
NEAR = [(0, (255, 214, 168)), (.012, (246, 206, 170)), (.035, (176, 204, 184)), (.07, (96, 172, 184)), (.12, (44, 122, 172)),
        (.18, (24, 78, 138)), (.26, (14, 44, 90)), (.34, (9, 24, 54)), (.6, (5, 12, 32))]
AWAY = [(0, (74, 104, 134)), (.03, (52, 96, 142)), (.08, (30, 76, 134)), (.15, (18, 54, 108)), (.24, (11, 34, 76)), (.34, (7, 20, 48)), (.6, (4, 10, 28))]
BACK = [(0, (58, 84, 128)), (.05, (50, 88, 146)), (.2, (32, 66, 122)), (.6, (12, 28, 64)), (1.5, (5, 11, 30))]

def dome(az, el):
    """clear sky by direction; az 0 is straight ahead"""
    d = np.abs(az - SUN); near = np.exp(-(d / .34) ** 2)[..., None]; front = smooth(1.9, .6, d)[..., None]
    el = np.maximum(el, 0)
    return (ramp(el, NEAR) * near + ramp(el, AWAY) * (1 - near)) * front + ramp(el, BACK) * (1 - front)

def sky_rows(y0, y1):
    y, x = np.mgrid[y0:y1, 0:W].astype(f32)
    el, xr = (HZ - y) / F, (x - CX) / F
    c = dome(xr, el)
    # a cloud deck seen in perspective; octaves finer than a pixel fade out
    k = 1 / (np.maximum(el, 0) + .035); u, v = xr * k * 1.15, k * .62
    foot = k * k * .62 / F
    wx, wy = perlin(u * .7, v * .7, 91), perlin(u * .7 + 9, v * .7, 92)
    def fbm(du, dv, oct_):
        s = 0; a = 1.0
        for o in range(oct_):
            q = 2.07 ** o * .62
            s = s + a * perlin((u + du + wx * .55) * q * .62 + o * 7, (v + dv + wy * .55) * q * 1.15, 20 + o) * smooth(.55, .15, foot * q)
            a *= .54
        return s
    n = fbm(0, 0, 7); n2 = fbm(-.02, .13, 5)
    cover = .02 + .20 * smooth(-.15, .30, xr) - .16 * smooth(.19, .30, el) + .05 * smooth(.10, .02, el)
    d = smooth(-.02, .52, n + cover); d2 = smooth(-.02, .52, n2 + cover)
    edge = np.clip(d - d2 + .16, 0, 1) * (1 - d * .55)
    glow = np.exp(-((xr - SUN) / .30) ** 2)
    dark = ramp(el, [(0, (62, 82, 106)), (.05, (34, 62, 98)), (.12, (18, 42, 82)), (.22, (10, 25, 56)), (.35, (6, 14, 34))])
    light = ramp(el, [(0, (255, 205, 160)), (.05, (240, 176, 150)), (.11, (140, 150, 176)), (.2, (52, 88, 146)), (.35, (18, 34, 72))])
    body = dark * (1 + .9 * glow[..., None] * smooth(.2, 0, el)[..., None]) + light * (edge * (.25 + 1.15 * glow))[..., None]
    a = (d * .86 * smooth(.0, .02, el))[..., None]
    c = c * (1 - a) + body * a
    # a few stars up high
    st = h(x, y, 77); s = (st > .99972) * smooth(.17, .32, el) * (1 - d) * h(x, y, 78) ** 3
    return (c + s[..., None] * lin(200, 220, 255) * .8).astype(f32)


# ---------------------------------------------------------------- the city's plan
walls, mats, points = [], [], []        # points: small lamps (X, D, z, colour, strength)
GLASS, CONDO, STONE, GLOW, PLAIN, FLOOD = range(6)

def material(kind, z0=0, z1=1, fh=3.8, bw=1.6, wx=.86, wz=.72, lit=.25, run=5, warm=.5, alb=(70, 80, 95), gloss=.5, emit=(0, 0, 0), power=1.0, vary=1.0):
    mats.append([kind, z0, max(z1 - z0, .1), fh, bw, wx, wz, lit, run, warm, *lin(*alb), gloss, *(lin(*emit) * power), random.randint(1, 1 << 20), vary])
    return len(mats) - 1

def rect(w, d): return [(-w / 2, -d / 2), (w / 2, -d / 2), (w / 2, d / 2), (-w / 2, d / 2)], False
def cham(w, d, c):
    a, b = w / 2, d / 2
    return [(-a + c, -b), (a - c, -b), (a, -b + c), (a, b - c), (a - c, b), (-a + c, b), (-a, b - c), (-a, -b + c)], False
def oval(w, d, n=36, p=2.0):
    t = np.linspace(0, 2 * np.pi, n, endpoint=False) - np.pi / 2
    f = lambda v: np.sign(v) * np.abs(v) ** (2 / p)
    return list(zip(w / 2 * f(np.cos(t)), d / 2 * f(np.sin(t)))), True
def bow(w, d, b, n=14):
    """flat back, front swelling toward the bay"""
    x = np.linspace(-w / 2, w / 2, n)
    return [(a, -d / 2 - b * (1 - (2 * a / w) ** 2)) for a in x] + [(w / 2, d / 2), (-w / 2, d / 2)], False
def cross(w, d, c):
    a, b = w / 2, d / 2
    return [(-a + c, -b), (a - c, -b), (a - c, -b + c), (a, -b + c), (a, b - c), (a - c, b - c), (a - c, b), (-a + c, b), (-a + c, b - c), (-a, b - c), (-a, -b + c), (-a + c, -b + c)], False
def scale(shape, s): return [(x * s, y * s) for x, y in shape[0]], shape[1]

def raise_(shape, X, D, rot, z0, z1, m, slope=(0, 0), back=True):
    pts, round_ = shape; ca, sa = np.cos(rot), np.sin(rot)
    P = [(X + x * ca - y * sa, D + x * sa + y * ca) for x, y in pts]
    top = [z1 + slope[0] * x + slope[1] * y for x, y in pts]
    n = len(P); N = []
    for i in range(n):
        ax, ay = P[i]; bx, by = P[(i + 1) % n]; L = np.hypot(bx - ax, by - ay) or 1
        N.append(((by - ay) / L, -(bx - ax) / L, L))
    u = 0
    for i in range(n):
        j = (i + 1) % n; nx, ny, L = N[i]
        facing = nx * P[i][0] + ny * P[i][1] < 0
        if round_:
            p, q = N[i - 1], N[j]; n0 = ((nx + p[0]) / 2, (ny + p[1]) / 2); n1 = ((nx + q[0]) / 2, (ny + q[1]) / 2)
        else: n0 = n1 = (nx, ny)
        if facing: walls.append([*P[i], *P[j], z0, top[i], top[j], *n0, *n1, u, u + L, m])
        elif back and slope != (0, 0): walls.append([*P[i], *P[j], z0, top[i], top[j], 0, -1, 0, -1, u, u + L, ROOF])
        u += L

ROOF = material(PLAIN, alb=(74, 92, 116))
STEEL = material(PLAIN, alb=(34, 40, 52))
RED = (255, 44, 30)

def at(sx, D): return (sx - CX) / F * D

def spire(X, D, z, tall, w=2.4, lamp=True):
    for i in range(5):
        a = w * (1 - i / 5.6)
        raise_(rect(a, a), X, D, .4, z + tall * i / 5, z + tall * (i + 1) / 5, STEEL)
    if lamp: points.append((X, D, z + tall, RED, 2.6)); points.append((X, D, z + tall * .45, RED, 1.0))

def plant(shape, X, D, rot, z, tall=7):
    """rooftop machinery: a dull screen and a few boxes and masts"""
    raise_(scale(shape, .62), X, D, rot, z, z + tall, STEEL)
    for _ in range(random.randint(1, 3)):
        raise_(rect(random.uniform(3, 7), 5), X + random.uniform(-9, 9), D, rot, z, z + tall + random.uniform(1, 5), STEEL)
    if random.random() < .5: raise_(rect(.7, .7), X + random.uniform(-8, 8), D, rot, z, z + tall + random.uniform(8, 22), STEEL)

def neon(shape, X, D, rot, z, colour, power=3.0, thick=1.1, slope=(0, 0)):
    m = material(GLOW, z, z + thick, emit=colour, power=power)
    raise_(scale(shape, 1.015), X, D, rot, z, z + thick, m, slope, False)

MINT, GREEN, BLUE, CYAN, PINK, AMBER, WHITE = (170, 255, 200), (90, 235, 90), (50, 120, 255), (90, 220, 255), (255, 80, 150), (255, 196, 124), (255, 236, 205)

def edge(shape, X, D, rot, z0, z1, colour, power=1.15, thick=.6, slope=(0, 0)):
    """a line of light up the corner nearest the bay"""
    ca, sa = np.cos(rot), np.sin(rot); P = [(X + x * ca - y * sa, D + x * sa + y * ca) for x, y in shape[0]]; i = min(range(len(P)), key=lambda q: P[q][1]); x, d = P[i]; z1 += slope[0] * shape[0][i][0] + slope[1] * shape[0][i][1]
    raise_(rect(thick, thick), x, d - .3, 0, z0, z1, material(GLOW, z0, z1, emit=colour, power=power))

def tower(kind, sx, D, w, d, tall, rot=0.0, top='flat', accent=None, plan='rect', cut=.55, line=None, **kw):
    X = at(sx, D)
    shape = {'rect': lambda: rect(w, d), 'cham': lambda: cham(w, d, w * .16), 'oval': lambda: oval(w, d), 'squircle': lambda: oval(w, d, 44, 4.0),
             'bow': lambda: bow(w, d, w * .16), 'cross': lambda: cross(w, d, w * .15)}[plan]()
    base = dict(
        GLASS=dict(kind=GLASS, fh=4.0, bw=1.55, wx=.90, wz=.76, lit=.30, run=7, warm=.42, alb=(62, 76, 96), gloss=.62),
        CONDO=dict(kind=CONDO, fh=3.3, bw=3.3, wx=.80, wz=.70, lit=.42, run=2, warm=.86, alb=(150, 158, 170), gloss=.30),
        STONE=dict(kind=STONE, fh=3.7, bw=2.9, wx=.46, wz=.54, lit=.24, run=2, warm=.75, alb=(112, 108, 108), gloss=.18))[kind].copy()
    base.update(kw)
    pod = random.uniform(9, 20)
    if D < 1700:            # shops and lobby
        raise_(scale(rect(w, d), 1.22), X, D - 4, rot, 0, pod, material(GLASS, 0, pod, fh=5.2, bw=3.4, wx=.86, wz=.74, lit=.62, run=3, warm=.8, alb=(90, 94, 100), gloss=.3))
    m = lambda z0, z1: material(z0=z0, z1=z1, **base)
    if line: edge(shape, X, D, rot, pod, tall * .92 if top == 'twin' else tall - abs(cut) * w / 2 if top == 'slant' else tall, line, slope=(cut, .10) if top == 'slant' else (0, 0))
    if top == 'steps':      # deco: narrowing blocks and a floodlit crown
        cuts = [(0, .70, 1), (.70, .82, .82), (.82, .90, .64), (.90, .94, .48)]
        for a, b, s in cuts: raise_(scale(shape, s), X, D, rot, tall * a, tall * b, m(tall * a, tall * b))
        for a, b, s in cuts[1:]:
            raise_(scale(shape, s * 1.012), X, D, rot, tall * a, tall * a + (b - a) * tall * .55, material(FLOOD, tall * a, tall * a + (b - a) * tall * .55, bw=1.9, alb=(120, 116, 112), emit=accent or AMBER, power=.80))
        for i in range(7):
            z0, z1 = tall * (.94 + i * .0125), tall * (.94 + (i + 1) * .0125)
            raise_(scale(shape, .40 * (1 - i / 7.4)), X, D, rot, z0, z1, material(FLOOD, z0, z1 + 5, bw=1.5, alb=(150, 145, 135), emit=accent or AMBER, power=1.0 - i * .07))
        spire(X, D, tall * 1.02, tall * .13, 2.0)
    elif top == 'slant':    # glass sliced on the diagonal
        s = cut
        raise_(shape, X, D, rot, 0, tall - abs(s) * w / 2, m(0, tall), slope=(s, .10))
        if accent: neon(shape, X, D, rot, tall - abs(s) * w / 2, accent, 2.4, 1.3, slope=(s, .10))
    elif top == 'crown':    # an open lit lantern above the last floor
        raise_(shape, X, D, rot, 0, tall, m(0, tall)); raise_(scale(shape, .86), X, D, rot, tall, tall + 12, material(FLOOD, tall, tall + 12, bw=2.0, alb=(150, 155, 160), emit=accent or WHITE, power=.95))
        raise_(scale(shape, .97), X, D, rot, tall + 12, tall + 14, STEEL); plant(shape, X, D, rot, tall + 13, 4)
    elif top == 'sail':     # two shells of different height
        raise_(shape, X, D, rot, 0, tall * .90, m(0, tall)); raise_(scale(shape, .72), X + w * .10, D, rot, tall * .9, tall, m(0, tall))
        raise_(scale(shape, .60), X + w * .10, D, rot, tall, tall + 9, material(FLOOD, tall, tall + 9, bw=2.0, alb=(150, 160, 170), emit=accent or (190, 225, 255), power=.8)); raise_(scale(shape, .66), X + w * .1, D, rot, tall + 9, tall + 10.5, STEEL)
        raise_(scale(shape, .93), X, D, rot, tall * .9, tall * .9 + 3, STEEL)
        spire(X + w * .1, D, tall, tall * .12)
    elif top == 'twin':
        raise_(shape, X, D, rot, 0, tall * .93, m(0, tall));
        for s in (-1, 1): raise_(rect(w * .2, d * .7), X + s * w * .27 * np.cos(rot), D + s * w * .27 * np.sin(rot), rot, tall * .93, tall * .985, m(0, tall)); spire(X + s * w * .27 * np.cos(rot), D + s * w * .27 * np.sin(rot), tall * .985, tall * .11, 1.6)
    else:
        raise_(shape, X, D, rot, 0, tall, m(0, tall)); raise_(scale(shape, 1.01), X, D, rot, tall, tall + 1.6, STEEL)
        plant(shape, X, D, rot, tall + 1)
        if accent: neon(shape, X, D, rot, tall - .4, accent, 2.2, 1.4)
        if top == 'mast': spire(X, D, tall + 6, tall * .2)

def shore_d(sx):            # how far the waterfront lies at a picture column
    return np.interp(sx, [-200, 250, 600, 950, 1250, 1600, 2000, 2400], [3600, 3400, 2700, 1750, 1260, 1010, 880, 800])

# the leading towers, placed by hand: (material, column, distance, width, depth, height, ...)
G, C, S = 'GLASS', 'CONDO', 'STONE'
tower(G, 1496, 1190, 44, 40, 246, .62, 'slant', None, 'rect', cut=.70, lit=.26, line=(70, 150, 255))
tower(S, 1392, 1330, 42, 40, 222, -.5, 'steps', AMBER, 'cross', lit=.30)
tower(G, 1642, 1240, 46, 46, 292, .70, 'sail', None, 'cham', lit=.26)
tower(C, 1574, 1060, 34, 24, 136, .42, 'flat', MINT, 'bow')
tower(C, 1728, 1010, 30, 28, 186, -.55, 'crown', WHITE, 'cham')
tower(G, 1816, 1220, 40, 40, 236, -.75, 'twin', None, 'rect', lit=.30, warm=.3)
tower(S, 1894, 1010, 32, 32, 134, .55, 'steps', MINT, 'cross')
tower(C, 1965, 940, 36, 22, 170, .35, 'flat', None, 'squircle')
tower(G, 2066, 1120, 44, 40, 212, .6, 'slant', None, 'rect', cut=-.6)
tower(C, 2172, 930, 34, 24, 124, -.4, 'flat', BLUE, 'bow')
tower(G, 1302, 1420, 38, 38, 176, .3, 'crown', (150, 205, 255), 'oval', lit=.30)
tower(C, 1236, 1400, 26, 26, 128, -.6, 'flat', None, 'rect')
tower(C, 1446, 1130, 30, 22, 92, -.5, 'flat', None, 'rect')
tower(G, 1158, 1640, 36, 36, 164, .62, 'slant', None, 'rect', cut=.6, line=MINT)
tower(S, 1078, 1720, 34, 34, 120, -.5, 'steps', AMBER, 'cross')
tower(C, 1016, 1800, 40, 24, 84, .4, 'flat', None, 'bow')
tower(G, 946, 1960, 32, 32, 112, -.6, 'mast', None, 'rect')
tower(C, 880, 2050, 46, 26, 62, .3, 'flat', None, 'rect')

for sx, D, w, z, top, plan in [(1198, 2300, 38, 246, 'flat', 'squircle'), (1268, 2150, 34, 292, 'slant', 'rect'), (1345, 2250, 40, 318, 'mast', 'cham'), (1572, 2000, 40, 372, 'crown', 'oval'), (1448, 2300, 34, 330, 'flat', 'cham'), (1770, 2100, 34, 372, 'mast', 'rect'), (1872, 2000, 40, 330, 'slant', 'rect'), (2130, 2100, 44, 330, 'flat', 'cham')]:
    tower(G, sx, D, w, w, z, random.uniform(.3, .8), top, None, plan, lit=.30, warm=random.uniform(.3, .7))

def fill(n, x0, x1, back0, back1, envelope, wmin=26, wmax=52, spread=.35):
    for i in range(n):
        sx = x0 + (x1 - x0) * (i + random.random()) / n
        D = shore_d(sx) + random.uniform(back0, back1); tall = envelope(sx) * random.uniform(1 - spread, 1 + spread * .6)
        kind = random.choice([G, G, C, C, S]); w = random.uniform(wmin, wmax)
        top = random.choice(['flat', 'flat', 'flat', 'crown', 'mast', 'slant']) if tall > 80 else 'flat'
        if kind == S and tall > 70: top = 'steps'
        tower(kind, sx, D, w, random.uniform(20, 34), tall, random.choice([-1, 1]) * random.uniform(.25, .75), top,
              random.choice([None] * 9 + [BLUE, MINT, WHITE]), random.choice(['rect', 'cham', 'bow', 'squircle', 'cross']), lit=random.choice([.10, .16, .24, .36]), warm=random.uniform(.25, .9))
peak = lambda x: np.interp(x, [500, 800, 1000, 1200, 1500, 1700, 2000, 2300], [18, 42, 74, 112, 150, 165, 140, 120])
fill(17, 860, 2330, 230, 480, lambda x: peak(x) * .82, 24, 40, .5)
fill(30, 720, 2330, 650, 1100, lambda x: peak(x) * 1.22, 24, 42, .5)
fill(44, 420, 2330, 1700, 2900, lambda x: peak(x) * (1.7 + .9 * float(smooth(1150, 1500, x))) + 10, 34, 62, .5)
fill(30, 560, 2300, 60, 130, lambda x: 20 + peak(x) * .20, 30, 60)
fill(26, 40, 900, 100, 500, lambda x: 16 + 14 * np.sin(x * .011) ** 2, 40, 90, .5)
# the hotels on the front, low, with tubes of neon
for sx in range(1130, 2240, 47):
    if random.random() < .22: continue
    D = shore_d(sx) + 34; X = at(sx, D); w = random.uniform(17, 26); tall = random.uniform(11, 20); col = random.choice([PINK, CYAN, MINT, GREEN, BLUE, AMBER])
    raise_(rect(w, 14), X, D, .08, 0, tall, material(STONE, 0, tall, fh=3.5, bw=2.6, wx=.6, wz=.5, lit=.5, run=2, warm=.95, alb=(150, 140, 140), gloss=.1))
    raise_(rect(w * .09, 15), X + w * random.uniform(-.3, .3), D - 1, .08, 0, tall + 6, material(FLOOD, tall * .3, tall + 6, bw=9, alb=(90, 88, 92), emit=col, power=.5))
    if random.random() < .6: neon(rect(w, 14), X, D, .08, tall, col, 2.6, .8)
    if random.random() < .3: neon(rect(w, 14), X, D, .08, tall * .5, col, 1.6, .5)

walls = np.array(walls, np.float64); mats_a = np.array(mats, f32)


# ---------------------------------------------------------------- walls into a depth buffer, then light
def draw_city(cam, k, rows_n):
    """returns (light, cover) for rows 0..rows_n of the picture, k times as fine; cam < 0 looks up from below"""
    w, hh = W * k, rows_n * k
    depth = np.full((hh, w), 1e9, f32); wid = np.full((hh, w), -1, np.int32); U = np.zeros((hh, w), f32); Z = np.zeros((hh, w), f32); TT = np.zeros((hh, w), f32)
    order = np.argsort((walls[:, 1] + walls[:, 3]))
    for i in order:
        ax, ad, bx, bd, z0, za, zb = walls[i, :7]; u0, u1 = walls[i, 11:13]
        p, q = CX + F * ax / ad, CX + F * bx / bd
        c0, c1 = max(0, int(np.ceil(min(p, q) * k - .5))), min(w, int(np.ceil(max(p, q) * k - .5)))
        if c1 <= c0: continue
        xr = ((np.arange(c0, c1) + .5) / k - CX) / F
        den = (bx - ax) - xr * (bd - ad); s = np.clip((xr * ad - ax) / np.where(np.abs(den) < 1e-9, 1e-9, den), 0, 1)
        d = ad + s * (bd - ad); zt = za + s * (zb - za)
        yt = (HZ - F * (zt - cam) / d) * k; yb = (HZ - F * (z0 - cam) / d) * k
        r0, r1 = max(0, int(yt.min())), min(hh, int(yb.max()) + 1)
        if r1 <= r0: continue
        y = (np.arange(r0, r1) + .5)[:, None]
        m = (y >= yt) & (y < yb) & (d < depth[r0:r1, c0:c1])
        if not m.any(): continue
        sl = (slice(r0, r1), slice(c0, c1)); z = cam + (HZ - y / k) * d / F
        np.copyto(depth[sl], np.broadcast_to(d, m.shape).astype(f32), where=m); wid[sl][m] = i
        np.copyto(U[sl], np.broadcast_to(u0 + s * (u1 - u0), m.shape).astype(f32), where=m); np.copyto(Z[sl], z.astype(f32), where=m); np.copyto(TT[sl], np.broadcast_to(s, m.shape).astype(f32), where=m)

    wa = walls.astype(f32)
    def light(a, b):
        out = np.zeros((b - a, w, 3), f32); sel = wid[a:b] >= 0
        if not sel.any(): return out
        yy, xx = np.nonzero(sel); i = wid[a:b][sel]; wl = wa[i]; m = mats_a[wl[:, 13].astype(int)]
        d, u, z, s = depth[a:b][sel], U[a:b][sel], Z[a:b][sel], TT[a:b][sel]
        kind, zb, zh, fh, bw, wx, wz, lit, run, warm = m[:, :10].T; alb, gloss, emit, seed, vary = m[:, 10:13], m[:, 13], m[:, 14:17], m[:, 17], m[:, 18]
        nx, nd = wl[:, 7] * (1 - s) + wl[:, 9] * s, wl[:, 8] * (1 - s) + wl[:, 10] * s; L = np.hypot(nx, nd); nx, nd = nx / L, nd / L
        vx, vd = ((xx + .5) / k - CX) / F, np.ones_like(nx); el = (HZ - (yy + a + .5) / k) / F
        cos = np.clip(-(nx * vx + nd * vd) / np.hypot(vx, 1), .03, 1)
        # the grid of floors and bays
        gu, gz = u / bw, (z - zb) / fh; iu, iz = np.floor(gu), np.floor(gz); fu, fz = gu - iu, gz - iz
        pu, pz = d / (F * k) / cos / bw, d / (F * k) / fh
        def bar(x, lo, hi, p):
            sharp = np.clip((x - lo) / p + .5, 0, 1) * np.clip((hi - x) / p + .5, 0, 1); q = smooth(.35, 1.0, p); return sharp * (1 - q) + (hi - lo) * q
        condo, stone, glass = kind == CONDO, kind == STONE, kind == GLASS
        mu = bar(fu, (1 - wx) / 2, (1 + wx) / 2, pu); zlo = np.where(condo, .12, np.where(stone, .24, 1 - wz)); mz = bar(fz, zlo, np.minimum(zlo + wz, .99), pz)
        win = mu * mz * (kind <= STONE)
        plantroom = glass & (np.mod(iz + np.floor(seed % 17), 21) == 0) & (iz > 4); ribs = glass * bar(np.mod(gu / 4, 1), 0, .10, pu / 4) * (h(seed, 31) < .6)
        win = win * (1 - .85 * plantroom) * (1 - .75 * ribs)
        # who is home: runs of bays share a tenant, some floors are busy, some dark
        ten = np.floor((iu + np.floor(h(iz, seed, 1) * run)) / run)
        busy = h(np.floor(iz / 4), seed, 2); zone = .35 + 1.5 * busy * busy
        fl = h(iz, seed, 3); share = np.where(fl < .05, .92, np.where(fl > .86, .02, lit * zone))
        on = h(ten, iz, seed, 4) < share; on = on & (h(iu, iz, seed, 5) > np.where(condo, .10, .14))
        stray = h(iu, iz, seed, 6) < .025; b0 = h(ten, iz, seed, 7); b1 = h(iu, iz, seed, 8)
        amt = (on | stray) * (.05 + 1.7 * b0 ** 4 + .20 * b0) * (.55 + .6 * b1)
        tone = h(ten, iz, seed, 9) + (warm - .5) * 1.1
        tint = np.where((tone > .55)[:, None], np.array((1, .60, .27), f32), np.where((tone > .22)[:, None], np.array((1, .80, .54), f32), np.array((.62, .88, 1.0), f32)))
        inz = np.clip((fz - zlo) / np.maximum(wz, .1), 0, 1); blind = h(iu, iz, seed, 10); hung = np.where(blind < .4, .35 + .65 * smooth(.0, .15, inz - blind), 1)
        inside = tint * (amt * (.42 + .95 * inz ** 1.5) * hung)[:, None] * 1.25
        # glass returns the dusk behind the camera, or the glow when seen edge-on; panes sit a little out of true
        wob = (h(np.floor(iu / 2), np.floor(iz), seed, 11) - .5) * .05 * (kind == GLASS); dot = 2 * (vx * nx + vd * nd)
        rx, rd = vx - dot * (nx + wob), vd - dot * nd; az = np.arctan2(rx, rd); rel = np.abs(el + (h(iu, iz, seed, 12) - .5) * .03 + .02)
        seen = dome(az, rel * 1.6 + .02)
        opp = .06 + .16 * h(np.floor(az * 9 + seed * .37), 5) ** 1.5; seen = seen * (1 - .62 * smooth(.012, -.012, rel - opp))[:, None]
        fres = gloss * .62 + (1 - gloss * .62) * (1 - cos) ** 4.2
        pane = seen * fres[:, None] + lin(9, 15, 26) * .5
        # skin between the panes, by the dusk and by the street
        side = np.sign(((xx + .5) / k) - (CX + SUN * F)); key = np.clip(-nx * side, 0, 1) ** 1.2         # faces turned to the afterglow
        amb = lin(38, 60, 106) * ((.50 + .50 * smooth(0, 170, z)) * (.55 + .45 * smooth(-.2, .6, nx * side * -1 + .25)))[:, None] + lin(168, 196, 200) * (key * (.45 + .8 * smooth(0, 200, z)))[:, None] + lin(255, 176, 104) * (.95 * np.exp(-z / 11) + .09 * np.exp(-z / 45))[:, None]
        cloud = perlin(az * 7 + seed % 97 + nx * 3, z / 34, 41) * .9 + perlin(az * 19, z / 11 + seed % 31, 42) * .4
        pane = pane * (.62 + 1.5 * key + np.clip(cloud, -.5, .9) * glass)[:, None] + lin(140, 190, 205) * (glass * key * (.08 + .30 * smooth(20, 240, z)))[:, None]
        slab = np.where(condo, 1.25 * bar(fz, 0, .12, pz) + .55 * (1 - bar(fz, 0, .12, pz)), 1.0)
        skin = alb * amb * slab[:, None]
        rail = condo * bar(fz, .12, .40, pz); inside = inside * (1 - .45 * rail)[:, None]; pane = pane * (1 + .5 * rail)[:, None]
        c = skin * (1 - win)[:, None] + (pane + inside * (1 - fres * .6)[:, None]) * win[:, None]
        # light spilling from rooms onto the balcony slabs
        c += condo[:, None] * inside * (.16 * (1 - win))[:, None]
        g = kind == GLOW; c = np.where(g[:, None], emit, c)
        fl_ = kind == FLOOD; rise = np.clip((z - zb) / zh, 0, 1); fins = .55 + .45 * bar(fu, .2, .8, pu)
        c = np.where(fl_[:, None], alb * amb + emit * (fins * (.10 + .9 * np.exp(-rise * 3.6)))[:, None], c)
        c = np.where((kind == PLAIN)[:, None], alb * amb, c)
        # air: thicker low down and far off, takes the colour of the sky behind
        fog = 1 - np.exp(-np.maximum(d - 800, 0) / 3000 * (.45 + .95 * np.exp(-z / 80)))
        near = np.exp(-((vx - SUN) / .22) ** 2)[:, None]; hz = lin(44, 82, 124) * (1 - near) + lin(96, 140, 158) * near; hz = hz * .75 + dome(vx, np.maximum(el, .05)) * .12
        c = c * (1 - fog)[:, None] + hz * fog[:, None]
        out[yy, xx] = c
        return out
    col = rows(light, hh, 64); cov = (wid >= 0).astype(f32)
    if k > 1:
        col = col.reshape(rows_n, k, W, k, 3).mean((1, 3)); cov = cov.reshape(rows_n, k, W, k).mean((1, 3)); depth = depth[::k, ::k]
    return col, cov, depth


# ---------------------------------------------------------------- palms (3D fronds, flattened)
def palm_shapes(size, fronds, pairs, seed):
    """polygons (points, depth 0..1, side) for a crown at the origin, y down"""
    r = random.Random(seed); out = []
    for i in range(fronds):
        phi = 6.2832 * (i * .381966) + r.uniform(-.25, .25); age = i / fronds        # young ones stand, old ones hang
        lift = 1.32 - 1.50 * age + r.uniform(-.14, .14); L = size * r.uniform(.86, 1.08) * (.78 + .3 * np.sin(np.pi * min(1, age + .25))); bend = r.uniform(.95, 1.45) + .30 * (1 - age)
        cph, sph = np.cos(phi), np.sin(phi); n = pairs; pr = pz = 0.; P = []
        for j in range(n + 1):
            t = j / n; a = lift - bend * t ** 1.45; P.append((pr, pz, a)); pr += np.cos(a) * L / n; pz += np.sin(a) * L / n
        pt = lambda rr, zz, side: (rr * cph - side * sph, -(zz + (rr * sph + side * cph) * .10))
        dep = .5 + .5 * sph
        twist = r.uniform(-.35, .35); poly = []
        for j in range(n):
            w = size * .011 * (1 - j / n) + size * .0022; a_, b_ = pt(P[j][0], P[j][1], 0), pt(P[j + 1][0], P[j + 1][1], 0)
            dx, dy = b_[0] - a_[0], b_[1] - a_[1]; q = np.hypot(dx, dy) or 1; nx_, ny_ = -dy / q * w, dx / q * w
            poly.append(([(a_[0] + nx_, a_[1] + ny_), (b_[0] + nx_ * .9, b_[1] + ny_ * .9), (b_[0] - nx_ * .9, b_[1] - ny_ * .9), (a_[0] - nx_, a_[1] - ny_)], dep, 0))
            t = j / n
            if t < .10: continue
            leaf = L * .30 * (np.sin(np.pi * min(1, .16 + t * .80)) ** .75) * r.uniform(.84, 1.1)
            for s in (-1, 1):
                if r.random() < .035: continue
                a = P[j][2]; fwd = .42 + .55 * t; out_ = .80 - .35 * t; sag = .16 + .34 * r.random() + .22 * age
                e1 = (P[j][0] + (np.cos(a) * fwd) * leaf * .55, P[j][1] + (np.sin(a) * fwd + .10 + s * twist * .3) * leaf * .55, s * out_ * leaf * .55)
                e2 = (P[j][0] + (np.cos(a) * fwd) * leaf * .92, P[j][1] + (np.sin(a) * fwd - sag + s * twist * .3) * leaf * .95, s * out_ * leaf * .86)
                p0, p1, p2 = pt(P[j][0], P[j][1], 0), pt(*e1), pt(*e2); w = size * .0052
                dx, dy = p1[0] - p0[0], p1[1] - p0[1]; q = np.hypot(dx, dy) or 1; nx_, ny_ = -dy / q * w, dx / q * w
                poly.append(([(p0[0] - nx_ * .5, p0[1] - ny_ * .5), (p1[0] - nx_, p1[1] - ny_), p2, (p1[0] + nx_, p1[1] + ny_), (p0[0] + nx_ * .5, p0[1] + ny_ * .5)], dep, s))
        out.append((dep, poly))
    return [p for _, poly in sorted(out, key=lambda q: -q[0]) for p in poly]

def small_palm(seed):
    """a street palm lit from its foot, as light plus cover"""
    n = 260; im = Image.new('RGBA', (n, n), (0, 0, 0, 0)); d = ImageDraw.Draw(im); r = random.Random(seed); lean = r.uniform(-14, 14); cx, cy = n / 2 + lean, 84
    for i in range(60):
        t = i / 60; x = n / 2 + lean * t * t; y = n - (n - cy) * t; g = np.exp(-t * 2.2)
        d.ellipse([x - 4.5, y - 4, x + 4.5, y + 4], fill=(int(26 + 120 * g), int(28 + 84 * g), int(30 + 42 * g), 255))
    for p, dep, s in palm_shapes(82, 17, 20, seed):
        v = r.uniform(.5, 1.0) * (1.15 - .5 * dep); d.polygon([(cx + x, cy + y) for x, y in p], fill=(int(46 * v), int(78 * v), int(44 * v), 255))
    return im
STREET = [small_palm(40 + i) for i in range(6)]


# ---------------------------------------------------------------- the waterfront: wall, trees, lamps, bridge, boats
def front(col, cov, cam, depth):
    """adds the shore to a view (picture-size light); cam < 0 for the reflected one"""
    k = 2; r = random.Random(3); n = 860
    im = Image.new('RGBA', (W * k, n * k), (0, 0, 0, 0)); d = ImageDraw.Draw(im); glow = np.zeros((n, W, 3), f32)
    Y = lambda z, D: HZ - F * (z - cam) / D
    def lamp(x, y, c, p, soft=.75):
        xi, yi = int(x), int(y)
        for a in range(-2, 3):
            for b in range(-2, 3):
                if 0 <= yi + b < n and 0 <= xi + a < W: glow[yi + b, xi + a] += lin(*c) * p * np.exp(-((xi + a + .5 - x) ** 2 + (yi + b + .5 - y) ** 2) / (2 * soft ** 2))
    haze = lambda D: 1 - np.exp(-max(D - 650, 0) / 2300)
    def shade(c, D, x):
        f = haze(D) * .8; s = (52, 84, 112); return tuple(int(c[i] * (1 - f) + s[i] * f) for i in range(3)) + (255,)
    # dark planting behind the sea wall
    x = -10.
    while x < W + 10:
        D = float(shore_d(x)) + 12; s = F / D; rad = r.uniform(1.6, 3.6) * s; zc = r.uniform(2.4, 4.6)
        for _ in range(16):
            a, b, q = r.gauss(0, .5) * rad * 1.3, r.uniform(-.75, .6) * rad, rad * r.uniform(.12, .34); g = r.uniform(.5, 1.0) + max(0, -b / rad) * .7
            y0 = min(Y(zc, D) + b, Y(1.5, D) - q); d.ellipse([(x + a - q) * k, (y0 - q) * k, (x + a + q) * k, (y0 + q * .8) * k], fill=shade((13 * g, 24 * g, 28 * g), D, x))
        x += rad * r.uniform(.5, 1.5)
    # the sea wall
    xs = list(range(-8, W + 16, 8)); dd = [float(shore_d(v)) for v in xs]
    d.polygon([(v * k, Y(2.6, q) * k) for v, q in zip(xs, dd)] + [(v * k, Y(-.4 if cam > 0 else 0, q) * k) for v, q in zip(xs[::-1], dd[::-1])], fill=(17, 26, 40, 255))
    # street palms and lamps
    x = 620.
    while x < W + 30:
        D = float(shore_d(x)) + r.uniform(2, 14); hgt = r.uniform(8, 19) * F / D * 1.25
        if r.random() < .82 and hgt > 9:
            sp = STREET[r.randrange(6)]; q = max(6, int(hgt * k)); t = sp.resize((q, q), Image.LANCZOS)
            f = haze(D) * .55; a = np.asarray(t, f32).copy(); a[..., :3] = a[..., :3] * (1 - f) + np.array((60, 92, 118)) * f; t = Image.fromarray(a.astype(np.uint8))
            im.alpha_composite(t, (max(0, int(x * k - q / 2)), max(0, int(Y(2.2, D) * k - q)))) if 0 < x * k - q / 2 < W * k - q else None
        x += (r.uniform(3, 8) if r.random() < .6 else r.uniform(16, 46)) * F / D
    x = 330.
    while x < W:
        D = float(shore_d(x)); lamp(x, Y(7.0, D), r.choice([(255, 196, 120)] * 5 + [(210, 240, 255)]), 3.4 * min(1.3, 1500 / D), .8); x += 21 * F / D * r.uniform(.8, 1.2)
    # far low shore on the left: scattered house lights
    for _ in range(170):
        x = r.uniform(0, 1000); D = float(shore_d(x)); lamp(x, Y(r.uniform(3, 14), D), r.choice([(255, 190, 110), (255, 214, 160), (190, 225, 255)]), r.uniform(.05, .55), .6)
    # the causeway: a long low deck that lifts over the ship channel
    def deck(x): return 7 + 21 * np.exp(-((x - 640) / 170) ** 2)
    BD = lambda x: float(np.interp(x, [-50, 1010], [1500, 2050]))
    xs = np.arange(-20, 1012, 4)
    tc = shade((20, 28, 40), 1500, 0)
    for x in np.arange(-20, 1005, 27):
        D = BD(x); w = 1.5 * F / D
        for o in (-1.4, 1.4): d.rectangle([(x + o * w - w * .42) * k, Y(deck(x), D) * k, (x + o * w + w * .42) * k, Y(0, D) * k], fill=tc)
        d.rectangle([(x - w * 2.3) * k, Y(deck(x) - .8, D) * k, (x + w * 2.3) * k, Y(deck(x) - 2.8, D) * k], fill=tc)
    d.polygon([(v * k, Y(deck(v) + 1.6, BD(v)) * k) for v in xs] + [(v * k, Y(deck(v) - 1.3, BD(v)) * k) for v in xs[::-1]], fill=shade((30, 40, 54), 1500, 0))
    for j, x in enumerate(np.arange(4, 1005, 27 * .98)):
        D = BD(x); d.line([(x * k, Y(deck(x), D) * k), (x * k, Y(deck(x) + 9, D) * k)], fill=tc, width=1); lamp(x, Y(deck(x) + 9.4, D), (255, 200, 128), 1.35, .72)
    for _ in range(64):
        x = r.uniform(0, 1000); D = BD(x); lamp(x, Y(deck(x) + 2.4, D), *((( 255, 236, 205), r.uniform(.2, 1.0)) if r.random() < .55 else ((255, 40, 26), r.uniform(.2, .8))), .55)
    # boats at their moorings
    def yacht(x, D, L, flip):
        s = F / D; e = -1 if flip else 1; P = lambda a, z: ((x + e * a * L * s) * k, Y(z * L, D) * k)
        d.polygon([P(-.5, 0), P(-.52, .085), P(-.1, .10), P(.5, .155), P(.40, 0)], fill=(52, 66, 90, 255)); d.polygon([P(-.5, 0), P(-.51, .04), P(.44, .06), P(.40, 0)], fill=(26, 36, 54, 255))
        d.polygon([P(-.40, .09), P(-.38, .165), P(.08, .165), P(.24, .115)], fill=(70, 84, 108, 255)); d.polygon([P(-.34, .165), P(-.30, .225), P(-.03, .225), P(.07, .165)], fill=(58, 72, 96, 255))
        d.polygon([P(-.36, .112), P(-.35, .148), P(.06, .148), P(.15, .118)], fill=(206, 150, 88, 255)); d.polygon([P(-.29, .18), P(-.27, .212), P(-.05, .212), P(.01, .18)], fill=(120, 96, 76, 255))
        d.line([P(-.16, .225), P(-.18, .33)], fill=(110, 124, 144, 255), width=2); xx, yy = P(-.18, .335); lamp(xx / k, yy / k, (255, 250, 235), 1.6, .7)
    def sail(x, D, L):
        s = F / D; P = lambda a, z: ((x + a * L * s) * k, Y(z * L, D) * k)
        d.polygon([P(-.5, .02), P(-.48, .10), P(.5, .13), P(.38, 0), P(-.42, 0)], fill=(74, 88, 110, 255)); d.polygon([P(-.25, .1), P(-.2, .15), P(.1, .15), P(.18, .115)], fill=(98, 112, 132, 255))
        d.line([P(.02, .1), P(.02, 1.35)], fill=(104, 122, 146, 255), width=2)
        for a in (-.47, .48): d.line([P(.02, 1.33), P(a, .11)], fill=(62, 80, 106, 190), width=1)
        d.line([P(.02, .24), P(-.40, .22)], fill=(104, 122, 146, 255), width=3); xx, yy = P(.02, 1.37); lamp(xx / k, yy / k, (255, 244, 220), 1.0, .6)
    for x, D, L in [(1296, 1010, 13), (1330, 980, 11), (1372, 1000, 14), (1408, 960, 12), (1700, 800, 13), (1744, 790, 11), (1782, 800, 14)]: sail(x, D, L)
    yacht(1548, 700, 21, True); yacht(1866, 720, 17, False); yacht(1150, 1050, 20, False)

    a = np.asarray(im, f32).reshape(n, k, W, k, 4).mean((1, 3)); al = a[..., 3:] / 255
    c = np.asarray(im.resize((W, n), Image.BOX), f32)[..., :3] / 255; c = c ** 2.2
    col = col * (1 - al) + c * al * 1.0 + glow; cov = 1 - (1 - cov) * (1 - al[..., 0])
    for X, D, z, cc, p in points:       # aircraft lamps
        x, y = CX + F * X / D, HZ - F * (z - cam) / D
        if 0 < x < W and 0 < y < depth.shape[0] and depth[max(0, int(y) - 1):int(y) + 2, max(0, int(x) - 1):int(x) + 2].min() > D - 9: xi, yi = int(x), int(y); col[max(0, yi - 1):yi + 2, max(0, xi - 1):xi + 2] += lin(*cc) * p * .55 * np.exp(-max(D - 900, 0) / 2500)
    return col, np.maximum(cov, np.clip(glow.max(-1), 0, 1) * 0)

N = 860
sky = rows(sky_rows, N); print('sky', time.time() - T0)
city, cov, dep = draw_city(CAM, 3, N); city, cov = front(city, cov, CAM, dep); print('city', time.time() - T0)
mir, mcov, dep = draw_city(-CAM, 1, HZ);
pad = np.zeros((N - HZ, W, 3), f32); mir, mcov = front(np.concatenate([mir, pad]), np.concatenate([mcov, pad[..., 0]]), -CAM, dep); print('mirror', time.time() - T0)

def lit_air(c, cv):
    """glow the city throws into the damp air above it"""
    g = blur(c * cv[..., None] if c.ndim == 3 else c, 60, 46); return g
view = sky * (1 - cov[..., None]) + city; view += lit_air(city, cov) * (.20 + .12 * np.exp(-np.abs(np.arange(N) - 770) / 50.))[:, None, None].astype(f32)
under = sky * (1 - mcov[..., None]) + mir * 1.35 + np.maximum(mir - .25, 0) * 2.6; under = under[:HZ]


# ---------------------------------------------------------------- water
wave = []
for i in range(64):
    lam = .42 * 1.085 ** i * random.uniform(.93, 1.07); a = random.gauss(.35, .62)
    wave.append((6.2832 / lam * np.sin(a), 6.2832 / lam * np.cos(a), random.uniform(0, 6.28), .0050 * (lam ** .10) * (1 if lam < 6 else .8 if lam < 14 else .22)))
SIG = [0, 5, 14, 32, 70, 140]
stack = np.stack([blur(under, .3 + s * .035, s) if s else under for s in SIG]); print('stack', time.time() - T0)

def water_rows(a, b, k=2):
    y, x = np.mgrid[a:b, 0:W * k].astype(f32); y = HZ + (y + .5) / k; x = (x + .5) / k
    e = (y - HZ) / F; D = CAM / e; X = (x - CX) / F * D; foot = D * D / (CAM * F * k); fx = D / (F * k)
    gust = .80 + .45 * perlin(X * .012 + 3, D * .010, 61) + .30 * perlin(X * .05, D * .035, 62); gust = np.clip(gust, .45, 1.4)
    sz = np.zeros_like(x); sx = np.zeros_like(x); lost = np.zeros_like(x)
    for kx, kz, ph, s in wave:
        keep = np.exp(-.5 * ((kz * foot * .55) ** 2 + (kx * fx * .55) ** 2)); q = np.cos(kx * X + kz * D + ph) * s * keep; kk = np.hypot(kx, kz)
        sz += q * (kz / kk); sx += q * (kx / kk); lost += (1 - keep * keep) * s * s * .5
    sz *= gust * 1.5; sx *= gust * 1.5; rough = np.sqrt(lost) * gust * 1.5
    up = np.abs(e + 2 * sz + rough * .5); sig = 2 * rough * F * .5 + 1.0
    px = np.clip(x + 2 * sx * (e + np.abs(sz)) * F * 1.4 - .5, 0, W - 1.01); py = np.clip(HZ - 1 - up * F, 0, HZ - 1.01)
    lv = np.interp(sig, SIG, range(len(SIG))).astype(f32); l0 = np.minimum(lv.astype(int), len(SIG) - 2); lf = (lv - l0)[..., None]
    ix, iy = px.astype(int), py.astype(int); ax, ay = (px - ix)[..., None], (py - iy)[..., None]
    def tap(l): return (stack[l, iy, ix] * (1 - ax) + stack[l, iy, ix + 1] * ax) * (1 - ay) + (stack[l, iy + 1, ix] * (1 - ax) + stack[l, iy + 1, ix + 1] * ax) * ay
    r = tap(l0) * (1 - lf) + tap(l0 + 1) * lf
    ang = np.clip(e + sz * 1.0, .004, 1); fr = .02 + .98 * (1 - np.sin(np.minimum(ang, 1.5))) ** 5
    body = lin(5, 17, 32) * (1 + 1.2 * np.clip(sz * 14, -.6, 1.2))[..., None]
    c = r * (fr * .90)[..., None] + body * (1 - fr)[..., None]
    n = (b - a) // k
    return c.reshape(n, k, W, k, 3).mean((1, 3)).astype(f32)
water = rows(water_rows, (H - HZ) * 2, 32); print('water', time.time() - T0)

pic = np.zeros((H, W, 3), f32); pic[:N] = view; line = HZ + CAM * F / shore_d(np.arange(W, dtype=f32))
yy, xx = np.mgrid[0:H, 0:W].astype(f32)
wet = pic.copy(); wet[HZ:] = water; m = np.clip(yy - line + .5, 0, 1); m[N:] = 1
cv = np.zeros((H, W), f32); cv[:N] = cov; m = m * (1 - cv)          # boats and piers stand in front of the water
m[HZ + 1:] = np.maximum(m[HZ + 1:], (1 - cv[HZ + 1:]))
base = wet * m[..., None]; keep = pic * (1 - m[..., None])
pic = base + np.where((yy < HZ + 1)[..., None], keep, np.concatenate([city, np.zeros((H - N, W, 3), f32)]) * 1.0 * (yy >= HZ + 1)[..., None])


# ---------------------------------------------------------------- bloom, then the near palms, then the grade
hot = np.maximum(pic - .32, 0)
for s, w in [(2.2, .30), (7, .22), (22, .16), (70, .12)]: pic += blur(hot, s) * w

k = 3; X0 = 1380; lay = Image.new('RGBA', ((W - X0) * k, H * k), (0, 0, 0, 0)); d = ImageDraw.Draw(lay); r = random.Random(8)
def near_palm(foot, bend, top, w0, w1, size, seed, fronds=19):
    P = lambda x, y: ((x - X0) * k, y * k); n = 150; pts = []
    for i in range(n + 1):
        t = i / n; pts.append([(1 - t) ** 2 * foot[j] + 2 * t * (1 - t) * bend[j] + t * t * top[j] for j in (0, 1)])
    for i in range(n):
        t = i / n; w = (w0 + (w1 - w0) * t ** .7) / 2 * (1.0 + .07 * ((i % 4) == 0)); x, y = pts[i]; x2, y2 = pts[i + 1]
        for q in range(14):       # across the trunk: dark core, city light on the left edge
            a, b = -1 + q / 7, -1 + (q + 1) / 7; e = max(0, -a - .45) ** 1.5; ring = .75 + .35 * ((i % 4) != 0)
            d.polygon([P(x + a * w, y), P(x + b * w, y), P(x2 + b * w, y2 - 1), P(x2 + a * w, y2 - 1)], fill=(int(5 + 62 * e * ring), int(8 + 72 * e * ring), int(15 + 82 * e * ring), 255))
    cx, cy = top
    for p, dep, s in palm_shapes(size, fronds, 74, seed):
        v = r.uniform(.45, 1.1) * (.5 + .9 * dep); lf = 1.35 if s < 0 else .8
        d.polygon([P(cx + x, cy + y) for x, y in p], fill=(int(5 + 6 * v * lf), int(9 + 15 * v * lf), int(16 + 18 * v * lf), 255))
    for a, b, q in [(-13, 12, 11), (7, 15, 12), (-2, 25, 11), (17, 6, 10), (-20, 1, 9)]:
        q *= size / 330; a *= size / 330; b *= size / 330; d.ellipse([*P(cx + a - q, cy + b - q), *P(cx + a + q, cy + b + q)], fill=(8, 13, 21, 255))
near_palm((2262, 1430), (2196, 900), (2112, 330), 50, 25, 360, 3)
near_palm((2090, 1430), (2130, 1050), (2216, 700), 34, 19, 235, 12, 17)
# the bank: layered blades and low fronds
for i in range(3200):
    x = X0 + 330 + (W + 20 - X0 - 330) * r.random() ** .8; t = (x - X0 - 330) / (W - X0 - 330); y0 = 1408 - 118 * smooth(0, 1, np.float64(t)) + r.uniform(0, 80); L = r.uniform(14, 62) * (.5 + .7 * t); a = r.gauss(0, .42)
    p = lambda x_, y_: ((x_ - X0) * k, y_ * k); tx, ty = x + np.sin(a) * L, y0 - np.cos(a) * L; w = r.uniform(1.0, 2.4); v = r.uniform(.4, 1.2)
    d.polygon([p(x - w, y0), p((x + tx) / 2 - w * .8, (y0 + ty) / 2 - 2), p(tx + np.sin(a) * 6, ty + abs(a) * 9), p((x + tx) / 2 + w * .8, (y0 + ty) / 2), p(x + w, y0)], fill=(int(5 * v + 2), int(11 * v + 2), int(15 * v + 5), 255))
d.polygon([((x - X0) * k, (1412 - 112 * float(smooth(0, 1, (x - X0 - 330) / (W - X0 - 330)))) * k) for x in range(X0 + 330, W + 20, 10)] + [((W + 10 - X0) * k, H * k), ((X0 + 330 - X0) * k, H * k)], fill=(4, 8, 14, 255))
a = np.asarray(lay, f32).reshape(H, k, W - X0, k, 4); al = a[..., 3:] / 255; c = ((a[..., :3] / 255) ** 2.2 * al).mean((1, 3)); al = al.mean((1, 3))
pic[:, X0:] = pic[:, X0:] * (1 - al) + c
print('palms', time.time() - T0)

# the edges held down a little; the top more, for the window buttons
pic *= (1 - .30 * smooth(150, 0, yy))[..., None]
pic *= (1 - .42 * smooth(.62, 1.25, np.hypot((xx - 1325) / 1300, (yy - 640) / 900)))[..., None]
pic = np.maximum(pic, 0) * 1.08
lum = pic @ np.array((.2126, .7152, .0722), f32)
over_ = smooth(.7, 3.0, lum)[..., None]; pic = pic * (1 - over_ * .45) + lum[..., None] * over_ * .45      # very bright light goes pale
s = .55; pic = np.where(pic < s, pic, s + (1 - s) * (1 - np.exp(-(pic - s) / (1 - s))))
o = np.where(pic <= .0031308, pic * 12.92, 1.055 * np.maximum(pic, 1e-6) ** (1 / 2.4) - .055)
o = o + (lin(10, 13, 18) * 6 * .06) * (1 - o)
o = o + (o * o * (3 - 2 * o) - o) * .22
grain = blur(rng.normal(0, 1, (H, W)).astype(f32), .6); o = o * 255 + (grain * 1.0)[..., None] + (rng.random((H, W, 3)).astype(f32) - .5)
shown = Image.fromarray(np.clip(o, 0, 255).astype(np.uint8)).crop(SHOWN)
# closer to the city: the right part, the horizon a little below the middle
w_, h_ = shown.size; cw, ch = int(w_ * .80), int(h_ * .80)
y0 = max(0, min(h_ - ch, int(HZ - SHOWN[1] - ch * .66)))
shown.crop((w_ - cw, y0, w_, y0 + ch)).resize((w_, h_), Image.LANCZOS).save(OUT, quality=93, subsampling=0)
print('done', time.time() - T0)
