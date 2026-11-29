#!/usr/bin/env python3
"""生成软件图标：石墨圆底 + 薄荷播放三角 + 路由分流线。输出多尺寸 ICO + PNG 预览。"""
from PIL import Image, ImageDraw

S = 1024
SS = 2
W = S * SS

BG = (21, 24, 32, 255)
BG_EDGE = (42, 48, 64, 255)
MINT = (62, 207, 175, 255)
MINT_DIM = (62, 207, 175, 110)

img = Image.new("RGBA", (W, W), (0, 0, 0, 0))
d = ImageDraw.Draw(img)

def sc(v): return int(v * SS)

d.rounded_rectangle([sc(32), sc(32), sc(992), sc(992)], radius=sc(220), fill=BG, outline=BG_EDGE, width=sc(10))
d.rounded_rectangle([sc(96), sc(96), sc(928), sc(928)], radius=sc(170), fill=(28, 32, 42, 255))

lw = sc(34)
def branch(y0, y1, x0=655, x1=860):
    d.line([sc(x0), sc(512), sc(x1), sc(y1)], fill=MINT_DIM, width=lw)
    rr = sc(30)
    d.ellipse([sc(x1) - rr, sc(y1) - rr, sc(x1) + rr, sc(y1) + rr], fill=MINT_DIM)
branch(512, 330)
branch(512, 694)

tri = [(sc(300), sc(280)), (sc(300), sc(744)), (sc(660), sc(512))]
d.polygon(tri, fill=MINT, outline=MINT)
d.line(tri + [tri[0]], fill=MINT, width=sc(70), joint="curve")
for (x, y) in tri:
    rr = sc(35)
    d.ellipse([x - rr, y - rr, x + rr, y + rr], fill=MINT)

img = img.resize((S, S), Image.LANCZOS)
img.save("icon_preview.png")

sizes = [16, 24, 32, 48, 64, 128, 256]
img.save("app.ico", format="ICO", sizes=[(s, s) for s in sizes])
print("done")