"""由 README 產生離線使用說明 res/help*.html（程式內嵌，F1 搜尋與選單「使用說明」開啟）。

四種語言各一份：README.md → help.html、README.zh-CN.md → help.zh-CN.html、
README.en.md → help.en.html、README.ja.md → help.ja.html，程式依介面語言開啟。
只保留給使用者看的章節（拿掉編譯、原始碼結構等開發者內容），加上目錄與搜尋。
修改 README 後執行：python tools/make_help.py
需要：pip install markdown
"""

import base64
import html
import re
from pathlib import Path

import markdown

ROOT = Path(__file__).resolve().parent.parent
SKIP = ("從原始碼編譯", "原始碼結構")
# 檔名後綴 → 頁面上的文字
LANGS = {
    "": dict(lang="zh-Hant", font='"Microsoft JhengHei UI","Segoe UI"', title="琥珀影音 使用說明", ph="搜尋說明，例如：字幕、消人聲、HDR…",
             none="找不到相關說明。可以換個關鍵字，或回到播放器按 F1 搜尋功能。", count="' 個段落'"),
    ".zh-CN": dict(lang="zh-Hans", font='"Microsoft YaHei UI","Segoe UI"', title="琥珀影音 使用说明", ph="搜索说明，例如：字幕、消人声、HDR…",
                   none="找不到相关说明。可以换个关键字，或回到播放器按 F1 搜索功能。", count="' 个段落'"),
    ".en": dict(lang="en", font='"Segoe UI"', title="Amber Player User Guide", ph="Search the guide, e.g. subtitles, vocal removal, HDR…",
                none="Nothing matches. Try another keyword, or go back to the player and press F1 to search commands.", count="' section(s)'"),
    ".ja": dict(lang="ja", font='"Yu Gothic UI","Meiryo UI","Segoe UI"', title="Amber Player 使い方", ph="使い方を検索（例：字幕、ボーカル除去、HDR…）",
                none="該当する説明が見つかりません。別のキーワードで試すか、プレーヤーに戻って F1 で機能を検索してください。", count="' 件'"),
}


def build(suffix, t):
    md = (ROOT / f"README{suffix}.md").read_text(encoding="utf-8")
    # 拿掉開頭的 HTML 標題區與註解，改用說明頁自己的標題
    md = re.sub(r"<!--.*?-->", "", md, flags=re.S)
    md = re.sub(r"\A.*?^---\s*$", "", md, count=1, flags=re.S | re.M)
    # 依二級標題切段，略過開發者章節
    parts = re.split(r"(?m)^(?=## )", md)
    keep = [p for p in parts if not any(p.startswith("## " + s) for s in SKIP)]
    md = "".join(keep)
    md = md.replace("../../releases", "https://github.com/Hiura-Souji/AmberPlayer/releases")
    md = md.replace("(LICENSE)", "(https://github.com/Hiura-Souji/AmberPlayer/blob/main/LICENSE)")
    body = markdown.markdown(md, extensions=["tables", "fenced_code", "toc", "sane_lists"])
    # 目錄：h2／h3
    toc = []
    for lvl, hid, text in re.findall(r'<h([23]) id="([^"]+)">(.*?)</h\1>', body):
        tt = re.sub(r"<[^>]+>", "", text)
        toc.append(f'<a class="l{lvl}" href="#{hid}">{tt}</a>')
    icon = base64.b64encode((ROOT / "docs" / "icon.png").read_bytes()).decode()
    page = TEMPLATE.replace("{{ICON}}", icon).replace("{{TOC}}", "\n".join(toc)).replace("{{BODY}}", body)
    for k, v in (("LANG", t["lang"]), ("FONT", t["font"]), ("TITLE", html.escape(t["title"])), ("PH", html.escape(t["ph"], quote=True)),
                 ("NONE", html.escape(t["none"])), ("COUNT", t["count"])):
        assert "{{" + k + "}}" in page, k
        page = page.replace("{{" + k + "}}", v)
    assert "{{" not in page.split("<main", 1)[0], "樣板還有沒填的欄位"
    out = ROOT / "res" / f"help{suffix}.html"
    out.write_text(page, encoding="utf-8")
    print(f"{out}  {len(page) // 1024} KB，目錄 {len(toc)} 項")


def main():
    for suffix, t in LANGS.items():
        build(suffix, t)


TEMPLATE = """<!DOCTYPE html>
<html lang="{{LANG}}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{{TITLE}}</title>
<style>
:root { --bg:#fbfaf8; --fg:#24221f; --dim:#6f6a63; --card:#ffffff; --line:#e7e2da; --accent:#d97a0b; --mark:#ffe2a8; }
@media (prefers-color-scheme: dark) {
  :root { --bg:#1c1c1f; --fg:#e4e4e8; --dim:#9a9aa2; --card:#25252a; --line:#34343a; --accent:#f5a623; --mark:#6b4a12; }
}
* { box-sizing: border-box; }
body { margin:0; font-family:{{FONT}},sans-serif; background:var(--bg); color:var(--fg); line-height:1.7; }
header { position:sticky; top:0; z-index:2; display:flex; align-items:center; gap:14px; padding:12px 24px; background:var(--card); border-bottom:1px solid var(--line); }
header img { width:36px; height:36px; }
header h1 { font-size:20px; margin:0; white-space:nowrap; }
#q { flex:1; max-width:460px; margin-left:auto; padding:8px 14px; font-size:15px; border:1px solid var(--line); border-radius:20px; background:var(--bg); color:var(--fg); outline:none; }
#q:focus { border-color:var(--accent); }
#count { color:var(--dim); font-size:13px; min-width:70px; }
.wrap { display:flex; }
nav { position:sticky; top:61px; height:calc(100vh - 61px); overflow:auto; width:250px; flex:none; padding:16px 8px 40px 16px; border-right:1px solid var(--line); }
nav a { display:block; padding:3px 8px; border-radius:6px; color:var(--fg); text-decoration:none; font-size:14px; }
nav a.l3 { padding-left:22px; color:var(--dim); font-size:13px; }
nav a:hover, nav a.on { background:var(--line); }
main { flex:1; min-width:0; max-width:940px; padding:8px 40px 80px; }
h2 { margin-top:36px; padding-bottom:6px; border-bottom:2px solid var(--accent); scroll-margin-top:72px; }
h3 { margin-top:26px; color:var(--accent); scroll-margin-top:72px; }
a { color:var(--accent); }
table { border-collapse:collapse; width:100%; margin:12px 0; font-size:14px; background:var(--card); }
th, td { border:1px solid var(--line); padding:6px 10px; text-align:left; vertical-align:top; }
th { background:var(--line); }
code { background:var(--line); padding:1px 5px; border-radius:4px; font-family:Consolas,monospace; font-size:90%; }
pre { background:var(--card); border:1px solid var(--line); padding:12px; border-radius:8px; overflow:auto; }
pre code { background:none; padding:0; }
mark { background:var(--mark); color:inherit; border-radius:3px; }
.hide { display:none; }
#none { display:none; padding:40px 0; color:var(--dim); }
@media (max-width: 800px) { nav { display:none; } main { padding:8px 16px 60px; } }
</style>
</head>
<body>
<header>
  <img src="data:image/png;base64,{{ICON}}" alt="">
  <h1>{{TITLE}}</h1>
  <input id="q" type="search" placeholder="{{PH}}" autofocus>
  <span id="count"></span>
</header>
<div class="wrap">
<nav id="toc">
{{TOC}}
</nav>
<main id="doc">
{{BODY}}
<p id="none">{{NONE}}</p>
</main>
</div>
<script>
// 依 h2 分段：搜尋時只顯示有符合的段落，並標出關鍵字
const doc = document.getElementById('doc');
const sections = [];
let cur = null;
// 以 h2／h3 分段；h3 小節記住所屬的 h2，小節符合時大標題也一起顯示
let h2 = null;
for (const el of Array.from(doc.children)) {
  if (el.id === 'none') continue;
  if (el.tagName === 'H2') { h2 = el; cur = { els: [el], parent: null }; sections.push(cur); continue; }
  if (el.tagName === 'H3' || !cur) { cur = { els: [], parent: h2 }; sections.push(cur); }
  cur.els.push(el);
}
const orig = new Map();
sections.forEach(s => s.els.forEach(e => orig.set(e, e.innerHTML)));
function esc(s) { return s.replace(/[.*+?^${}()|[\\]\\\\]/g, '\\\\$&'); }
function run(q) {
  q = q.trim();
  const words = q.split(/\\s+/).filter(Boolean);
  let shown = 0;
  sections.forEach(s => {
    s.els.forEach(e => e.innerHTML = orig.get(e));
    const text = s.els.map(e => e.textContent).join(' ').toLowerCase();
    const ok = words.every(w => text.includes(w.toLowerCase()));
    s.els.forEach(e => e.classList.toggle('hide', !ok));
    if (ok) {
      shown++;
      if (words.length) {
        const re = new RegExp('(' + words.map(esc).join('|') + ')', 'gi');
        s.els.forEach(e => {
          const walk = n => {
            if (n.nodeType === 3) {
              if (re.test(n.data)) {
                const span = document.createElement('span');
                span.innerHTML = n.data.replace(/[&<>]/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;'}[c])).replace(re, '<mark>$1</mark>');
                n.replaceWith(span);
              }
              re.lastIndex = 0;
            } else if (n.nodeType === 1 && n.tagName !== 'MARK') {
              Array.from(n.childNodes).forEach(walk);
            }
          };
          walk(e);
        });
      }
    }
  });
  // 有小節符合時，所屬的大標題也要顯示
  sections.forEach(s => { if (s.parent && !s.els[0].classList.contains('hide') && words.length) s.parent.classList.remove('hide'); });
  document.getElementById('none').style.display = shown ? 'none' : 'block';
  document.getElementById('count').textContent = q ? shown + {{COUNT}} : '';
  if (q) { const m = doc.querySelector('mark'); if (m) m.scrollIntoView({ block: 'center' }); }
}
const box = document.getElementById('q');
box.addEventListener('input', () => run(box.value));
// 播放器傳來的關鍵字：help.html#q=字幕
function fromHash() {
  const m = location.hash.match(/^#q=(.*)$/);
  if (m) { box.value = decodeURIComponent(m[1]); run(box.value); }
}
// 播放器開啟時直接寫進頁面的關鍵字（Windows 開本機網頁會丟掉 #）
if (window.AMBER_Q) { box.value = window.AMBER_Q; run(box.value); }
fromHash();
addEventListener('hashchange', fromHash);
// 目錄跟著捲動標示目前章節
const links = Array.from(document.querySelectorAll('#toc a'));
const heads = links.map(a => document.getElementById(a.getAttribute('href').slice(1)));
addEventListener('scroll', () => {
  let i = heads.findIndex(h => h && h.getBoundingClientRect().top > 90) - 1;
  if (i < 0) i = heads.length - 1;
  links.forEach((a, j) => a.classList.toggle('on', j === i));
});
</script>
</body>
</html>
"""

if __name__ == "__main__":
    main()
