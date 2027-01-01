#!/usr/bin/env python3
"""產生 ACG 系主題用的程式圖示 res/app_acg.ico：貓耳造型的琥珀色方塊＋白色播放鍵＋一顆星。

用法：python tools/make_app_acg.py [輸出檔，預設 res/app_acg.ico]
需要 Pillow。

顏色故意用和 res/app.ico 一樣的琥珀色：程式執行時會把琥珀色換成主題的強調色（見 src/appicon.rs），
所以這裡只管造型；ACG 磨砂主題會變成粉紅色、琥珀娘主題維持琥珀色。
256 以下的尺寸用傳統的 BMP 格式存（各種載入方式都吃），256 用 PNG。
"""
import colorsys
import io
import math
import os
import struct
import sys

from PIL import Image, ImageDraw, ImageFilter

SIZES = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256]
CREAM = (255, 251, 240)


def hsv(h, s, v):
    r, g, b = colorsys.hsv_to_rgb(h / 360.0, s, v)
    return (round(r * 255), round(g * 255), round(b * 255))


def star(d, cx, cy, r, fill):
    pts = []
    for i in range(8):
        a = math.pi / 4 * i - math.pi / 2
        rr = r if i % 2 == 0 else r * 0.34
        pts.append((cx + rr * math.cos(a), cy + rr * math.sin(a)))
    d.polygon(pts, fill=fill)


def draw(size):
    ss = 8 if size <= 64 else 4
    S = size * ss
    m = S * 0.045
    body_top = S * 0.20
    # 外形：圓角方塊，上面兩個貓耳（小尺寸耳朵畫大一點才看得出來）
    ear_w = S * (0.30 if size >= 32 else 0.34)
    ear_h = S * (0.19 if size >= 32 else 0.20)
    mask = Image.new("L", (S, S), 0)
    md = ImageDraw.Draw(mask)
    md.rounded_rectangle([m, body_top, S - m, S - m], radius=S * 0.22, fill=255)
    ears = []
    for left in (True, False):
        x0 = m + S * 0.04 if left else S - m - S * 0.04 - ear_w
        tip = x0 + (ear_w * 0.22 if left else ear_w * 0.78)
        base_y = body_top + S * 0.14
        md.polygon([(x0, base_y), (tip, body_top - ear_h + S * 0.02), (x0 + ear_w, base_y)], fill=255)
        ears.append((x0, tip, base_y))
    # 邊緣只糊一點點（成品不到半格）；照圖的大小糊的話，256 的圖整個會是軟的
    mask = mask.filter(ImageFilter.GaussianBlur(ss * 0.35))
    # 底色：上淺下深的琥珀色漸層（平均起來和 app.ico 的主色差不多：色相 33.5、飽和 0.72、明度 0.92）
    top, bot = hsv(38, 0.60, 1.0), hsv(30, 0.86, 0.90)
    grad = Image.new("RGBA", (S, S))
    gd = ImageDraw.Draw(grad)
    for y in range(S):
        t = max(0.0, min(1.0, (y - body_top * 0.3) / (S - body_top * 0.3)))
        gd.line([(0, y), (S, y)], fill=tuple(round(top[i] + (bot[i] - top[i]) * t) for i in range(3)) + (255,))
    im = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    im.paste(grad, (0, 0), mask)
    ov = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    od = ImageDraw.Draw(ov)
    # 上半部的亮面
    od.ellipse([-S * 0.3, -S * 0.45, S * 1.3, S * 0.52], fill=(255, 255, 255, 46))
    # 耳朵內側（淺一點的同色）
    if size >= 24:
        for x0, tip, base_y in ears:
            cx = x0 + ear_w / 2
            od.polygon([(cx - ear_w * 0.24, base_y - S * 0.035), (tip + (cx - tip) * 0.35, body_top - ear_h + S * 0.10), (cx + ear_w * 0.24, base_y - S * 0.035)], fill=(255, 255, 255, 110))
    ov.putalpha(Image.composite(ov.getchannel("A"), Image.new("L", (S, S), 0), mask))
    im = Image.alpha_composite(im, ov)
    # 播放鍵：先畫一層很淡的陰影，再畫白色圓角三角形
    cx, cy = S * 0.52, body_top + (S - m - body_top) * 0.50
    r = S * (0.215 if size >= 32 else 0.235)
    tri = [(cx - r * 0.72, cy - r), (cx - r * 0.72, cy + r), (cx + r * 1.02, cy)]
    sh = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    ImageDraw.Draw(sh).polygon([(x + S * 0.008, y + S * 0.018) for x, y in tri], fill=hsv(26, 0.95, 0.55) + (120,))
    sh = sh.filter(ImageFilter.GaussianBlur(S * 0.016))
    sh.putalpha(Image.composite(sh.getchannel("A"), Image.new("L", (S, S), 0), mask))
    im = Image.alpha_composite(im, sh)
    pl = Image.new("L", (S, S), 0)
    ImageDraw.Draw(pl).polygon(tri, fill=255)
    # 圓角：先糊再切門檻
    k = S * 0.022
    pl = pl.filter(ImageFilter.GaussianBlur(k)).point(lambda v: 255 if v > 128 else 0).filter(ImageFilter.GaussianBlur(ss * 0.3))
    im.paste(Image.new("RGBA", (S, S), CREAM + (255,)), (0, 0), pl)
    # 右上角一顆星（太小的尺寸不畫，會糊成一個點）
    if size >= 32:
        d = ImageDraw.Draw(im)
        star(d, S * 0.80, body_top + S * 0.16, S * 0.075, CREAM + (255,))
    return im.resize((size, size), Image.LANCZOS)


def bmp_entry(im):
    """傳統格式的圖示資料：BITMAPINFOHEADER＋BGRA（由下到上）＋AND 遮罩"""
    n = im.width
    px = im.load()
    out = io.BytesIO()
    out.write(struct.pack("<IiiHHIIiiII", 40, n, n * 2, 1, 32, 0, 0, 0, 0, 0, 0))
    for y in range(n - 1, -1, -1):
        for x in range(n):
            r, g, b, a = px[x, y]
            out.write(bytes((b, g, r, a)))
    row = ((n + 31) // 32) * 4
    for y in range(n - 1, -1, -1):
        bits = bytearray(row)
        for x in range(n):
            if px[x, y][3] == 0:
                bits[x // 8] |= 0x80 >> (x % 8)
        out.write(bytes(bits))
    return out.getvalue()


def write_ico(path, images):
    blobs = []
    for im in images:
        if im.width >= 256:
            b = io.BytesIO()
            im.save(b, "PNG", optimize=True)
            blobs.append(b.getvalue())
        else:
            blobs.append(bmp_entry(im))
    out = io.BytesIO()
    out.write(struct.pack("<HHH", 0, 1, len(images)))
    offset = 6 + 16 * len(images)
    for im, data in zip(images, blobs):
        out.write(struct.pack("<BBBBHHII", im.width % 256, im.height % 256, 0, 0, 1, 32, len(data), offset))
        offset += len(data)
    for data in blobs:
        out.write(data)
    with open(path, "wb") as f:
        f.write(out.getvalue())


def main():
    out = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "res", "app_acg.ico")
    write_ico(out, [draw(s) for s in SIZES])
    print(out, os.path.getsize(out))


if __name__ == "__main__":
    main()
