"""Drei handgebaute 8-Spieler-Karten (512 x 512) mit Spiegel-/Drehsymmetrie (D4).

Aufruf (aus server/): python3 tools/karten_8_spieler.py maps
Braucht numpy und scipy. Danach: cargo test acht_spieler_karten grundrisse_sind_dicht_auf_acht

Alles wird in "gefalteten" Koordinaten berechnet: (a, b) = (|dx|, |dy|) um die
Kartenmitte, mit b <= a. Damit ist jede Karte exakt achtfach symmetrisch:
jeder Spieler hat einen 45°-Keil, der dem aller anderen gleicht.
"""
import math, sys
import numpy as np
from scipy import ndimage

N = 512
C = (N - 1) / 2.0
WATER = -1

ys, xs = np.mgrid[0:N, 0:N].astype(np.float64)
DX, DY = xs - C, ys - C
A0, B0 = np.abs(DX), np.abs(DY)
FA = np.maximum(A0, B0)  # gefaltet: a >= b
FB = np.minimum(A0, B0)
R = np.hypot(FA, FB)
TH = np.degrees(np.arctan2(FB, FA))  # 0..45


def hash2(ix, iy, seed):
    h = (ix * 374761393 + iy * 668265263 + seed * 2147483647) & 0xFFFFFFFF
    h = ((h ^ (h >> 13)) * 1274126177) & 0xFFFFFFFF
    h = h ^ (h >> 16)
    return (h & 0xFFFF) / 65535.0


def vnoise(x, y, scale, seed):
    x, y = x / scale, y / scale
    ix, iy = np.floor(x).astype(np.int64), np.floor(y).astype(np.int64)
    fx, fy = x - ix, y - iy
    sx, sy = fx * fx * (3 - 2 * fx), fy * fy * (3 - 2 * fy)
    v00, v10 = hash2(ix, iy, seed), hash2(ix + 1, iy, seed)
    v01, v11 = hash2(ix, iy + 1, seed), hash2(ix + 1, iy + 1, seed)
    return (v00 * (1 - sx) + v10 * sx) * (1 - sy) + (v01 * (1 - sx) + v11 * sx) * sy


def fbm(scale, seed, octaves=4):
    tot, amp, norm = 0.0, 1.0, 0.0
    for o in range(octaves):
        tot = tot + amp * vnoise(FA, FB, scale / 2 ** o, seed + o * 101)
        norm += amp
        amp *= 0.5
    return tot / norm


def smooth(a, b, x):
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


def ops8(x, y):
    m = N - 1
    return [(x, y), (m - x, y), (x, m - y), (m - x, m - y), (y, x), (m - y, x), (y, m - x), (m - y, m - x)]


def sym8(x, y):
    """Die (bis zu) acht verschiedenen Bilder eines Feldes (x, y) unter der Symmetrie."""
    pts = ops8(x, y)
    out = []
    for p in pts:
        if p not in out:
            out.append(p)
    return out


def polar(r, deg):
    """Feld im kanonischen Keil (Winkel 0..45° von der x-Achse, nach unten/rechts)."""
    t = math.radians(deg)
    return (int(round(C + r * math.cos(t))), int(round(C + r * math.sin(t))))


def spawns_at(r, deg=22.5):
    x, y = polar(r, deg)
    # Reihenfolge: im Kreis herum.
    pts = sym8(x, y)
    pts.sort(key=lambda p: math.atan2(p[1] - C, p[0] - C))
    return pts


def fdist(px, py):
    """Abstand jedes Feldes (gefaltet) zum kanonischen Punkt."""
    pa, pb = abs(px - C), abs(py - C)
    pa, pb = max(pa, pb), min(pa, pb)
    return np.hypot(FA - pa, FB - pb)


class Map:
    def __init__(self, name, title, notes):
        self.name, self.title, self.notes = name, title, notes
        self.lv = np.full((N, N), 2.0)
        self.res = np.full((N, N), '.', dtype='<U1')
        self.spawns = []
        self.bridges = []
        self.keep_clear = np.zeros((N, N), bool)

    def blob(self, canon, r, ch, core=None, rough=0.25, seed=7, only_land=True):
        d = fdist(*canon)
        n = fbm(9, seed, 2)
        m = d < r * (1 - rough + 2 * rough * n)
        m &= ~self.keep_clear
        if only_land:
            m &= self.lv != WATER
        self.res[m] = ch
        if core:
            mc = (d < core[0]) & m
            self.res[mc] = core[1]
        return m

    def bridge(self, x, y, w, h):
        """Brücke (Wasserfelder) im kanonischen Bereich, wird achtfach gespiegelt."""
        rects = set()
        cells = [(x + i, y + j) for i in range(w) for j in range(h)]
        imgs = [ops8(cx, cy) for cx, cy in cells]
        for k in range(8):
            pts = [im[k] for im in imgs]
            x0, y0 = min(p[0] for p in pts), min(p[1] for p in pts)
            x1, y1 = max(p[0] for p in pts), max(p[1] for p in pts)
            rects.add((x0, y0, x1 - x0 + 1, y1 - y0 + 1))
        # Auf einer Diagonale fällt eine Brücke mit ihrem gespiegelten Bild zusammen
        # (waagerecht / senkrecht über dieselbe Stelle): dann nur die erste.
        def touch(a, b):
            return a[0] <= b[0] + b[2] and b[0] <= a[0] + a[2] and a[1] <= b[1] + b[3] and b[1] <= a[1] + a[3]
        for r in sorted(rects, key=lambda r: (r[2] < r[3], r)):
            if not any(touch(r, o) and (r[2] > 1) != (o[2] > 1) for o in self.bridges) and r not in self.bridges:
                self.bridges.append(r)

    def levels(self):
        lv = self.lv
        out = np.where(lv == WATER, WATER, np.clip(np.round(lv), 0, 9)).astype(int)
        return out

    def fix_pockets(self):
        """Begehbare Inseln, die man vom ersten Startfeld aus nicht erreicht, werden Wald.
        Kleine Inseln (bis 2 Felder) bleiben, sie zählen ohnehin nicht als Gebiet."""
        lv = self.levels()
        walk = (lv != WATER) & ~np.isin(self.res, ['W', 'S', 'E'])
        deck = np.zeros((N, N), bool)
        for x, y, w, h in self.bridges:
            deck[y:y + h, x:x + w] = True
        walk |= deck
        # 4er-Nachbarschaft mit höchstens einer Stufe Unterschied.
        sx, sy = self.spawns[0]
        seen = np.zeros((N, N), bool)
        stack = [(sx, sy)]
        seen[sy, sx] = True
        while stack:
            x, y = stack.pop()
            for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)):
                nx, ny = x + dx, y + dy
                if 0 <= nx < N and 0 <= ny < N and not seen[ny, nx] and walk[ny, nx] and (deck[ny, nx] or deck[y, x] or abs(lv[ny, nx] - lv[y, x]) <= 1):
                    seen[ny, nx] = True
                    stack.append((nx, ny))
        # Brückenenden: das Gebiet hinter einer Brücke ebenfalls fluten.
        return walk & ~seen & ~deck, seen

    def write(self, path):
        lv = self.levels()
        assert (self.res[lv == WATER] == '.').all()
        out = []
        out.append(f'# Karte "{self.title}" ({N} x {N}) für 8 Spieler, achtfach symmetrisch.')
        for n in self.notes:
            out.append('# ' + n)
        out.append('# Format siehe server/maps/zwei-burgen.txt. Erzeugt mit einem Skript (feste Formen, kein Zufall).')
        out.append('# Startfelder der Spieler (x y), in dieser Reihenfolge vergeben:')
        for x, y in self.spawns:
            out.append(f'spawn {x} {y}')
        for b in self.bridges:
            out.append('bridge %d %d %d %d' % b)
        out.append('[terrain]')
        for y in range(N):
            out.append(''.join('~' if v == WATER else str(v) for v in lv[y]))
        out.append('[resources]')
        for y in range(N):
            out.append(''.join(self.res[y]))
        open(path, 'w').write('\n'.join(out) + '\n')


def spawn_plateau(m, level, flat=16, blend=12):
    for sx, sy in m.spawns[:1]:
        d = fdist(sx, sy)
        t = smooth(flat, flat + blend, d)
        land = m.lv != WATER
        m.lv = np.where(land, level + (m.lv - level) * t, m.lv)
        m.keep_clear |= d < flat + 3


def home_resources(m, sp, seed, iron=1, stone=2, fields=2, woods=3, far=0):
    """Rohstoffe rund um den Startplatz, in Richtung vom Kartenrand weg verteilt.
    sp = Startfeld im kanonischen Keil (Winkel 22.5°)."""
    sx, sy = sp
    base = math.degrees(math.atan2(sy - C, sx - C))
    def at(dist, ang):
        t = math.radians(base + ang)
        return (sx + dist * math.cos(t), sy + dist * math.sin(t))
    # Winkel relativ zur Richtung Kartenmitte->Startfeld; 180 = zur Mitte hin.
    for k in range(stone):
        m.blob(at(27 + far, [130, 250, 30][k]), 4.2, 'S', seed=seed + k)
    for k in range(iron):
        m.blob(at(36 + far, [205, 85][k]), 3.6, 'E', seed=seed + 10 + k)
    for k in range(fields):
        a = [60, 300, 165][k]
        if k == 0:
            m.blob(at(25, a), 6.5, 'A', core=(3.5, 'F'), rough=0.15, seed=seed + 20)
        else:
            m.blob(at(27, a), 5.5, 'A', rough=0.15, seed=seed + 21 + k)
    for k in range(woods):
        a = [0, 100, 270, 180][k]
        m.blob(at(26 + 4 * (k % 2), a), 6.0, 'W', rough=0.35, seed=seed + 30 + k)


# ---------------------------------------------------------------------------
# 1. Seenkranz: großer See in der Mitte mit Erzinsel, vier Diagonalflüsse.

def seenkranz():
    m = Map('8-spieler-seenkranz-512', 'Seenkranz', [
        'Mitte: See mit einer Insel voller Eisen und Stein, über vier Landzungen mit je zwei Brücken erreichbar.',
        'Vier Flüsse auf den Diagonalen teilen die Karte in vier Viertel mit je zwei Startplätzen (gut für 2er-Teams).',
        'Über jeden Fluss: eine Furt und zwei Brücken.',
    ])
    m.spawns = spawns_at(178)
    hills = fbm(70, 11, 4)
    m.lv = 1.6 + 3.2 * hills + 1.2 * smooth(150, 240, R)
    # See und Insel
    lake_r = 78 + 6 * (fbm(14, 12, 2) - 0.5)
    lake = (R < lake_r) & (R > 27)
    tongue_land = (FB < 5.5) & (((R > 41) & (R < lake_r + 2)) | ((R >= 27) & (R < 33)))
    lake &= ~tongue_land
    m.lv = np.where(R < 34, 3 + 1.2 * smooth(22, 0, R), m.lv)  # Insel
    m.lv = np.where(tongue_land, 2, m.lv)
    shore = smooth(lake_r + 14, lake_r, R) * (R > 30)
    m.lv = np.where(~lake & (R >= 33), m.lv * (1 - shore) + 2 * shore, m.lv)
    # Flüsse auf den Diagonalen (gefaltet: Abstand zur Linie a = b)
    dd = (FA - FB) / math.sqrt(2)
    rw = 4.5 + 1.5 * fbm(20, 13, 2)
    river = (dd < rw) & (R > lake_r - 4)
    ford = (R > 128) & (R < 138)
    river &= ~ford
    near_river = smooth(rw + 12, rw, dd) * (R > lake_r - 10)
    m.lv = m.lv * (1 - near_river) + 1.5 * near_river
    m.lv = np.where(ford & (dd < rw + 3), 1.6, m.lv)
    m.lv = np.where(lake | river, WATER, m.lv)
    spawn_plateau(m, 3)
    m.lv = np.where(lake | river, WATER, m.lv)

    # Wald aus Rauschen
    forest = fbm(36, 14, 3)
    fmask = (forest > 0.6) & (m.lv != WATER) & (R > 90) & ~m.keep_clear
    m.res[fmask] = 'W'
    sp = polar(178, 22.5)
    home_resources(m, sp, 100)
    # Insel: reich an Eisen und Stein, frei um die Brückenköpfe
    m.blob(polar(14, 22.5), 6, 'E', seed=150)
    m.blob(polar(18, 0.5), 3.5, 'S', seed=151)
    m.blob(polar(20, 44.5), 4.5, 'S', seed=152)
    # Ufer zwischen den Paaren: etwas Stein und fruchtbares Land
    m.blob(polar(112, 22.5), 5, 'A', core=(3, 'F'), rough=0.1, seed=160)
    m.blob(polar(148, 36), 4, 'S', seed=161)
    m.blob(polar(232, 30), 3.5, 'E', seed=162)
    m.blob(polar(105, 5), 6.0, 'W', rough=0.3, seed=163)
    m.res[(m.lv == WATER)] = '.'

    # Brücken über die Lücke Landzunge <-> Insel (waagerecht auf der x-Achse).
    lv = m.levels()
    y = int(C) + 1  # 256
    row = lv[y]
    xs_w = [x for x in range(int(C) + 25, int(C) + 45) if row[x] == WATER]
    if xs_w:
        x0, x1 = min(xs_w), max(xs_w)
        m.bridge(x0, y, x1 - x0 + 1, 1)
        m.bridge(x0, y + 2, x1 - x0 + 1, 1)
    # Brücken über die Diagonalflüsse: senkrecht, bei Radius 95 und 205.
    for rad in (100, 205):
        cx = int(round(C + rad / math.sqrt(2)))
        for x in (cx, cx + 2):
            col = lv[:, x]
            ws = [yy for yy in range(x - 14, x + 15) if col[yy] == WATER]
            # zusammenhängendes Stück um die Diagonale
            ws = [yy for yy in ws if abs(yy - x) < 14]
            if ws:
                m.bridge(x, min(ws), 1, max(ws) - min(ws) + 1)
    return m


# ---------------------------------------------------------------------------
# 2. Hochland: jeder Spieler auf einer Hochebene mit Klippen, Erzberg in der Mitte.

def hochland():
    m = Map('8-spieler-hochland-512', 'Hochland', [
        'Jeder Startplatz liegt auf einer Hochebene (Stufe 5) mit Klippen ringsum und zwei Rampen.',
        'Mitte: ein Tafelberg (Stufe 8) mit viel Eisen, vier lange Aufgänge.',
        'In den Tälern: Wald, kleine Seen, Stein und Acker am Fuß der Hochebenen.',
    ])
    m.spawns = spawns_at(180)
    sp = polar(180, 22.5)
    valley = 1.3 + 1.6 * fbm(50, 21, 4)
    m.lv = valley.copy()
    # Hochebene je Spieler
    d = fdist(*sp)
    prad = 42 + 7 * (fbm(12, 22, 2) - 0.5)
    plateau = d < prad
    # Rampen: zur Mitte hin und zur Seite (Richtung Winkel 0°)
    base = math.atan2(sp[1] - C, sp[0] - C)
    # gefaltete Koordinaten des Startfeldes
    pa, pb = sp[0] - C, sp[1] - C
    rel_x, rel_y = FA - pa, FB - pb
    lvl = np.where(plateau, 5.0, m.lv)
    for dirdeg in (180, 112):  # 180 = zur Mitte, 112 = schräg Richtung Nachbar über die x-Achse
        t = base + math.radians(dirdeg)
        ux, uy = math.cos(t), math.sin(t)
        along = rel_x * ux + rel_y * uy
        across = np.abs(-rel_x * uy + rel_y * ux)
        start = prad - 2
        ramp_m = (across < 5) & (along > 20) & (along < 42 + 20)
        # Höhe fällt von 5 am Rand linear über 20 Felder auf Talhöhe
        h = 5 - 3.2 * np.clip((along - (start - 4)) / 22.0, 0, 1)
        lvl = np.where(ramp_m & (h > lvl), h, lvl)
        lvl = np.where(ramp_m & plateau, np.minimum(lvl, np.maximum(h, 5 - 0 * h)), lvl)
    m.lv = lvl
    # Tafelberg in der Mitte
    mr = 58 + 6 * (fbm(10, 23, 2) - 0.5)
    mesa = R < mr
    m.lv = np.where(mesa, 8.0, m.lv)
    # vier Aufgänge auf den Achsen (b klein): Stufe 8 -> 2 über 26 Felder
    up = (FB < 4.5) & (R >= mr - 2) & (R < mr + 30)
    h = 8 - 6.3 * np.clip((R - (mr - 2)) / 30.0, 0, 1)
    m.lv = np.where(up & (h > m.lv), h, m.lv)
    # Talboden um den Berg herum etwas tiefer, kleine Seen und Bäche
    lakes = (fbm(30, 24, 3) < 0.3) & (m.lv < 3.2) & ~plateau & (R > mr + 10) & (d > prad + 8) & ~up
    brook_d = np.abs(FB - FA * math.tan(math.radians(45))) / math.sqrt(2)  # Diagonale
    brook = (brook_d < 2.6 + 1.2 * fbm(15, 25, 2)) & (R > mr + 32) & (R < 330) & ~((R > 140) & (R < 150)) & ~((R > 250) & (R < 258))
    m.lv = np.where(lakes, WATER, m.lv)
    m.keep_clear |= d < 19

    # Ressourcen
    forest = fbm(28, 26, 3)
    fm = (forest > 0.55) & (m.lv != WATER) & (m.lv < 4.5) & ~m.keep_clear & ~up
    m.res[fm] = 'W'
    home_resources(m, sp, 200, iron=1, stone=2, fields=2, woods=2)
    # Stein am Fuß der Hochebene (außerhalb), Wald im Tal
    def at(dist, ang):
        t = base + math.radians(ang)
        return (sp[0] + dist * math.cos(t), sp[1] + dist * math.sin(t))
    m.blob(at(52, 30), 4.5, 'S', seed=210)
    m.blob(at(55, 250), 5, 'A', core=(2.5, 'F'), seed=211)
    # Tafelberg: viel Eisen und Stein, Wege frei lassen
    m.blob(polar(26, 22.5), 7, 'E', seed=220)
    m.blob(polar(42, 30), 4, 'S', seed=221)
    m.blob(polar(46, 12), 3.5, 'E', seed=222)
    # zwischen den Paaren auf der Diagonale: Acker
    m.blob(polar(125, 40), 5, 'A', core=(2.5, 'F'), seed=230)
    m.res[m.lv == WATER] = '.'
    m.res[up] = np.where(m.res[up] == 'W', '.', m.res[up])
    return m


# ---------------------------------------------------------------------------
# 3. Waldland: dichter Wald, Lichtungen, Schneisen; Erz knapp, Mitte reich.

def waldland():
    m = Map('8-spieler-waldland-512', 'Waldland', [
        'Dichter Wald mit Lichtungen, verbunden durch Schneisen. Wer mehr Platz will, muss roden.',
        'Eisen ist knapp: wenig am Startplatz, mehr auf den Lichtungen dazwischen und in der Mitte.',
        'Flaches Land (Stufe 1 bis 3), viele Weiher, fruchtbarer Boden.',
    ])
    m.spawns = spawns_at(170)
    sp = polar(170, 22.5)
    m.lv = 1.2 + 2.2 * fbm(60, 31, 4)
    ponds = (fbm(22, 32, 3) < 0.27) & (R > 60)
    clear = np.zeros((N, N), bool)
    d = fdist(*sp)
    clear |= d < 34 + 6 * (fbm(10, 33, 2) - 0.5)
    clear |= R < 50 + 6 * (fbm(10, 34, 2) - 0.5)
    # Nebenlichtungen im eigenen Keil und auf den Grenzen
    side = [polar(95, 22.5), polar(160, 1), polar(180, 44), polar(245, 10), polar(250, 38)]
    for k, p in enumerate(side):
        clear |= fdist(*p) < 20 + 5 * (fbm(8, 35 + k, 2) - 0.5)

    def lane(p, q, width):
        (ax, ay), (bx, by) = p, q
        ax, ay, bx, by = ax - C, ay - C, bx - C, by - C
        vx, vy = bx - ax, by - ay
        L2 = vx * vx + vy * vy
        t = np.clip(((FA - ax) * vx + (FB - ay) * vy) / L2, 0, 1)
        wig = 6 * (fbm(18, 36, 2) - 0.5)
        dist = np.hypot(FA - (ax + t * vx), FB - (ay + t * vy))
        return dist < width + wig * 0.4

    lanes = np.zeros((N, N), bool)
    for p, q in [(sp, polar(95, 22.5)), (polar(95, 22.5), polar(40, 22.5)), (sp, polar(160, 1)),
                 (sp, polar(180, 44)), (sp, polar(245, 10)), (sp, polar(250, 38)),
                 (polar(95, 22.5), polar(160, 1)), (polar(95, 22.5), polar(180, 44))]:
        lanes |= lane(p, q, 3.2)
    open_land = clear | lanes
    m.lv = np.where(ponds & ~open_land, WATER, m.lv)
    m.keep_clear |= d < 19
    forest = fbm(16, 37, 3)
    fm = ~open_land & (m.lv != WATER) & (forest > 0.30)
    m.res[fm] = 'W'
    # ein paar Bäume auch auf Lichtungen
    m.res[clear & (forest > 0.75) & ~m.keep_clear & (m.lv != WATER)] = 'W'
    home_resources(m, sp, 300, iron=1, stone=2, fields=3, woods=0)
    # Nebenlichtungen
    m.blob(polar(95, 18), 4, 'S', seed=310)
    m.blob(polar(95, 30), 5, 'A', core=(3, 'F'), seed=311)
    m.blob(polar(160, 1), 4, 'E', seed=312)
    m.blob(polar(180, 44), 4, 'E', seed=313)
    m.blob(polar(245, 6), 4, 'S', seed=314)
    m.blob(polar(250, 38), 5.5, 'A', core=(3, 'F'), seed=315)
    # Mitte
    m.blob(polar(22, 22.5), 7, 'E', seed=320)
    m.blob(polar(38, 10), 4.5, 'S', seed=321)
    m.blob(polar(38, 35), 4.5, 'S', seed=322)
    m.res[m.lv == WATER] = '.'
    return m


def finish(m, path):
    m.lv = np.where(m.lv == WATER, WATER, np.clip(m.lv, 0, 9))
    pockets, seen = m.fix_pockets()
    lab, n = ndimage.label(pockets)
    sizes = ndimage.sum(pockets, lab, range(1, n + 1))
    big = [(int(s), i + 1) for i, s in enumerate(sizes) if s > 2]
    # Kleine abgeschnittene Flecken -> Wald; große melden.
    for s, i in big:
        if s <= 800:
            m.res[lab == i] = 'W'
    big = [b for b in big if b[0] > 800]
    lv = m.levels()
    for sx, sy in m.spawns:
        assert lv[sy, sx] != WATER and m.res[sy, sx] == '.', (sx, sy)
    print(m.name, 'große abgeschnittene Gebiete:', big[:10])
    m.write(path)


if __name__ == '__main__':
    out = sys.argv[1]
    for f in (seenkranz, hochland, waldland):
        m = f()
        finish(m, f'{out}/{m.name}.txt')
