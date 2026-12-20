"""Иконка: красное крыло (Raywing) на графитовой плашке — та же геометрия, что ui/assets/logo.svg.
Кривые Безье считаем сами, рисуем в 1024 px и уменьшаем — так ровнее. Запуск: python scripts/make_ico.py"""
from pathlib import Path
from PIL import Image, ImageDraw

out = Path(__file__).resolve().parent.parent / "ui" / "assets" / "icon.ico"
# из logo.svg, единицы 64x64: старт и кубические сегменты (c1, c2, конец)
start = (8, 50)
segs = [((22, 40), (38, 24), (56, 10)), ((50, 22), (44, 28), (36, 32)), ((44, 32), (48, 31), (52, 30)),
        ((44, 38), (36, 42), (26, 44)), ((32, 45), (36, 46), (40, 46)), ((30, 51), (18, 52), (8, 50))]

def bez(p0, p1, p2, p3, n=40):
    for i in range(1, n + 1):
        t = i / n
        yield tuple((1-t)**3*a + 3*(1-t)**2*t*b + 3*(1-t)*t*t*c + t**3*d for a, b, c, d in zip(p0, p1, p2, p3))

pts, cur = [start], start
for c1, c2, end in segs:
    pts += list(bez(cur, c1, c2, end)); cur = end

S = 1024; k = S / 64
img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
d = ImageDraw.Draw(img)
d.rounded_rectangle((0, 0, S - 1, S - 1), radius=int(14 * k), fill="#232124")
d.polygon([(x * k, y * k) for x, y in pts], fill="#e0262f")
img.save(out, sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
print(out)
