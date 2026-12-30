#!/usr/bin/env python3
"""把畫好的節慶標誌（1024×1024 透明 PNG）整理成程式要用的小圖和對齊資料。

用法：python3 tools/festival_art.py <原圖資料夾> <底圖資料夾> [--check 檢查圖.png]

原圖檔名：<樣式>_<節日>.png（例如 icon_xmas.png），樣式和節日見下面的 STYLES、FESTS。
底圖：各樣式沒有裝飾的標誌（icon.png、potd.png……），標誌外框的位置寫在 BOX。
每張圖會：
  1. 找出標誌在圖裡的實際位置（畫的時候可能有一點位移或縮放）
  2. 裁掉透明邊、縮小、減色，存到 res/festival/
  3. 把「標誌外框在小圖裡的位置」寫進 src/festival_art.rs，程式靠它把節慶版對齊到原本的標誌
需要：pip install pillow numpy opencv-python（有 imagequant 的話會用它減色，檔案比較小）"""
import os
import sys

import cv2
import numpy as np
from PIL import Image, ImageDraw

STYLES = ["icon", "potd", "potl", "gom", "mx", "acg", "yt", "bili"]
FESTS = ["newyear", "cny", "lantern", "valentine", "dragonboat", "midautumn", "halloween", "xmas", "children", "mothers", "teachers", "doubleninth", "setsubun", "hinamatsuri", "tanabata", "natsumatsuri"]
# 底圖裡標誌外框的位置（x, y, 寬, 高），畫布 1024×1024
BOX = {
    "icon": (256, 256, 512, 512), "potd": (256, 256, 512, 512), "potl": (256, 256, 512, 512), "gom": (256, 256, 512, 512),
    "mx": (305.23, 256, 413.54, 512), "acg": (256, 256, 512, 512), "yt": (256, 320, 512, 384), "bili": (256, 331.29, 512, 361.41),
}
# 小圖裡標誌外框的寬度（像素）：大標誌留到 200% 縮放還清楚，標題列的小標誌用小一點的
BOX_W = {"icon": 192, "potd": 192, "potl": 192, "gom": 192, "mx": 160, "acg": 96, "yt": 96, "bili": 96}
HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)


def gray(im, bg=128):
    """透明的地方墊中灰，轉灰階（對齊用）"""
    a = np.asarray(im.convert("RGBA")).astype(np.float32)
    al = a[..., 3:4] / 255.0
    rgb = a[..., :3] * al + bg * (1 - al)
    return cv2.cvtColor(rgb.astype(np.uint8), cv2.COLOR_RGB2GRAY)


def locate(out, base, box):
    """回傳 (外框 x, y, 寬, 高, 相似度)。

    畫的人被要求不能動標誌，所以先看「標誌原本有顏色的地方，新圖在同一個位置是不是同樣的顏色」；
    六成以上一樣（其餘是被裝飾蓋住）就當作沒動，直接用底圖的位置。
    不是的話才用標誌中央那一塊去整張圖找（縮放 0.9～1.1）。"""
    x, y, w, h = box
    a, b = np.asarray(out).astype(np.int16), np.asarray(base).astype(np.int16)
    ink = b[..., 3] > 200
    same = (np.abs(a[..., :3] - b[..., :3]).max(axis=2) < 40) & (a[..., 3] > 200)
    ratio = float((same & ink).sum()) / max(1, int(ink.sum()))
    if ratio >= 0.6:
        return x, y, w, h, ratio
    g_out, g_base = gray(out), gray(base)
    cx0, cy0, cw, ch = int(x + w * 0.28), int(y + h * 0.28), int(w * 0.44), int(h * 0.44)
    core = g_base[cy0:cy0 + ch, cx0:cx0 + cw]
    best = (-1.0, 1.0, cx0, cy0)
    for s in np.arange(0.90, 1.101, 0.01):
        t = cv2.resize(core, None, fx=s, fy=s, interpolation=cv2.INTER_AREA if s < 1 else cv2.INTER_LINEAR)
        r = cv2.matchTemplate(g_out, t, cv2.TM_CCOEFF_NORMED)
        _, v2, _, loc = cv2.minMaxLoc(r)
        if v2 > best[0]:
            best = (v2, s, loc[0], loc[1])
    v, s, px, py = best
    return px - (cx0 - x) * s, py - (cy0 - y) * s, w * s, h * s, v


def quantize(im):
    try:
        import imagequant
        # 減到 256 色讓檔案變小，但還是存成一般的 32 位元 PNG（不用調色盤），各種解碼器讀起來都一樣
        return imagequant.quantize_pil_image(im, dithering_level=1.0, max_colors=256, min_quality=0, max_quality=100).convert("RGBA")
    except Exception:
        return im


def main():
    if len(sys.argv) < 3:
        sys.exit(__doc__)
    src, bases = sys.argv[1], sys.argv[2]
    check = sys.argv[sys.argv.index("--check") + 1] if "--check" in sys.argv else None
    dst = os.path.join(ROOT, "res", "festival")
    os.makedirs(dst, exist_ok=True)
    rows, tiles, total, missing, weak = [], [], 0, [], []
    for st in STYLES:
        base = Image.open(os.path.join(bases, st + ".png")).convert("RGBA")
        row = []
        for f in FESTS:
            name = f"{st}_{f}"
            p = os.path.join(src, name + ".png")
            o = os.path.join(dst, name + ".png")
            if not os.path.exists(p):
                # 還沒畫的：放一張 1×1 的空圖，外框寬度 0＝程式會維持原本的標誌
                missing.append(name)
                Image.new("RGBA", (1, 1), (0, 0, 0, 0)).save(o)
                row.append((0.0, 0.0, 0.0, 0.0))
                continue
            im = Image.open(p).convert("RGBA")
            if im.size != (1024, 1024):
                im = im.resize((1024, 1024), Image.LANCZOS)
            bx, by, bw, bh, v = locate(im, base, BOX[st])
            if v < 0.55:
                weak.append((name, round(v, 2)))
                bx, by, bw, bh = BOX[st]
            # 裁掉透明邊（外框一定要留在圖裡）
            a = np.asarray(im)[..., 3]
            ys, xs = np.where(a > 8)
            x0, y0, x1, y1 = min(xs.min(), int(bx)), min(ys.min(), int(by)), max(xs.max() + 1, int(bx + bw + 1)), max(ys.max() + 1, int(by + bh + 1))
            x0, y0, x1, y1 = max(0, x0), max(0, y0), min(1024, x1), min(1024, y1)
            crop = im.crop((x0, y0, x1, y1))
            k = BOX_W[st] / bw
            small = crop.resize((max(1, round(crop.size[0] * k)), max(1, round(crop.size[1] * k))), Image.LANCZOS)
            arr = np.array(small)
            arr[arr[..., 3] == 0] = 0
            small = quantize(Image.fromarray(arr, "RGBA"))
            small.save(o, optimize=True)
            total += os.path.getsize(o)
            row.append(((bx - x0) * k, (by - y0) * k, bw * k, bh * k))
            if check:
                t = Image.new("RGBA", (256, 256), (40, 40, 46, 255))
                ImageDraw.Draw(t).rectangle((128, 0, 256, 256), fill=(236, 236, 240, 255))
                # 只看標誌附近（畫布中央 720×720），看得比較清楚
                th = im.crop((152, 152, 872, 872)).resize((256, 256), Image.LANCZOS)
                t.alpha_composite(th)
                d = ImageDraw.Draw(t)
                q = 256 / 720
                d.rectangle(((bx - 152) * q, (by - 152) * q, (bx + bw - 152) * q, (by + bh - 152) * q), outline=(0, 255, 0, 255))
                d.text((4, 242), f"{name} {v:.2f} s={bw / BOX[st][2]:.2f} dx={bx - BOX[st][0]:+.0f} dy={by - BOX[st][1]:+.0f}", fill=(255, 255, 0, 255))
                tiles.append((st, f, t))
        rows.append((st, row))
    art_rs = os.path.join(ROOT, "src", "festival_art.rs")
    lines = [
        "//! 節慶標誌的圖和對齊資料。這個檔案由 tools/festival_art.py 產生，不要手改。",
        "//! 每一筆：內嵌的 PNG、原本的標誌外框在這張圖裡的位置（x, y, 寬, 高，單位是圖的像素）。",
        "//! 寬度 0 表示這張還沒有圖，程式會維持原本的標誌。",
        "",
        "pub struct Art {",
        "    pub png: &'static [u8],",
        "    pub x: f32,",
        "    pub y: f32,",
        "    pub w: f32,",
        "    pub h: f32,",
        "}",
        "",
        "macro_rules! art {",
        "    ($n:literal, $x:literal, $y:literal, $w:literal, $h:literal) => {",
        '        Art { png: include_bytes!(concat!("../res/festival/", $n, ".png")), x: $x, y: $y, w: $w, h: $h }',
        "    };",
        "}",
        "",
        "/// 依序：樣式（icon、potd、potl、gom、mx、acg、yt、bili）× 節日（跨年、春節、元宵、情人節、端午、中秋、萬聖節、聖誕節、兒童節、母親節、教師節、重陽、節分、ひな祭り、七夕、夏祭り）",
        "#[rustfmt::skip]",
        f"pub static ART: [[Art; {len(FESTS)}]; {len(STYLES)}] = [",
    ]
    for st, row in rows:
        lines.append("    [")
        for f, box in zip(FESTS, row):
            name = f"{st}_{f}"
            lines.append('        art!("%s", %.2f, %.2f, %.2f, %.2f),' % (name, *box))
        lines.append("    ],")
    lines.append("];")
    open(art_rs, "w", encoding="utf8", newline="\n").write("\n".join(lines) + "\n")
    if check and tiles:
        cols = len(FESTS)
        sts = [s for s in STYLES if any(t[0] == s for t in tiles)]
        sheet = Image.new("RGB", (cols * 260, len(sts) * 260), (20, 20, 24))
        for st, f, t in tiles:
            sheet.paste(t.convert("RGB"), (FESTS.index(f) * 260 + 2, sts.index(st) * 260 + 2))
        sheet.save(check)
    print(f"共 {total // 1024} KB；缺 {len(missing)} 張{'：' + ', '.join(missing[:8]) if missing else ''}")
    if weak:
        print("對不準（改用底圖的位置，請人工檢查）：", weak)


if __name__ == "__main__":
    main()
