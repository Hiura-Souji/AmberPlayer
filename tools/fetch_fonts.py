#!/usr/bin/env python3
"""下載隨程式附的字型（霞鶩文楷 TC、jf open 粉圓）到 dist/portable_config/fonts。

這幾套字型檔很大（合計一百 MB），不放進版本庫；版本、下載位置和 SHA-256 記在 tools/fonts.json。
發版流程（.github/workflows/release.yml）打包前會跑這支；自己在本機打包或測試前也跑一次：

    python3 tools/fetch_fonts.py           缺的、雜湊不對的才下載；舊版本的檔案清掉
    python3 tools/fetch_fonts.py --check   不下載，只檢查檔案和設定檔引用的字型名稱

做完會再檢查一次：dist/portable_config/mpv.conf 的 sub-font、osd-font 寫的字型名稱，
fonts 資料夾裡一定要有一個字型叫那個名字。字型改版改了名稱的話在這裡就會擋下來，不會打包出字型對不上的版本。

結束代碼：0＝齊全；1＝下載失敗、雜湊不符，或設定檔引用的字型不在
"""
import fnmatch
import hashlib
import json
import os
import re
import struct
import sys
import urllib.request

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
FONT_DIR = os.path.join(ROOT, "dist", "portable_config", "fonts")
LOCK = os.path.join(ROOT, "tools", "fonts.json")
MPV_CONF = os.path.join(ROOT, "dist", "portable_config", "mpv.conf")
UA = {"User-Agent": "AmberPlayer-release"}


def load_lock():
    with open(LOCK, encoding="utf-8") as f:
        return json.load(f)


def save_lock(data):
    with open(LOCK, "w", encoding="utf-8", newline="\n") as f:
        json.dump(data, f, ensure_ascii=False, indent=2)
        f.write("\n")


def ver_of(tag):
    """標籤 v2.1 → 2.1"""
    return tag[1:] if tag[:1] in "vV" else tag


def file_name(entry, tag):
    return entry["file"].replace("{ver}", ver_of(tag))


def url_of(font, tag, name):
    return f"https://github.com/{font['repo']}/releases/download/{tag}/{name}"


def download(url, timeout=300):
    with urllib.request.urlopen(urllib.request.Request(url, headers=UA), timeout=timeout) as r:
        return r.read()


def sha256_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def font_names(path):
    """字型檔 name 表裡的名稱：家族名（1）、完整名稱（4）、印刷家族名（16），各種語言的都收。
    回傳 (名稱集合, 版本字串)；讀不懂回傳 (空集合, None)。不靠外部套件"""
    names, version = set(), None
    try:
        with open(path, "rb") as f:
            d = f.read()
        n = struct.unpack(">H", d[4:6])[0]
        for i in range(n):
            tag, _, off, _ = struct.unpack(">4sLLL", d[12 + i * 16 : 28 + i * 16])
            if tag != b"name":
                continue
            _, cnt, so = struct.unpack(">HHH", d[off : off + 6])
            for j in range(cnt):
                pid, _, _, nid, ln, o = struct.unpack(">HHHHHH", d[off + 6 + j * 12 : off + 18 + j * 12])
                if nid not in (1, 4, 5, 16):
                    continue
                raw = d[off + so + o : off + so + o + ln]
                s = raw.decode("utf-16-be" if pid in (0, 3) else "latin-1", "replace").strip()
                if nid == 5:
                    m = re.search(r"[0-9]+\.[0-9]+", s)
                    version = version or (m.group(0) if m else s)
                elif s:
                    names.add(s)
    except Exception:  # noqa: BLE001
        return set(), None
    return names, version


def conf_fonts():
    """預設 mpv.conf 引用的字型名稱：[(選項, 名稱)]"""
    out = []
    try:
        with open(MPV_CONF, encoding="utf-8-sig") as f:
            for line in f:
                m = re.match(r"\s*(sub-font|osd-font)\s*=\s*(.*)", line)
                if not m:
                    continue
                v = m.group(2).strip()
                if v[:1] in "\"'":
                    v = v[1 : v.index(v[0], 1)]
                else:
                    v = v.split("#")[0].strip()
                if v:
                    out.append((m.group(1), v))
    except OSError:
        pass
    return out


def check_refs():
    """設定檔引用的字型名稱在 fonts 資料夾裡都找得到嗎？回傳找不到的 [(選項, 名稱)]"""
    have = set()
    for name in os.listdir(FONT_DIR):
        if name.lower().endswith((".ttf", ".otf")):
            have |= {n.lower() for n in font_names(os.path.join(FONT_DIR, name))[0]}
    return [(k, v) for k, v in conf_fonts() if v.lower() not in have]


def fetch(check_only=False, quiet=False):
    """照 fonts.json 把字型補齊；回傳問題清單（空的＝沒問題）"""
    say = (lambda *_: None) if quiet else print
    problems = []
    os.makedirs(FONT_DIR, exist_ok=True)
    for font in load_lock()["fonts"]:
        tag = font["tag"]
        wanted = set()
        for entry in font["files"]:
            name = file_name(entry, tag)
            wanted.add(name.lower())
            path = os.path.join(FONT_DIR, name)
            if os.path.isfile(path) and sha256_file(path) == entry["sha256"]:
                say(f"  ＝ {name}")
                continue
            if check_only:
                problems.append(f"{name}：{'雜湊不符' if os.path.isfile(path) else '沒有這個檔'}")
                continue
            try:
                data = download(url_of(font, tag, name))
            except Exception as e:  # noqa: BLE001
                problems.append(f"{name}：下載失敗（{e}）")
                continue
            got = hashlib.sha256(data).hexdigest()
            if got != entry["sha256"]:
                problems.append(f"{name}：SHA-256 不符（下載到 {got[:16]}…，清單是 {entry['sha256'][:16]}…）")
                continue
            tmp = path + ".part"
            with open(tmp, "wb") as f:
                f.write(data)
            os.replace(tmp, path)
            say(f"  ↓ {name}（{len(data) / 1048576:.1f} MB）")
        # 同一套的舊版本檔案（檔名帶版本號的字型）：清掉，不然打包會兩版都放進去
        pat = font.get("stale")
        if pat and not check_only:
            for name in os.listdir(FONT_DIR):
                if fnmatch.fnmatch(name.lower(), pat.lower()) and name.lower() not in wanted:
                    os.remove(os.path.join(FONT_DIR, name))
                    say(f"  － {name}（舊版）")
    if not problems:
        for opt, name in check_refs():
            problems.append(f"mpv.conf 的 {opt} 寫「{name}」，但 fonts 資料夾裡沒有字型叫這個名字")
    return problems


if __name__ == "__main__":
    print("【字型】")
    bad = fetch(check_only="--check" in sys.argv)
    for line in bad:
        print(f"  ✘ {line}")
    if bad:
        sys.exit(1)
    print("  字型齊全，設定檔引用的字型名稱都對得上")
