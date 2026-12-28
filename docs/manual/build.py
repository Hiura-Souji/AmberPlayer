#!/usr/bin/env python3
"""把 pages/*.md 做成操作手冊 AmberPlayer.chm（正體中文）。
用法：python3 docs/manual/build.py [輸出檔]
需要：pip install markdown、chmcmd（Free Pascal 的 fp-utils；Windows 可改用 hhc.exe 編譯產生的 .hhp）
目錄和索引檔必須是 Big5（CHM 檢視器用系統編碼讀），網頁本身用 UTF-8。"""
import html, json, re, shutil, subprocess, sys
from pathlib import Path
import markdown

HERE = Path(__file__).resolve().parent
OUT = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else HERE.parents[1] / "AmberPlayer.chm"
WORK = HERE / "_build"
VER = re.search(r'^version = "(.+?)"', (HERE.parents[1] / "Cargo.toml").read_text(encoding="utf8"), re.M).group(1)
ORDER = [
    ("開始使用", "index install first layout"), ("播放", "play navigate playlist library private"), ("外觀", "theme acg custom"),
    ("畫質", "scene shader picture hw"), ("聲音", "audio music karaoke"), ("字幕", "sub sub2 danmaku aisub subtools"),
    ("網路", "url download bahamut lan cast rtsp"), ("工具", "shot"), ("設定", "prefs keys files"), ("說明", "faq about"),
]
ICON = {"開始使用": "▶", "播放": "⏯", "外觀": "◐", "畫質": "✦", "聲音": "♪", "字幕": "字", "網路": "◎", "工具": "✂", "設定": "⚙", "說明": "？"}
DESC = {"播放": "控制、跳轉、清單", "外觀": "主題、背景圖、控制列", "畫質": "情境模式、放大、補幀", "聲音": "歌詞、音效、消人聲",
        "字幕": "雙語、彈幕、AI 字幕", "網路": "網址、NAS、投放電視", "工具": "截圖、匯出片段", "設定": "偏好設定、快捷鍵", "說明": "常見問題、授權"}
CSS = """
html{background:#f6f3ee}
body{margin:0;font-family:"Microsoft JhengHei UI","Microsoft JhengHei","Noto Sans CJK TC",sans-serif;font-size:15px;line-height:1.75;color:#33302b;background:#f6f3ee}
.top{background:#2b2722;color:#d9cfc0;padding:13px 34px;font-size:13px;border-bottom:3px solid #f0a030}
.top a{color:#ffc56b;text-decoration:none}.top .r{float:right}
.page{max-width:860px;margin:22px auto 30px;padding:30px 42px 34px;background:#fff;border:1px solid #e6dfd3;border-radius:10px}
h1{margin:0 0 20px;font-size:28px;line-height:1.35;color:#231f1a;border-bottom:1px solid #eee6d9;padding-bottom:14px}
h2{margin:34px 0 10px;font-size:19px;color:#a85f00;padding-left:11px;border-left:4px solid #f0a030;line-height:1.35}
p{margin:10px 0}a{color:#b86a00}a:hover{color:#e08a00}
ul,ol{margin:10px 0;padding-left:26px}li{margin:5px 0}
table{border-collapse:collapse;width:100%;margin:14px 0;font-size:14px}
th{background:#fbf3e6;color:#7a4a08;text-align:left;font-weight:bold;padding:8px 12px;border:1px solid #ecdfc9}
td{padding:8px 12px;border:1px solid #eee7dc;vertical-align:top}
tr.e td{background:#fdfbf7}
code{font-family:Consolas,"Microsoft JhengHei UI",monospace;font-size:13px;background:#f5efe5;color:#7c4700;padding:1px 6px;border-radius:4px}
pre{background:#2b2722;color:#f3e9da;padding:14px 18px;border-radius:8px;line-height:1.6;overflow:auto}
pre code{background:none;color:#f3e9da;padding:0}
kbd{font-family:"Segoe UI","Microsoft JhengHei UI",sans-serif;font-size:12px;background:#fdfdfb;border:1px solid #cfc6b8;border-bottom:3px solid #bfb5a5;border-radius:5px;padding:1px 7px;color:#3a352d;white-space:nowrap}
.path{background:#fff4df;border:1px solid #f3dcb2;border-radius:5px;padding:1px 8px;color:#8a5200;font-size:14px}
.fig{margin:18px 0;text-align:center}.fig img{max-width:100%;border:1px solid #ddd5c8;border-radius:8px}
.fig div{font-size:13px;color:#8c8578;margin-top:5px}
.box{margin:16px 0;padding:11px 16px;border-radius:8px;border:1px solid;font-size:14px}
.box b.t{margin-right:8px}
.tip{background:#eef8f0;border-color:#c5e5cc;color:#25562f}.note{background:#eef4fb;border-color:#c8dbf0;color:#28486b}.warn{background:#fff1ee;border-color:#f3cdc4;color:#8a2f1c}
.nav{margin-top:36px;padding-top:16px;border-top:1px solid #eee6d9;font-size:14px;overflow:hidden}
.nav a{text-decoration:none}.nav .n{float:right}
.tiles{margin:20px -6px 6px;font-size:0}
.tile{display:inline-block;width:33.33%;box-sizing:border-box;padding:6px;vertical-align:top}
.tile a{display:block;border:1px solid #eadfcc;border-radius:9px;background:#fdfaf4;padding:12px 14px;text-decoration:none;color:#33302b;font-size:15px}
.tile a:hover{border-color:#f0a030;background:#fff6e6}
.tile i{float:left;font-style:normal;width:36px;height:36px;line-height:36px;text-align:center;background:#f0a030;color:#fff;border-radius:8px;margin-right:12px;font-size:17px;font-family:"Segoe UI Symbol","Microsoft JhengHei UI",sans-serif}
.tile b{display:block;line-height:19px}.tile span{font-size:12px;color:#8c8578;line-height:17px}
#q{width:100%;box-sizing:border-box;font-size:17px;padding:10px 14px;border:2px solid #f0a030;border-radius:8px;font-family:inherit}
.hit{padding:11px 0;border-bottom:1px solid #f0e9de}.hit a{font-size:16px;text-decoration:none}.hit p{margin:2px 0;font-size:13px;color:#777064}.hit em{font-style:normal;background:#ffe2ad;color:#5b3600}
"""

pages = {}
for sec, names in ORDER:
    for n in names.split():
        src = (HERE / "pages" / f"{n}.md").read_text(encoding="utf8")
        pages[n] = {"sec": sec, "src": src, "title": re.search(r"^# (.+)$", src, re.M).group(1)}
extra = {p.stem for p in (HERE / "pages").glob("*.md")} - set(pages)
assert not extra, f"沒有放進目錄的頁面：{extra}"

used, missing = set(), []
def img(m):
    f = HERE / "img" / f"{m.group(2)}.png"
    if not f.exists():
        missing.append(f"{m.group(2)}.png")
        return ""
    used.add(f)
    return f'<div class="fig"><img src="img/{f.name}" alt="{m.group(1)}"><div>{m.group(1)}</div></div>'

def link(m):
    n = m.group(2)
    if "://" in n:
        return f'<a href="{n}" target="_blank">{m.group(1)}</a>'
    assert n in pages, f"連結的頁面不存在：{n}"
    return f'<a href="{n}.html">{m.group(1)}</a>'

def convert(n):
    s = pages[n]["src"].split("\n", 2)[2]          # 去掉標題和「> 章節」
    fences = []
    s = re.sub(r"```\n(.*?)```", lambda m: fences.append(m.group(1)) or f"\n@@{len(fences)-1}@@\n", s, flags=re.S)
    s = re.sub(r"!\[(.*?)\]\((\w+)\)", img, s)
    s = re.sub(r"(?<!!)\[([^\[\]]+)\]\(([^)]+)\)", link, s)
    s = re.sub(r"\[\[(.+?)\]\]", lambda m: "<kbd>" + html.escape(m.group(1).replace("+", " + ")) + "</kbd>", s)
    s = re.sub(r"«(.+?)»", r'<span class="path">\1</span>', s)
    for k, t in (("tip", "小技巧"), ("note", "說明"), ("warn", "注意")):
        s = re.sub(rf"^!{k} (.+)$", lambda m: f'<div class="box {k}" markdown="span"><b class="t">{t}</b>{m.group(1)}</div>', s, flags=re.M)
    h = markdown.markdown(s, extensions=["tables", "md_in_html", "sane_lists"])
    for i, f in enumerate(fences):
        h = h.replace(f"<p>@@{i}@@</p>", f"<pre><code>{html.escape(f.rstrip())}</code></pre>")
    c = [0]
    def h2(m):
        c[0] += 1
        return f'<h2 id="s{c[0]}">{m.group(1)}</h2>'
    h = re.sub(r"<h2>(.*?)</h2>", h2, h)
    # 表格隔行底色（舊版檢視器不支援 nth-child）
    def zebra(m):
        k = [0]
        def tr(_):
            k[0] += 1
            return '<tr class="e">' if k[0] % 2 == 0 else "<tr>"
        return re.sub(r"<tr>", tr, m.group(0))
    h = re.sub(r"<tbody>.*?</tbody>", zebra, h, flags=re.S)
    left = re.findall(r"«|»|\[\[|\]\]|@@|^!\w+ ", re.sub(r"<pre>.*?</pre>", "", h, flags=re.S), re.M)
    assert not left, f"{n}：有沒轉換的標記 {left}"
    return h

def shell(title, sec, body, nav=""):
    crumb = f'<a href="index.html">琥珀影音 操作手冊</a>' + (f"　›　{sec}" if sec else "")
    return (f'<!DOCTYPE html>\n<html lang="zh-TW"><head><meta http-equiv="Content-Type" content="text/html; charset=utf-8">'
            f'<meta http-equiv="X-UA-Compatible" content="IE=edge"><title>{html.escape(title)}</title>'
            f'<link rel="stylesheet" type="text/css" href="style.css"></head><body>'
            f'<div class="top"><span class="r"><a href="search.html">搜尋手冊</a></span>{crumb}</div>'
            f'<div class="page"><h1>{html.escape(title)}</h1>{body}{nav}</div></body></html>')

shutil.rmtree(WORK, ignore_errors=True)
(WORK / "img").mkdir(parents=True)
(WORK / "style.css").write_text(CSS, encoding="utf8")
names, index = list(pages), []
for i, n in enumerate(names):
    p = pages[n]
    body = p["html"] = convert(n)
    if n == "index":
        tiles = "".join(f'<div class="tile"><a href="{ns.split()[0]}.html"><i>{ICON[s]}</i><b>{s}</b><span>{DESC[s]}</span></a></div>' for s, ns in ORDER[1:])
        body = body.replace('<h2 id="s2">', f'<div class="tiles">{tiles}</div><h2 id="s2">', 1)
    prev = f'<a href="{names[i-1]}.html">‹ {pages[names[i-1]]["title"]}</a>' if i else ""
    nxt = f'<a class="n" href="{names[i+1]}.html">{pages[names[i+1]]["title"]} ›</a>' if i + 1 < len(names) else ""
    (WORK / f"{n}.html").write_text(shell(p["title"], p["sec"], body, f'<div class="nav">{nxt}{prev}</div>'), encoding="utf-8-sig")
    p["h2"] = [(a, html.unescape(re.sub("<.*?>", "", t))) for a, t in re.findall(r'<h2 id="(s\d+)">(.*?)</h2>', p["html"])]
    # 搜尋用：每個小節一筆
    parts = re.split(r'<h2 id="(s\d+)">(.*?)</h2>', p["html"])
    txt = lambda h: re.sub(r"\s+", " ", html.unescape(re.sub("<.*?>", " ", h))).strip()
    index.append([n, "", p["title"], "", txt(parts[0])])
    for a, t, b in zip(parts[1::3], parts[2::3], parts[3::3]):
        index.append([n, a, p["title"], txt(t), txt(b)])
for f in used:
    shutil.copy(f, WORK / "img" / f.name)

# ASCII 跳脫，不受檢視器編碼影響；語法用 ES5（檢視器是舊的 IE 核心）
(WORK / "search.js").write_text("var D=" + json.dumps(index, ensure_ascii=True) + r""";
function esc(s){return s.replace(/&/g,'&amp;').replace(/</g,'&lt;');}
function mark(s,ws){var o=esc(s);for(var i=0;i<ws.length;i++){var w=esc(ws[i]).replace(/[.*+?^${}()|[\]\\]/g,'\\$&');o=o.replace(new RegExp('('+w+')(?![^<]*>)','gi'),'<em>$1</em>');}return o;}
function go(){var q=document.getElementById('q').value.toLowerCase().replace(/^\s+|\s+$/g,''),o=document.getElementById('r');
if(!q){o.innerHTML='';return;}var ws=q.split(/\s+/),h=[];
for(var i=0;i<D.length;i++){var d=D[i],t=(d[2]+' '+d[3]).toLowerCase(),b=d[4].toLowerCase(),s=0;
for(var j=0;j<ws.length;j++){if(t.indexOf(ws[j])>=0)s+=10;else if(b.indexOf(ws[j])>=0)s+=1;else{s=0;break;}}
if(s)h.push([s,d]);}
h.sort(function(a,b){return b[0]-a[0];});
var x=h.length?'':'<p>\u627e\u4e0d\u5230\u7b26\u5408\u7684\u5167\u5bb9\uff0c\u63db\u500b\u95dc\u9375\u5b57\u8a66\u8a66\u3002</p>';
for(i=0;i<h.length&&i<40;i++){d=h[i][1];var p=d[4].toLowerCase().indexOf(ws[0]),st=Math.max(0,p-30);
x+='<div class="hit"><a onclick="keep()" href="'+d[0]+'.html'+(d[1]?'#'+d[1]:'')+'">'+mark(d[2]+(d[3]?' \u203a '+d[3]:''),ws)+'</a><p>'+(st?'\u2026':'')+mark(d[4].substr(st,110),ws)+'</p></div>';}
o.innerHTML=x;}
function keep(){try{location.hash='q='+encodeURIComponent(document.getElementById('q').value);}catch(e){}return true;}
window.onload=function(){var q=document.getElementById('q');q.onkeyup=go;
var m=/[#&]q=(.*)$/.exec(location.href);if(m){try{q.value=decodeURIComponent(m[1]);}catch(e){}go();}q.focus();};
""", encoding="ascii")
(WORK / "search.html").write_text(shell("搜尋手冊", "", '<p>輸入關鍵字，用空白分開可以縮小範圍，例如「字幕 延遲」。</p><input id="q" type="text"><div id="r"></div><script type="text/javascript" src="search.js"></script>'), encoding="utf-8-sig")

def obj(name, local, icon=None):
    x = f'<LI><OBJECT type="text/sitemap"><param name="Name" value="{html.escape(name)}">'
    if local:
        x += f'<param name="Local" value="{local}">'
    if icon:
        x += f'<param name="ImageNumber" value="{icon}">'
    return x + "</OBJECT>\n"
HEAD = '<!DOCTYPE HTML PUBLIC "-//IETF//DTD HTML//EN">\n<HTML><HEAD></HEAD><BODY>\n'
hhc = HEAD + '<OBJECT type="text/site properties"><param name="Window Styles" value="0x800025"></OBJECT>\n<UL>\n'
hhc += obj("搜尋手冊", "search.html", 11)
for sec, ns in ORDER:
    ns = ns.split()
    # 章節不指定網頁：和第一頁重複的話，目錄同步時會停在章節這一層
    hhc += obj(sec, None, 1) + "<UL>\n"
    for n in ns:
        hhc += obj(pages[n]["title"], f"{n}.html", 11)
    hhc += "</UL>\n"
hhc += "</UL>\n</BODY></HTML>\n"
keys = {}
for n, p in pages.items():
    keys.setdefault(p["title"], f"{n}.html")
    for a, t in p["h2"]:
        keys.setdefault(t if t not in keys else f'{t}（{p["title"]}）', f"{n}.html#{a}")
hhk = HEAD + "<UL>\n" + "".join(obj(k, v) for k, v in sorted(keys.items(), key=lambda x: x[0].encode("cp950", "replace"))) + "</UL>\n</BODY></HTML>\n"
files = sorted(str(f.relative_to(WORK)).replace("/", "\\") for f in WORK.rglob("*") if f.is_file())
title = f"琥珀影音 操作手冊 v{VER}"
# 視窗屬性 0x53120：0x10000 選單列（檔案、編輯、檢視、移至、說明）、0x100 左側目錄跟著內容同步、
#   0x1000 我的最愛、0x20 三窗格、0x40000 記住視窗位置。不開內建全文搜尋（中文搜不到）
# 工具列 0x10386e：隱藏、上一頁、下一頁、重新整理、首頁、找出、選項、列印、字型
hhp = f"""[OPTIONS]
Compatibility=1.1 or later
Compiled file=manual.chm
Contents file=toc.hhc
Index file=index.hhk
Default topic=index.html
Default Window=main
Display compile progress=No
Full-text search=No
Binary Index=No
Binary TOC=No
Language=0x404 中文 (繁體，台灣)
Title={title}

[WINDOWS]
main="{title}","toc.hhc","index.hhk","index.html","index.html",,,,,0x53120,330,0x10386e,[100,60,1240,860],,,,,,,0

[FILES]
""" + "\n".join(files) + "\n"
for name, text in (("toc.hhc", hhc), ("index.hhk", hhk), ("manual.hhp", hhp)):
    (WORK / name).write_bytes(text.replace("\n", "\r\n").encode("cp950"))   # 有 Big5 沒有的字會直接報錯
print(f"{len(pages)} 頁、{len(used)} 張圖、索引 {len(keys)} 筆")
if missing:
    print("缺圖：", " ".join(sorted(set(missing))))
if shutil.which("chmcmd"):
    r = subprocess.run(["chmcmd", "--no-html-scan", "manual.hhp"], cwd=WORK, capture_output=True)
    chm = WORK / "manual.chm"
    if not chm.exists():
        sys.exit((r.stdout + r.stderr).decode("utf8", "replace")[-3000:])
    shutil.copy(chm, OUT)
    print(OUT, OUT.stat().st_size)
