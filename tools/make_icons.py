#!/usr/bin/env python3
"""產生 RsPlayer 的副檔名圖示與程式圖示。

用法：python make_icons.py <輸出資料夾>
  會產生 <輸出>/icons/<風格>/<副檔名>.ico 以及 <輸出>/res/app.ico
需要 Pillow（pip install pillow）。字型使用 DejaVu Sans Bold，可用 --font 指定其他字型。

每個尺寸各自繪製（小尺寸只畫圖形、大尺寸才加副檔名文字），再以 PNG 格式封裝成 .ico。
"""
import io
import os
import struct
import sys

from PIL import Image, ImageDraw, ImageFont

FONT = "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"
FONT_COND = "/usr/share/fonts/truetype/dejavu/DejaVuSansCondensed-Bold.ttf"
SIZES = [16, 20, 24, 32, 40, 48, 64, 256]
SS = 4  # 超取樣倍率，讓線條平滑

# 副檔名清單：與 src/assoc.rs 的 VIDEO／AUDIO／PLAYLIST／SUBTITLE 保持一致
VIDEO = [
    "mkv", "mk3d", "mp4", "m4v", "avi", "mov", "qt", "wmv", "asf", "flv", "f4v", "webm", "ts", "m2ts", "mts", "m2t",
    "tp", "trp", "mpg", "mpeg", "mpe", "m1v", "m2v", "vob", "rmvb", "rm", "3gp", "3g2", "ogv", "ogm", "mxf", "dv",
    "nut", "y4m", "wtv", "dvr-ms", "h264", "h265", "hevc", "ivf", "iso", "divx", "evo", "m2p", "dav",
]
AUDIO = [
    "mp3", "mp2", "mp1", "flac", "wav", "w64", "aiff", "aif", "m4a", "m4b", "aac", "ogg", "oga", "opus", "spx", "wma",
    "ape", "wv", "tta", "tak", "mpc", "ac3", "eac3", "dts", "thd", "mlp", "mka", "amr", "au", "caf", "dsf", "dff",
    "m4r", "weba", "mpa", "ra", "aifc",
]
PLAYLIST = ["m3u", "m3u8", "pls", "cue"]
SUBTITLE = ["srt", "ass", "ssa", "sub", "idx", "vtt", "sup", "smi", "lrc", "ytt", "srv3"]

# 主要格式指定顏色，其他依類別色盤輪流
FIXED = {
    "mkv": "2E86DE", "mp4": "E5533D", "avi": "8E44AD", "mov": "5D6D7E", "wmv": "2874A6", "flv": "D35400",
    "webm": "27AE60", "m4v": "C0392B", "ts": "16A085", "m2ts": "138D75", "mpg": "7D3C98", "vob": "B9770E",
    "rmvb": "A93226", "iso": "566573", "mp3": "F39C12", "flac": "1ABC9C", "wav": "3498DB", "m4a": "E74C3C",
    "aac": "D68910", "ogg": "28B463", "opus": "8E44AD", "wma": "2471A3", "ape": "CA6F1E", "dsf": "7F8C8D",
    "m3u": "9B59B6", "m3u8": "884EA0", "pls": "5B2C6F", "cue": "AF7AC5",
    "srt": "455A64", "ass": "AD1457", "ssa": "C2185B", "vtt": "00838F", "sup": "6D4C41", "ytt": "C4302B", "srv3": "B71C1C",
}
PALETTE = {
    "video": ["1F77B4", "D62728", "2CA02C", "9467BD", "8C564B", "17BECF", "E377C2", "BCBD22", "34495E", "C0392B", "117A65", "6C3483"],
    "audio": ["E67E22", "16A085", "2980B9", "C0392B", "D4AC0D", "27AE60", "8E44AD", "D35400", "1ABC9C", "7F8C8D"],
    "playlist": ["9B59B6"],
    "subtitle": ["37474F", "5D4037", "00695C", "4527A0", "283593", "1565C0"],
}


def color_of(ext, kind, idx):
    return FIXED.get(ext) or PALETTE[kind][idx % len(PALETTE[kind])]


STYLES = {
    # 資料夾名稱: (正體中文, English) —— 顯示名稱也寫進 info.ini
    "flat": ("扁平", "Flat"),
    "document": ("文件", "Document"),
    "dark": ("深色", "Dark"),
    "gradient": ("漸層", "Gradient"),
}


def rgb(h):
    return tuple(int(h[i:i + 2], 16) for i in (0, 2, 4))


def mix(c, t, a):
    return tuple(int(c[i] + (t[i] - c[i]) * a) for i in range(3))


def glyph(d, kind, box, color):
    """在 box (x0,y0,x1,y1) 內畫類型圖形：影片＝播放鍵、音訊＝音符、清單＝條列"""
    x0, y0, x1, y1 = box
    w, h = x1 - x0, y1 - y0
    if kind == "video":
        d.polygon([(x0 + w * 0.22, y0 + h * 0.12), (x0 + w * 0.22, y0 + h * 0.88), (x0 + w * 0.88, y0 + h * 0.5)], fill=color)
    elif kind == "audio":
        r = w * 0.2
        cx, cy = x0 + w * 0.36, y0 + h * 0.76
        d.ellipse([cx - r * 1.15, cy - r, cx + r * 1.15, cy + r], fill=color)
        sx = cx + r * 0.95
        st = max(1, w * 0.1)
        d.rectangle([sx - st, y0 + h * 0.1, sx, cy], fill=color)
        d.polygon([(sx - st, y0 + h * 0.1), (x0 + w * 0.86, y0 + h * 0.28), (x0 + w * 0.86, y0 + h * 0.44), (sx - st, y0 + h * 0.3)], fill=color)
    elif kind == "subtitle":
        # 對話框＋兩行字
        bw_ = max(1, w * 0.09)
        d.rounded_rectangle([x0 + w * 0.06, y0 + h * 0.12, x1 - w * 0.06, y0 + h * 0.72], radius=w * 0.12, outline=color, width=int(bw_))
        d.polygon([(x0 + w * 0.26, y0 + h * 0.7), (x0 + w * 0.26, y0 + h * 0.92), (x0 + w * 0.48, y0 + h * 0.7)], fill=color)
        lh = h * 0.09
        d.rounded_rectangle([x0 + w * 0.24, y0 + h * 0.3, x1 - w * 0.24, y0 + h * 0.3 + lh], radius=lh / 2, fill=color)
        d.rounded_rectangle([x0 + w * 0.24, y0 + h * 0.48, x1 - w * 0.36, y0 + h * 0.48 + lh], radius=lh / 2, fill=color)
    else:
        lh = h * 0.13
        for i in range(3):
            yy = y0 + h * (0.16 + i * 0.3)
            d.ellipse([x0 + w * 0.06, yy, x0 + w * 0.06 + lh, yy + lh], fill=color)
            d.rounded_rectangle([x0 + w * 0.3, yy, x1 - w * 0.06, yy + lh], radius=lh / 2, fill=color)


def label(d, text, box, color, font_path):
    """把副檔名文字縮放到填滿 box"""
    x0, y0, x1, y1 = box
    t = text.upper()
    path = FONT_COND if len(t) >= 4 else font_path
    size = int(y1 - y0)
    while size > 4:
        f = ImageFont.truetype(path, size)
        l, t0, r, b = d.textbbox((0, 0), t, font=f)
        if r - l <= (x1 - x0) and b - t0 <= (y1 - y0):
            break
        size -= 1
    f = ImageFont.truetype(path, size)
    l, t0, r, b = d.textbbox((0, 0), t, font=f)
    d.text((x0 + (x1 - x0 - (r - l)) / 2 - l, y0 + (y1 - y0 - (b - t0)) / 2 - t0), t, font=f, fill=color)


def draw(style, ext, kind, hexcol, size, font_path):
    S = size * SS
    im = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    c = rgb(hexcol)
    white = (255, 255, 255, 255)
    show_text = size >= 32
    m = S * 0.06

    if style == "flat":
        d.rounded_rectangle([m, m, S - m, S - m], radius=S * 0.18, fill=c + (255,))
        if show_text:
            glyph(d, kind, (S * 0.3, S * 0.16, S * 0.7, S * 0.56), white)
            label(d, ext, (S * 0.14, S * 0.62, S * 0.86, S * 0.84), white, font_path)
        else:
            glyph(d, kind, (S * 0.24, S * 0.22, S * 0.76, S * 0.78), white)

    elif style == "document":
        x0, y0, x1, y1 = S * 0.14, S * 0.04, S * 0.86, S * 0.96
        fold = S * 0.2
        bw = max(SS, int(S * 0.025))
        page = [(x0, y0), (x1 - fold, y0), (x1, y0 + fold), (x1, y1), (x0, y1)]
        d.polygon(page, fill=(250, 250, 250, 255), outline=(150, 150, 150, 255), width=bw)
        d.polygon([(x1 - fold, y0), (x1 - fold, y0 + fold), (x1, y0 + fold)], fill=(215, 215, 215, 255), outline=(150, 150, 150, 255), width=bw)
        band_top = y1 - (y1 - y0) * (0.4 if show_text else 0.34)
        d.rectangle([x0 + bw, band_top, x1 - bw, y1 - bw], fill=c + (255,))
        if show_text:
            glyph(d, kind, (S * 0.3, S * 0.16, S * 0.62, S * 0.48), c + (255,))
            label(d, ext, (x0 + S * 0.06, band_top + S * 0.05, x1 - S * 0.06, y1 - S * 0.06), white, font_path)
        else:
            glyph(d, kind, (S * 0.26, S * 0.16, S * 0.66, S * 0.56), c + (255,))

    elif style == "dark":
        d.rounded_rectangle([m, m, S - m, S - m], radius=S * 0.2, fill=(30, 31, 36, 255), outline=mix(c, (30, 31, 36), 0.35) + (255,), width=max(SS, int(S * 0.03)))
        # 深底上確保亮度足夠：太暗的顏色往白色調亮
        lum = (0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]) / 255
        bright = mix(c, (255, 255, 255), max(0.25, min(0.7, 0.62 - lum + 0.25))) + (255,)
        if show_text:
            glyph(d, kind, (S * 0.3, S * 0.16, S * 0.7, S * 0.56), bright)
            label(d, ext, (S * 0.16, S * 0.63, S * 0.84, S * 0.83), bright, font_path)
        else:
            glyph(d, kind, (S * 0.24, S * 0.22, S * 0.76, S * 0.78), bright)

    elif style == "gradient":
        top = mix(c, (255, 255, 255), 0.35)
        bot = mix(c, (0, 0, 0), 0.25)
        grad = Image.new("RGBA", (S, S))
        gd = ImageDraw.Draw(grad)
        for y in range(S):
            gd.line([(0, y), (S, y)], fill=mix(top, bot, y / S) + (255,))
        mask = Image.new("L", (S, S), 0)
        ImageDraw.Draw(mask).rounded_rectangle([m, m, S - m, S - m], radius=S * 0.24, fill=255)
        im.paste(grad, (0, 0), mask)
        # 上半部光澤
        gloss = Image.new("RGBA", (S, S), (0, 0, 0, 0))
        ImageDraw.Draw(gloss).ellipse([-S * 0.2, -S * 0.62, S * 1.2, S * 0.48], fill=(255, 255, 255, 60))
        gm = Image.new("L", (S, S), 0)
        ImageDraw.Draw(gm).rounded_rectangle([m, m, S - m, S - m], radius=S * 0.24, fill=255)
        im = Image.composite(Image.alpha_composite(im, gloss), im, gm)
        d = ImageDraw.Draw(im)
        shadow = (0, 0, 0, 70)
        off = S * 0.015
        if show_text:
            g = (S * 0.3, S * 0.15, S * 0.7, S * 0.55)
            glyph(d, kind, (g[0] + off, g[1] + off, g[2] + off, g[3] + off), shadow)
            glyph(d, kind, g, white)
            label(d, ext, (S * 0.14, S * 0.62, S * 0.86, S * 0.84), white, font_path)
        else:
            glyph(d, kind, (S * 0.24, S * 0.22, S * 0.76, S * 0.78), white)

    return im.resize((size, size), Image.LANCZOS)


def app_icon(size):
    S = size * SS
    im = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    m = S * 0.05
    top, bot = (90, 175, 245), (25, 95, 190)
    grad = Image.new("RGBA", (S, S))
    gd = ImageDraw.Draw(grad)
    for y in range(S):
        gd.line([(0, y), (S, y)], fill=mix(top, bot, y / S) + (255,))
    mask = Image.new("L", (S, S), 0)
    ImageDraw.Draw(mask).rounded_rectangle([m, m, S - m, S - m], radius=S * 0.24, fill=255)
    im.paste(grad, (0, 0), mask)
    d = ImageDraw.Draw(im)
    w = max(SS, int(S * 0.06))
    d.ellipse([S * 0.2, S * 0.2, S * 0.8, S * 0.8], outline=(255, 255, 255, 235), width=w)
    d.polygon([(S * 0.42, S * 0.34), (S * 0.42, S * 0.66), (S * 0.68, S * 0.5)], fill=(255, 255, 255, 255))
    return im.resize((size, size), Image.LANCZOS)


def write_ico(path, images):
    """以 PNG 封裝的多尺寸 ICO（Windows Vista 以上支援）"""
    blobs = []
    for im in images:
        b = io.BytesIO()
        im.save(b, "PNG", optimize=True)
        blobs.append(b.getvalue())
    out = io.BytesIO()
    out.write(struct.pack("<HHH", 0, 1, len(images)))
    offset = 6 + 16 * len(images)
    for im, data in zip(images, blobs):
        w, h = im.size
        out.write(struct.pack("<BBBBHHII", w % 256, h % 256, 0, 0, 1, 32, len(data), offset))
        offset += len(data)
    for data in blobs:
        out.write(data)
    with open(path, "wb") as f:
        f.write(out.getvalue())


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    font = FONT
    for a in sys.argv[1:]:
        if a.startswith("--font="):
            font = a.split("=", 1)[1]
    root = args[0] if args else "."
    allx = []
    for kind, lst in (("video", VIDEO), ("audio", AUDIO), ("playlist", PLAYLIST), ("subtitle", SUBTITLE)):
        allx += [(e, kind, color_of(e, kind, i)) for i, e in enumerate(lst)]
    for style, (zh, en) in STYLES.items():
        d = os.path.join(root, "icons", style)
        os.makedirs(d, exist_ok=True)
        with open(os.path.join(d, "info.ini"), "w", encoding="utf-8") as f:
            f.write(f"; 圖示風格資訊。name.<語言代碼> 為各語言的顯示名稱\nname={zh}\nname.zh-TW={zh}\nname.en={en}\n")
        for ext, kind, col in allx:
            write_ico(os.path.join(d, f"{ext}.ico"), [draw(style, ext, kind, col, s, font) for s in SIZES])
    os.makedirs(os.path.join(root, "res"), exist_ok=True)
    write_ico(os.path.join(root, "res", "app.ico"), [app_icon(s) for s in SIZES])
    print(f"完成：{len(STYLES)} 種風格 × {len(allx)} 個副檔名")


if __name__ == "__main__":
    main()
