"""Gera as texturas e o icone do Intacto (so biblioteca padrao). Uso: python tools/texturas.py"""
import math, pathlib, random, struct, zlib
OUT = pathlib.Path(__file__).resolve().parent.parent / 'app' / 'assets'

def png(w, h, rows, alpha=False):
    c = lambda t, d: struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t + d))
    raw = b''.join(b'\1' + sub(r, 4 if alpha else 3) for r in rows)
    return b'\x89PNG\r\n\x1a\n' + c(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 6 if alpha else 2, 0, 0, 0)) + c(b'IDAT', zlib.compress(raw, 9)) + c(b'IEND', b'')

def sub(r, n):
    return bytes((r[i] - (r[i - n] if i >= n else 0)) & 255 for i in range(len(r)))

def field(w, h, sx, sy, seed):
    """Ruido suave: grade aleatoria interpolada."""
    rnd = random.Random(seed); gw, gh = int(w / sx) + 2, int(h / sy) + 2
    g = [[rnd.random() for _ in range(gw)] for _ in range(gh)]
    s = lambda t: t * t * (3 - 2 * t)
    xs = [(int(x / sx), s(x / sx % 1)) for x in range(w)]
    out = []
    for y in range(h):
        gy, fy = int(y / sy), s(y / sy % 1); a, b = g[gy], g[gy + 1]
        out.append([(a[i] * (1 - f) + a[i + 1] * f) * (1 - fy) + (b[i] * (1 - f) + b[i + 1] * f) * fy for i, f in xs])
    return out

def fbm(w, h, octs, seed):
    fs = [(field(w, h, sx, sy, seed + i), a) for i, (sx, sy, a) in enumerate(octs)]
    t = sum(a for _, a in fs)
    return [[sum(f[y][x] * a for f, a in fs) / t for x in range(w)] for y in range(h)]

def ramp(stops, v):
    v = min(max(v, 0), 1)
    for (p, a), (q, b) in zip(stops, stops[1:]):
        if v <= q:
            k = (v - p) / (q - p)
            return tuple(a[i] + (b[i] - a[i]) * k for i in range(3))
    return stops[-1][1]

RUST = [(0, (92, 34, 14)), (.35, (150, 54, 20)), (.55, (194, 73, 28)), (.75, (206, 92, 38)), (1, (226, 132, 66))]
PATINA = [(0, (22, 74, 68)), (.4, (38, 116, 103)), (.6, (58, 150, 132)), (.8, (88, 178, 158)), (1, (150, 214, 194))]
STEEL = [(0, (24, 28, 31)), (.5, (38, 44, 48)), (1, (62, 70, 75))]

def q(c, n=4):
    return bytes(min(255, int(round(v / n) * n)) for v in c)

def strip(name, colors, seed):
    w, h = 1920, 36
    f = fbm(w, h, [(90, 30, 1), (28, 14, .7), (8, 6, .45), (2, 2, .3)], seed)
    (OUT / name).write_bytes(png(w, h, [b''.join(q(ramp(colors, (v - .5) * 1.7 + .52)) for v in r) for r in f]))

def plate():
    """Chapa: aco em cima, ferrugem tomando conta, patina embaixo."""
    w, h = 460, 860
    big = fbm(w, h, [(150, 170, 1), (60, 70, .6), (22, 26, .35), (7, 8, .16)], 11)
    fine = fbm(w, h, [(40, 40, .5), (10, 12, .5), (3, 3, .4), (1.5, 1.5, .3)], 40)
    drip = fbm(w, h, [(5, 220, 1), (14, 160, .8)], 70)
    rows = []
    for y in range(h):
        r = bytearray(); t = y / h
        for x in range(w):
            n = big[y][x] + (drip[y][x] - .5) * .28
            tex = (fine[y][x] - .5) * 1.5 + .5
            a = min(max((t * 1.5 + (n - .5) * 1.9 - .30) / .10, 0), 1)
            b = min(max((t * 1.5 + (n - .5) * 1.7 - 1.02) / .09, 0), 1)
            s, o, p = ramp(STEEL, tex), ramp(RUST, tex * .8 + n * .25), ramp(PATINA, tex * .85 + .08)
            c = [s[i] * (1 - a) + o[i] * a for i in range(3)]
            edge = 1 - .35 * (4 * a * (1 - a)) - .3 * (4 * b * (1 - b))
            c = [(c[i] * (1 - b) + p[i] * b) * edge for i in range(3)]
            r += q(c, 6)
        rows.append(bytes(r))
    (OUT / 'chapa.png').write_bytes(png(w, h, rows))

def icon():
    """Disco com tres blocos: aco, ferrugem, patina."""
    def draw(n):
        rows, k = [], 4
        def inside(x, y, x0, y0, x1, y1, r):
            dx, dy = max(x0 + r - x, x - x1 + r, 0), max(y0 + r - y, y - y1 + r, 0)
            return x0 <= x <= x1 and y0 <= y <= y1 and dx * dx + dy * dy <= r * r
        for y in range(n):
            r = bytearray()
            for x in range(n):
                acc = [0, 0, 0, 0]
                for i in range(k * k):
                    u, v = (x + (i % k + .5) / k) / n, (y + (i // k + .5) / k) / n
                    if not inside(u, v, .03, .03, .97, .97, .2): continue
                    c = (33, 38, 42)
                    for x0, x1, col in ((.16, .335, (112, 124, 131)), (.385, .585, (203, 82, 34)), (.635, .84, (74, 170, 149))):
                        if inside(u, v, x0, .2, x1, .8, .035): c = col
                    for j in range(3): acc[j] += c[j]
                    acc[3] += 1
                m = acc[3] or 1
                r += bytes((acc[0] // m, acc[1] // m, acc[2] // m, acc[3] * 255 // (k * k)))
            rows.append(bytes(r))
        return png(n, n, rows, True)
    ims = [(n, draw(n)) for n in (16, 24, 32, 48, 256)]
    off, head, body = 6 + 16 * len(ims), struct.pack('<HHH', 0, 1, len(ims)), b''
    for n, d in ims:
        head += struct.pack('<BBBBHHII', n % 256, n % 256, 0, 0, 1, 32, len(d), off + len(body)); body += d
    (OUT / 'intacto.ico').write_bytes(head + body)
    (OUT / 'intacto.png').write_bytes(ims[-1][1])

strip('ferrugem.png', RUST, 3); strip('patina.png', PATINA, 9); plate(); icon()
