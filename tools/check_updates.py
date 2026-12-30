#!/usr/bin/env python3
"""發版前檢查：隨程式散布（或程式會去下載）的元件、著色器，上游有沒有更新。

用法：
    python3 tools/check_updates.py            只檢查，列出結果
    python3 tools/check_updates.py --apply    能安全自動換的就換掉（著色器、WebView2 SDK 版本、字型、Cargo.lock）

會自動換的（--apply）：
    著色器       dist/portable_config/shaders 底下每個 .glsl，和程式「更新著色器」同一個上游逐檔比對
    WebView2     .github/workflows/release.yml 的 WEBVIEW2_VER（NuGet 最新正式版）
    字型         tools/fonts.json 記的霞鶩文楷 TC、jf open 粉圓：換標籤和 SHA-256、下載新檔、清掉舊版檔案，
                 文件裡帶版本號的寫法一起改；最後核對預設 mpv.conf 引用的字型名稱還找得到
    Rust 套件    cargo update（只升相容的版本；換完一定要再跑 clippy 和測試）

只回報、要人決定的：
    ONNX Runtime         人聲分離用的，使用時才下載；新版要在有顯示卡的電腦上實測過才能換（src/vocal.rs 的 ORT_PKG）
    libmpv、Vulkan、yt-dlp  打包或使用當下抓最新版，不用管

結束代碼：0＝都是最新；1＝有可以更新的；2＝有項目查不到（網路問題）
"""
import hashlib
import json
import os
import re
import subprocess
import sys
import urllib.request

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import fetch_fonts  # noqa: E402

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
APPLY = "--apply" in sys.argv
SHADER_DIR = os.path.join(ROOT, "dist", "portable_config", "shaders")
WORKFLOW = os.path.join(ROOT, ".github", "workflows", "release.yml")
UA = {"User-Agent": "AmberPlayer-release-check"}

outdated, failed = [], []


def get(url, timeout=40):
    with urllib.request.urlopen(urllib.request.Request(url, headers=UA), timeout=timeout) as r:
        return r.read()


def read(path):
    with open(path, encoding="utf-8") as f:
        return f.read()


def shader_repo():
    """上游網址直接讀 src/update.rs 的 SHADER_REPO，和程式用的永遠是同一個"""
    m = re.search(r'const SHADER_REPO: &str = "([^"]+)"', read(os.path.join(ROOT, "src", "update.rs")))
    return m.group(1)


def nuget_latest(pkg):
    """NuGet 上最新的正式版（版本字串帶 - 的是預覽版，跳過）"""
    vs = json.loads(get(f"https://api.nuget.org/v3-flatcontainer/{pkg}/index.json"))["versions"]
    stable = [v for v in vs if "-" not in v]
    return max(stable, key=lambda v: [int(x) for x in v.split(".")])


def version_key(tag):
    return [int(x) for x in re.findall(r"[0-9]+", tag)]


def github_latest_tag(repo):
    """最新正式發行版的標籤。先讀 releases/latest 轉址後的網址（不用 API，沒有次數限制）；
    讀不到就列出全部標籤，挑版本號最大、不是 rc／beta 的那一個"""
    try:
        with urllib.request.urlopen(urllib.request.Request(f"https://github.com/{repo}/releases/latest", headers=UA), timeout=40) as r:
            tag = r.geturl().rsplit("/", 1)[-1]
        if tag and tag != "releases":
            return tag
    except Exception:  # noqa: BLE001
        pass
    r = subprocess.run(["git", "ls-remote", "--tags", "--refs", f"https://github.com/{repo}"], capture_output=True, text=True, timeout=60)
    tags = [line.rsplit("/", 1)[-1] for line in r.stdout.splitlines()]
    stable = [t for t in tags if re.fullmatch(r"[vV]?[0-9]+(\.[0-9]+)*", t)]
    if r.returncode != 0 or not stable:
        raise RuntimeError("讀不到標籤")
    return max(stable, key=version_key)


def check_shaders():
    print("【著色器】")
    base = shader_repo()
    same = 0
    for dp, _, files in sorted(os.walk(SHADER_DIR)):
        for name in sorted(files):
            if not name.endswith(".glsl"):
                continue
            path = os.path.join(dp, name)
            rel = os.path.relpath(path, SHADER_DIR).replace(os.sep, "/")
            try:
                up = get(base + rel)
            except Exception as e:  # noqa: BLE001
                print(f"  ？ {rel}：查不到（{e}）")
                failed.append(rel)
                continue
            with open(path, "rb") as f:
                cur = f.read()
            # 只有換行字元不同不算更新
            if up.replace(b"\r\n", b"\n") == cur.replace(b"\r\n", b"\n"):
                same += 1
                continue
            outdated.append(f"著色器 {rel}")
            if APPLY:
                with open(path, "wb") as f:
                    f.write(up)
                print(f"  ✔ {rel}：已換成上游版本")
            else:
                print(f"  ● {rel}：上游有更新")
    print(f"  其餘 {same} 個和上游相同")


def check_webview2():
    print("【WebView2 SDK（WebView2Loader.dll）】")
    text = read(WORKFLOW)
    cur = re.search(r'WEBVIEW2_VER: "([^"]+)"', text).group(1)
    try:
        new = nuget_latest("microsoft.web.webview2")
    except Exception as e:  # noqa: BLE001
        print(f"  ？ 查不到（{e}）")
        failed.append("WebView2")
        return
    if new == cur:
        print(f"  {cur}，已是最新")
        return
    outdated.append(f"WebView2 {cur} → {new}")
    if APPLY:
        with open(WORKFLOW, "w", encoding="utf-8", newline="") as f:
            f.write(text.replace(f'WEBVIEW2_VER: "{cur}"', f'WEBVIEW2_VER: "{new}"'))
        print(f"  ✔ {cur} → {new}（已改 release.yml）")
    else:
        print(f"  ● {cur} → {new}")


def check_cargo():
    print("【Rust 套件（Cargo.lock）】")
    cmd = ["cargo", "update"] + ([] if APPLY else ["--dry-run"])
    r = subprocess.run(cmd, cwd=ROOT, capture_output=True, text=True)
    ups = [line.strip() for line in r.stderr.splitlines() if line.strip().startswith(("Updating ", "Adding ", "Removing ")) and "crates.io index" not in line]
    if r.returncode != 0:
        print("  ？ cargo update 失敗")
        failed.append("cargo")
    elif not ups:
        print("  已是最新")
    else:
        outdated.append(f"Rust 套件 {len(ups)} 個")
        for u in ups:
            print(f"  {'✔' if APPLY else '●'} {u}")
        if APPLY:
            print("  → 換完請跑：cargo clippy --release --all-targets 和全部測試")


def check_fonts():
    print("【字型（tools/fonts.json）】")
    data = fetch_fonts.load_lock()
    for font in data["fonts"]:
        cur = font["tag"]
        try:
            new = github_latest_tag(font["repo"])
        except Exception as e:  # noqa: BLE001
            print(f"  ？ {font['name']}：查不到最新版（{e}）")
            failed.append(font["name"])
            continue
        if version_key(new) <= version_key(cur):
            print(f"  {font['name']} {cur}，已是最新")
            continue
        outdated.append(f"{font['name']} {cur} → {new}")
        if not APPLY:
            print(f"  ● {font['name']}：{cur} → {new}")
            continue
        # 新版的每個檔都抓得到才換（檔名規則變了就會抓不到，那種要人來看）
        hashes = []
        try:
            for entry in font["files"]:
                name = fetch_fonts.file_name(entry, new)
                blob = fetch_fonts.download(fetch_fonts.url_of(font, new, name))
                if len(blob) < 100_000:
                    raise RuntimeError(f"{name} 只有 {len(blob)} 位元組")
                hashes.append(hashlib.sha256(blob).hexdigest())
        except Exception as e:  # noqa: BLE001
            print(f"  ✘ {font['name']} {new}：新版的檔案抓不到（{e}），沒有換。檔名可能改了，請看發行頁後手動改 tools/fonts.json")
            failed.append(font["name"])
            continue
        # 文件裡帶版本號的寫法（例如「jf open 粉圓 1.1」）一起改
        old_v, new_v = fetch_fonts.ver_of(cur), fetch_fonts.ver_of(new)
        for rel in font.get("mention_files", []):
            path = os.path.join(ROOT, rel)
            # newline=""：照原樣讀寫，不動檔案原本的換行字元
            with open(path, encoding="utf-8", newline="") as f:
                text = f.read()
            done = text
            for m in font.get("mentions", []):
                done = done.replace(m.replace("{ver}", old_v), m.replace("{ver}", new_v))
            if done != text:
                with open(path, "w", encoding="utf-8", newline="") as f:
                    f.write(done)
                print(f"  ✔ {rel}：{old_v} → {new_v}")
        font["tag"] = new
        for entry, h in zip(font["files"], hashes):
            entry["sha256"] = h
        fetch_fonts.save_lock(data)
        print(f"  ✔ {font['name']}：{cur} → {new}（已改 tools/fonts.json）")
    # 字型檔補齊、舊版清掉，並核對預設設定引用的字型名稱（字型改版改了名稱會在這裡擋下來）
    bad = fetch_fonts.fetch(check_only=not APPLY, quiet=True)
    for line in bad:
        print(f"  ✘ {line}")
    if bad and not APPLY and all("mpv.conf" not in b for b in bad):
        print("  → 字型檔還沒下載：python3 tools/fetch_fonts.py")
    elif bad:
        failed.append("字型檔")
    else:
        print("  字型檔齊全，預設設定引用的字型名稱都對得上")


def report_only():
    print("【只回報，要人決定】")
    # 人聲分離用的 ONNX Runtime：使用時才下載，版本寫在 src/vocal.rs
    cur = re.search(r"onnxruntime\.directml/([0-9.]+)/", read(os.path.join(ROOT, "src", "vocal.rs")))
    try:
        new = nuget_latest("microsoft.ml.onnxruntime.directml")
        print(f"  ONNX Runtime DirectML：程式用 {cur.group(1) if cur else '?'}，最新 {new}" + ("" if cur and cur.group(1) == new else "（要實測過才能換）"))
    except Exception as e:  # noqa: BLE001
        print(f"  ONNX Runtime DirectML：查不到（{e}）")
    print("  libmpv、Vulkan 執行元件、yt-dlp：打包或使用當下抓最新版")


check_shaders()
check_webview2()
check_fonts()
check_cargo()
report_only()
print()
if failed:
    print(f"有 {len(failed)} 項查不到，請確認網路後再跑一次")
    sys.exit(2)
if outdated:
    print(("已更新：" if APPLY else "可以更新：") + "、".join(outdated))
    sys.exit(0 if APPLY else 1)
print("都是最新")
