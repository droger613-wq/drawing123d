"""產生 Q1（網格辨識缺口盤點）用的合成 STL 樣本。

用法：python gen_samples.py   （輸出到本檔所在的資料夾，二進位 STL，單位 mm）

樣本全部是程式算出來的幾何（不是掃描或他人的模型），沒有版權問題。
每個樣本都會檢查：是否封閉（每條邊正好被兩個三角形用）、方向是否一致、體積是否為正（朝外）。
"""
import math
import os
import random
import struct
import sys
from collections import defaultdict

HERE = os.path.dirname(os.path.abspath(__file__))
KEY = 1e-6  # 頂點去重的座標精度（mm）


class Mesh:
    def __init__(self):
        self.pos = []      # 頂點座標
        self.index = {}    # 四捨五入後的座標 → 頂點編號（讓共用的頂點只出現一次）
        self.tris = []     # 三角形（頂點編號的三元組）

    def v(self, p):
        k = (round(p[0] / KEY), round(p[1] / KEY), round(p[2] / KEY))
        i = self.index.get(k)
        if i is None:
            i = len(self.pos)
            self.index[k] = i
            self.pos.append((float(p[0]), float(p[1]), float(p[2])))
        return i

    def tri(self, a, b, c):
        # 退化三角形（兩個頂點重合，例如圓錐的頂點）直接略過
        if len({a, b, c}) == 3:
            self.tris.append((a, b, c))

    def quad(self, a, b, c, d):
        self.tri(a, b, c)
        self.tri(a, c, d)

    def _eff(self, flip, t):
        a, b, c = self.tris[t]
        return (a, c, b) if flip[t] else (a, b, c)

    def orient(self):
        """相鄰三角形的方向改成一致（沿共用邊 BFS），再依體積正負決定整體朝外。"""
        n = len(self.tris)
        edge_tris = defaultdict(list)
        for t, (a, b, c) in enumerate(self.tris):
            for u, w in ((a, b), (b, c), (c, a)):
                edge_tris[(min(u, w), max(u, w))].append(t)
        flip = [False] * n
        seen = [False] * n
        for s in range(n):
            if seen[s]:
                continue
            seen[s] = True
            stack = [s]
            while stack:
                t = stack.pop()
                e = self._eff(flip, t)
                for u, w in ((e[0], e[1]), (e[1], e[2]), (e[2], e[0])):
                    for nb in edge_tris[(min(u, w), max(u, w))]:
                        if seen[nb]:
                            continue
                        seen[nb] = True
                        a, b, c = self.tris[nb]
                        raw = {(a, b), (b, c), (c, a)}
                        # 鄰居要用相反方向走這條邊：(w, u)
                        flip[nb] = (w, u) not in raw
                        stack.append(nb)
        eff = [self._eff(flip, t) for t in range(n)]
        vol = sum(self._dot(self.pos[a], self._cross(self.pos[b], self.pos[c])) for a, b, c in eff) / 6.0
        if vol < 0:
            eff = [(a, c, b) for a, b, c in eff]
            vol = -vol
        self.tris = eff
        return vol

    @staticmethod
    def _dot(a, b):
        return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]

    @staticmethod
    def _cross(a, b):
        return (a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0])

    def check(self):
        """回傳 (邊界邊數, 非流形邊數, 方向不一致的邊數)。全部為 0 才是封閉、一致的曲面。"""
        directed = defaultdict(int)
        for a, b, c in self.tris:
            for u, w in ((a, b), (b, c), (c, a)):
                directed[(u, w)] += 1
        undirected = defaultdict(int)
        for (u, w), k in directed.items():
            undirected[(min(u, w), max(u, w))] += k
        boundary = sum(1 for k in undirected.values() if k == 1)
        nonmanifold = sum(1 for k in undirected.values() if k > 2)
        # 一致朝外的封閉曲面，每條有向邊只會出現一次；同一方向出現兩次代表方向不一致
        inconsistent = sum(1 for k in directed.values() if k > 1)
        return boundary, nonmanifold, inconsistent

    def perturb(self, sigma, seed):
        """每個頂點加上高斯雜訊（共用頂點拿到同一份雜訊，網格仍然封閉）。"""
        rnd = random.Random(seed)
        self.pos = [(x + rnd.gauss(0, sigma), y + rnd.gauss(0, sigma), z + rnd.gauss(0, sigma)) for x, y, z in self.pos]


def revolve(m, profile, n, loop=False):
    """把 (半徑, 高度) 的剖面繞 Z 軸旋轉 n 段；loop=True 表示剖面是封閉圈（例如圓環）。"""
    rings = []
    for i in range(n):
        th = 2 * math.pi * i / n
        rings.append([m.v((r * math.cos(th), r * math.sin(th), z)) for r, z in profile])
    count = len(profile)
    segs = count if loop else count - 1
    for i in range(n):
        j = (i + 1) % n
        for k in range(segs):
            k2 = (k + 1) % count
            m.quad(rings[i][k], rings[j][k], rings[j][k2], rings[i][k2])


def prism(m, poly, h):
    """凸多邊形（逆時針）沿 Z 拉伸 h，上下蓋用扇形三角形。"""
    cx = sum(p[0] for p in poly) / len(poly)
    cy = sum(p[1] for p in poly) / len(poly)
    n = len(poly)
    b = [m.v((x, y, 0.0)) for x, y in poly]
    t = [m.v((x, y, h)) for x, y in poly]
    cb = m.v((cx, cy, 0.0))
    ct = m.v((cx, cy, h))
    for i in range(n):
        j = (i + 1) % n
        m.quad(b[i], b[j], t[j], t[i])
        m.tri(cb, b[i], b[j])
        m.tri(ct, t[i], t[j])


def rounded_rect(w, d, r, steps=8):
    """圓角矩形（四個角各 steps 段圓弧），回傳逆時針的頂點。"""
    hw, hd = w / 2 - r, d / 2 - r
    pts = []
    corners = [(hw, -hd, -90), (hw, hd, 0), (-hw, hd, 90), (-hw, -hd, 180)]
    for cx, cy, a0 in corners:
        for s in range(steps + 1):
            a = math.radians(a0 + 90 * s / steps)
            pts.append((cx + r * math.cos(a), cy + r * math.sin(a)))
    return pts


def grid_face(m, origin, u, v, k):
    def p(i, j):
        return tuple(origin[c] + i / k * u[c] + j / k * v[c] for c in range(3))
    for i in range(k):
        for j in range(k):
            m.quad(m.v(p(i, j)), m.v(p(i + 1, j)), m.v(p(i + 1, j + 1)), m.v(p(i, j + 1)))


def write_stl(m, path):
    header = b"Q1 synthetic sample (generated by gen_samples.py)".ljust(80, b" ")
    out = [header, struct.pack("<I", len(m.tris))]
    for a, b, c in m.tris:
        pa, pb, pc = m.pos[a], m.pos[b], m.pos[c]
        e1 = (pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2])
        e2 = (pc[0] - pa[0], pc[1] - pa[1], pc[2] - pa[2])
        nrm = Mesh._cross(e1, e2)
        ln = math.sqrt(Mesh._dot(nrm, nrm))
        nrm = (nrm[0] / ln, nrm[1] / ln, nrm[2] / ln) if ln > 1e-15 else (0.0, 0.0, 0.0)
        out.append(struct.pack("<3f9fH", *nrm, *pa, *pb, *pc, 0))
    with open(path, "wb") as f:
        f.write(b"".join(out))


def organic_sphere(radius, rings, segs, scale):
    """以 (θ, φ) 取樣的球面，半徑 = radius × scale(θ, φ)；rings 是 φ 方向的格數，segs 是 θ 方向的格數。
    兩極是單一點：極點那一圈的半徑一律取 θ=0 的值，否則極點會變成一圈不同的點、網格不封閉。
    兩極的點在 Mesh.v 會去重，退化的三角形由 Mesh.tri 略過。"""
    m = Mesh()
    grid = []
    for i in range(rings + 1):
        phi = math.pi * i / rings
        pole = i in (0, rings)
        row = []
        for j in range(segs):
            th = 2 * math.pi * j / segs
            r = radius * scale(0.0 if pole else th, phi)
            row.append(m.v((r * math.sin(phi) * math.cos(th), r * math.sin(phi) * math.sin(th), r * math.cos(phi))))
        grid.append(row)
    for i in range(rings):
        for j in range(segs):
            j2 = (j + 1) % segs
            m.quad(grid[i][j], grid[i][j2], grid[i + 1][j2], grid[i + 1][j])
    return m


def build_all():
    samples = {}

    def frustum(r1, r2, h, n=96):
        m = Mesh()
        revolve(m, [(0, 0), (r1, 0), (r2, h), (0, h)], n)
        return m

    samples["cylinder_r20_h40"] = frustum(20, 20, 40)
    samples["cone_r20_r5_h40"] = frustum(20, 5, 40)

    m = Mesh()
    revolve(m, [(20 * math.cos(math.radians(-90 + 180 * s / 24)), 20 * math.sin(math.radians(-90 + 180 * s / 24))) for s in range(25)], 96)
    samples["sphere_r20"] = m

    m = Mesh()
    revolve(m, [(1.0 * math.cos(math.radians(-90 + 180 * s / 24)), 1.0 * math.sin(math.radians(-90 + 180 * s / 24))) for s in range(25)], 48)
    samples["small_sphere_r1"] = m

    m = Mesh()
    prof = [(0, 0), (20, 0), (20, 30)]
    prof += [(20 * math.cos(math.radians(90 * s / 24)), 30 + 20 * math.sin(math.radians(90 * s / 24))) for s in range(1, 25)]
    revolve(m, prof, 96)
    samples["sphere_on_cylinder_r20"] = m

    m = Mesh()
    revolve(m, [(30 + 8 * math.cos(2 * math.pi * s / 48), 8 * math.sin(2 * math.pi * s / 48)) for s in range(48)], 96, loop=True)
    samples["torus_R30_r8"] = m

    m = Mesh()
    prism(m, rounded_rect(40, 30, 5), 20)
    samples["fillet_box_40x30x20_r5"] = m

    # 中心穿孔的方塊（40×40×10，孔直徑 10）：上下面是「方形外圈 → 圓形內圈」的環狀帶
    m = Mesh()
    n, half, rh, height = 96, 20.0, 5.0, 10.0
    outer = []
    inner = []
    for i in range(n):
        th = 2 * math.pi * i / n
        c, s = math.cos(th), math.sin(th)
        rho = half / max(abs(c), abs(s))
        outer.append((rho * c, rho * s))
        inner.append((rh * c, rh * s))
    for z in (0.0, height):
        o = [m.v((x, y, z)) for x, y in outer]
        q = [m.v((x, y, z)) for x, y in inner]
        for i in range(n):
            j = (i + 1) % n
            m.quad(o[i], o[j], q[j], q[i])
    for i in range(n):
        j = (i + 1) % n
        m.quad(m.v((*outer[i], 0.0)), m.v((*outer[j], 0.0)), m.v((*outer[j], height)), m.v((*outer[i], height)))
        m.quad(m.v((*inner[i], 0.0)), m.v((*inner[j], 0.0)), m.v((*inner[j], height)), m.v((*inner[i], height)))
    samples["box_hole_40x40x10_d10"] = m

    m = Mesh()
    for a, b, c, d in [
        ((-20, -15, 0), (20, -15, 0), (20, 15, 0), (-20, 15, 0)),
        ((-20, -15, 20), (-20, 15, 20), (20, 15, 5), (20, -15, 5)),
        ((-20, -15, 0), (-20, 15, 0), (-20, 15, 20), (-20, -15, 20)),
        ((20, -15, 0), (20, -15, 5), (20, 15, 5), (20, 15, 0)),
        ((-20, -15, 0), (20, -15, 0), (20, -15, 5), (-20, -15, 20)),
        ((-20, 15, 0), (-20, 15, 20), (20, 15, 5), (20, 15, 0)),
    ]:
        m.quad(m.v(a), m.v(b), m.v(c), m.v(d))
    samples["inclined_block_40x30x20"] = m

    m = Mesh()
    hexa = [(20 * math.cos(math.radians(60 * k)), 20 * math.sin(math.radians(60 * k))) for k in range(6)]
    prism(m, hexa, 10)
    samples["hex_prism_r20_h10"] = m

    m = Mesh()
    revolve(m, [(0, 0), (10, 0), (10, 20), (7, 20), (7, 35), (12, 35), (12, 50), (6, 50), (6, 70), (0, 70)], 96)
    samples["stepped_shaft"] = m

    m = Mesh()
    revolve(m, [(0, 0), (20, 0), (20, 40), (0, 40)], 96)
    m.perturb(0.15, seed=12)
    samples["noisy_cylinder_r20_h40_s015"] = m

    m = Mesh()
    box = (40.0, 30.0, 20.0)
    faces = [
        ((0, 0, 0), (box[0], 0, 0), (0, box[1], 0)),
        ((0, 0, box[2]), (box[0], 0, 0), (0, box[1], 0)),
        ((0, 0, 0), (0, box[1], 0), (0, 0, box[2])),
        ((box[0], 0, 0), (0, box[1], 0), (0, 0, box[2])),
        ((0, 0, 0), (box[0], 0, 0), (0, 0, box[2])),
        ((0, box[1], 0), (box[0], 0, 0), (0, 0, box[2])),
    ]
    for o, u, v in faces:
        grid_face(m, o, u, v, 8)
    m.perturb(0.15, seed=7)
    samples["noisy_box_40x30x20_s015"] = m

    m = Mesh()
    revolve(m, [(0, 0), (200, 0), (200, 800), (0, 800)], 96)
    samples["large_cylinder_r200_h800"] = m

    # 有機樣本（P5R-07）：球面被正弦擾動，沒有銳利邊也沒有平面，用來檢驗分流規則
    samples["organic_blob"] = organic_sphere(
        30.0, 60, 120, lambda th, ph: 1 + 0.15 * math.sin(3 * th) * math.sin(2 * ph) + 0.08 * math.sin(7 * th + 1) * math.cos(5 * ph)
    )
    samples["organic_bumpy_sphere"] = organic_sphere(
        25.0, 80, 160, lambda th, ph: 1 + 1.5 / 25.0 * math.sin(9 * th) * math.sin(9 * ph)
    )

    return samples


def main():
    # Windows 的主控台預設是 cp950，中文與 ³ 會編碼失敗，這裡強制 UTF-8
    sys.stdout.reconfigure(encoding="utf-8")
    for name, m in build_all().items():
        vol = m.orient()
        boundary, nonmanifold, inconsistent = m.check()
        status = "OK" if (boundary, nonmanifold, inconsistent) == (0, 0, 0) and vol > 0 else "CHECK"
        path = os.path.join(HERE, name + ".stl")
        write_stl(m, path)
        print(f"{status} {name}: 三角形 {len(m.tris)}，頂點 {len(m.pos)}，體積 {vol:.1f} mm³，邊界邊 {boundary}，非流形邊 {nonmanifold}，方向不一致 {inconsistent}")


if __name__ == "__main__":
    main()
