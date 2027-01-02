#!/usr/bin/env python3
"""從 pages/*.md（正體中文）產生 pages.zh-CN/*.md（简体中文）。
用法：python3 docs/manual/make_zh_cn.py      需要：pip install opencc
OpenCC 轉完再用下面的對照表改成大陸用語，最後比對選單名稱和 res/lang/zh-CN.ini 是否一致
（列出不一致的，補進 LABEL 或對照表後重跑）。改了 pages/ 之後要重跑一次。"""
import re, sys
from pathlib import Path
import opencc

HERE = Path(__file__).resolve().parent
LANG = HERE.parents[1] / "res" / "lang"
OUT = HERE / "pages.zh-CN"

# 轉換後的用語修正（先長後短）
FIX = [
    ("暂存盘", "临时文件"),
    ("控制项", "控件"), ("夏日祭典", "夏日祭"),
    ("缺省", "默认"), ("接口", "界面"), ("截屏", "截图"), ("拷贝", "复制"), ("高端画面", "高级画面"), ("下载高端", "下载高级"),
    ("64 比特", "64 位"), ("文件总管", "资源管理器"), ("资源回收筒", "回收站"), ("插件字幕", "外挂字幕"), ("插件", "外挂"),
    ("媒体柜", "媒体库"), ("运行阶段", "运行时"), ("可转散发套件", "可再发行程序包"), ("系统管理员", "管理员"),
    ("压缩档", "压缩包"), ("自订", "自定义"), ("侦测", "检测"), ("套用", "应用"), ("影集", "剧集"), ("全屏幕", "全屏"), ("字级", "字号"),
    ("内置显卡", "核显"), ("内显", "核显"), ("更新率", "刷新率"), ("音效设置", "声音设置"),
    ("网络摄影机", "网络摄像头"), ("监视器", "监控"), ("摄影机", "摄像头"),
    ("标题列", "标题栏"), ("工具列", "工具栏"), ("控制列", "控制栏"), ("进度列", "进度条"), ("清单", "列表"),
    ("转档", "转码"), ("原档", "原文件"), ("单档循环", "单文件循环"), ("设置档与文件夹", "配置文件与文件夹"), ("设置档", "配置文件"),
    ("设置文件夹", "配置文件夹"), ("存档立即生效", "保存后立即生效"), ("存档后立即生效", "保存后立即生效"), ("存档", "保存"),
    ("程式", "程序"), ("帐号", "账号"), ("高品质", "高质量"), ("即时", "实时"), ("笔电", "笔记本电脑"),
    ("聊天室重播", "聊天回放"), ("区网", "局域网"), ("语音辨识", "语音识别"), ("辨识", "识别"),
    ("逐格播放", "逐帧播放"), ("下一格", "下一帧"), ("上一格", "上一帧"), ("一格画面", "一帧画面"), ("最后一格", "最后一帧"),
    ("快转", "快进"), ("倒转", "快退"), ("倒退", "快退"), ("置中", "居中"), ("版型", "布局"),
    ("逐字跑色", "逐字上色"), ("歌词跑色", "歌词逐字上色"), ("也跑色", "也逐字上色"), ("才跑色", "才逐字上色"), ("不跑色", "不逐字上色"),
    ("估算着跑", "估算着上色"), ("原始码", "源代码"), ("开源专案", "开源项目"), ("拖曳", "拖动"),
    ("锐利化", "锐化"), ("中阶显卡", "中端显卡"), ("中阶卡", "中端卡"), ("等化器", "均衡器"), ("按两下", "双击"), ("点两下", "双击"),
    ("登录数据", "登录信息"), ("超解析", "超分辨率"), ("每秒约 5 张", "每秒约 5 帧"), ("厂牌", "厂商"), ("布景主题", "主题"), ("系统需求", "系统要求"),
    ("滑鼠", "鼠标"), ("萤幕", "屏幕"), ("缩图", "缩略图"), ("汇出", "导出"), ("汇入", "导入"), ("智慧", "智能"),
    ("线上", "在线"), ("光碟", "光盘"), ("随身碟", "U 盘"), ("硬碟", "硬盘"),
    ("扩大机", "功放"), ("喇叭", "音箱"),
    ("数字签章", "数字签名"), ("其他信息 › 仍要运行", "更多信息 › 仍要运行"), ("Windows 已保护您的电脑", "Windows 已保护你的电脑"),
    ("解除封锁", "解除锁定"), ("选「内容」", "选「属性」"), ("授权", "许可"),
    ("花屏或当机", "花屏或崩溃"), ("当机", "崩溃"), ("画面花掉", "画面花屏"),
    ("包装", "封装"), ("丢到", "投到"), ("跑不动", "带不动"),
    ("讯息", "消息"), ("通讯软件", "聊天软件"), ("剪贴簿", "剪贴板"), ("相片", "照片"),
    ("捷径", "快捷方式"), ("预设", "默认"), ("默认组合", "预设组合"), ("8 种默认色", "8 种预设色"), ("默认色", "预设色"),
    ("文本", "文字"), ("文字编码", "文本编码"), ("纯文字档", "纯文本文件"), ("纯文字文件", "纯文本文件"),
    ("档名", "文件名"), ("范例主题.ini", "範例主題.ini"), ("「歌词」子文件夹", "「歌詞」子文件夹"),
    ("符合的", "匹配的"), ("支援", "支持"), ("回报", "反馈"), ("当掉", "崩溃"),
    ("存盘后立即生效", "保存后立即生效"), ("存盘立即生效", "保存后立即生效"), ("存盘", "保存"), ("纪录", "记录"), ("访客身分", "访客身份"),
    ("连网查数据", "联网查资料"), ("标准两列", "标准两排"), ("范例、预告", "样片、预告"), ("渐层", "渐变"), ("别台电脑", "别的电脑"),
    ("并成一格剧集", "合并成一格剧集"), ("并成同一部剧集", "合并成同一部剧集"), ("鼠标的上一页键", "鼠标的后退键"),
    ("身分", "身份"), ("隐藏顶端", "隐藏顶部"), ("单字", "单词"), ("复原", "还原"), ("背景下载", "后台下载"), ("演出者", "歌手"), ("开片时", "打开视频时"),
    ("原代码", "源代码"), ("通信软件", "聊天软件"), ("到U盘", "到 U 盘"), (" QR Code", "二维码"), ("「依顺序下载」", "「按顺序下载」"),
    ("被 Windows 封锁", "被 Windows 阻止"), ("风格外框", "风格边框"),
    ("高端", "高级"), ("一样直觉", "一样直观"), ("产生", "生成"), ("品质", "质量"), ("跳出一个窗口", "弹出一个窗口"), ("橘色", "橙色"),
    ("「倒数」", "「倒计时」"), ("关键影格", "关键帧"), ("掉格", "掉帧"), ("相邻画格", "相邻帧"), ("画格", "帧"), ("杂讯", "噪点"),
    ("低流量", "低码率"), ("减少顿挫", "减少卡顿"), ("下载运行程序和模型", "下载程序和模型"), ("屏蔽关键字", "屏蔽关键词"),
    # 上面把「接口」都換成「界面」（還原 OpenCC 換錯的「介面」）；這一個真的是程式接口，換回來
    ("AI 操作界面", "AI 操作接口"),
]
# 轉換後仍對不上介面文字的選單名稱：正體原文 → 简体介面文字
LABEL = {"登入 巴哈姆特動畫瘋": "登录 巴哈姆特动画疯", "字幕放大／縮小": "字幕放大／缩小"}

def ui(name):
    d, sec = {}, None
    for line in (LANG / f"{name}.ini").read_text(encoding="utf8").split("\n"):
        if line.startswith("["):
            sec = line.strip()[1:-1]
        elif sec == "ui" and "=" in line and not line.startswith(";"):
            k, v = line.split("=", 1)
            d[k] = v.strip()
    return d

def norm(s):
    s = s.split("\\t")[0]
    s = re.sub(r"\(&\w\)", "", s).replace("&&", "\x00").replace("&", "").replace("\x00", "&")
    return re.sub(r"(…|\.\.\.)$", "", s.strip()).strip()

cc = opencc.OpenCC("tw2sp")
def conv(s):
    keep = []
    def protect(m):
        keep.append(m.group(0))
        return f"\ue000{len(keep) - 1}\ue001"
    for pat in (r"```\n.*?```", r"`[^`\n]+`", r"\]\([^)]+\)", r"格雷資訊"):
        s = re.sub(pat, protect, s, flags=re.S)
    s = cc.convert(s)
    for a, b in FIX:
        s = s.replace(a, b)
    s = re.sub(r"(?<![文存])档", "文件", s)          # 其餘的「档」＝文件
    for _ in range(3):
        s = re.sub("\ue000(\\d+)\ue001", lambda m: keep[int(m.group(1))], s)
    return s

tw, cn = ui("zh-TW"), ui("zh-CN")
rev = {}
for k, v in tw.items():
    rev.setdefault(norm(v), []).append(k)

def label_for(term, prefer=""):
    """正體的選單名稱 → 简体介面上的名稱（找不到回傳 None）。prefer＝優先找的鍵值開頭"""
    if term in LABEL:
        return LABEL[term]
    ks = rev.get(norm(term), [])
    ks = [k for k in ks if k.startswith(prefer)] or ks
    if ks:
        got = conv(term)
        cands = [norm(cn.get(k, "")) for k in ks]
        return got if got in cands and not prefer else cands[0]
    # 手冊常只寫選單名稱的前半（省略括號裡的說明）
    hit = [k for k, v in tw.items() if norm(v).startswith(term + "（")]
    if hit:
        return norm(cn.get(hit[0], "")).split("（")[0]
    return None

# 各頁另外要改的地方（表格裡的分頁名稱等）
PAGE_FIX = {
    "hw": [("变更分辨率 › 使用 NVIDIA 色彩设置 › 输出色彩深度", "更改分辨率 › 使用 NVIDIA 颜色设置 › 输出颜色深度"), ("显示器 › 色彩深度", "显示器 › 颜色深度")],
    "custom": [("名稱=我的主題", "name=我的主题"), ("## 取得更多主题", "## 获取更多主题"), ("![取得更多主题：", "![获取更多主题：")],
    "prefs": [("| 一般 | | 语言", "| 常规 | | 语言"), ("；外框、", "；边框、")],
    "rtsp": [("rtsp://帳號:密碼@192.168.1.50:554/路徑", "rtsp://账号:密码@192.168.1.50:554/路径")],
    "index": [("表示按右键后依序点击。", "表示按右键后依次点击。截图是繁体中文界面，各语言的布局相同。")],
}

OUT.mkdir(exist_ok=True)
bad = 0
for f in sorted((HERE / "pages").glob("*.md")):
    src = f.read_text(encoding="utf8")
    out = conv(src)
    # 選單路徑：一段一段換成介面上的名稱
    for path in dict.fromkeys(re.findall(r"«(.+?)»", src)):
        segs = [x.strip() for x in path.split(" › ")]
        want = []
        for i, seg in enumerate(segs):
            lab = label_for(seg, "pf.page." if i == 1 and segs[0] == "偏好設定" else "")
            if lab is None:
                lab = conv(seg)
                if seg not in ("右鍵",) and not any(norm(v).startswith(seg) for v in tw.values()):
                    bad += 1
                    print(f"{f.stem}: «{path}» 的「{seg}」在介面文字裡找不到")
            want.append(lab)
        a, b = "«" + conv(path) + "»", "«" + " › ".join(want) + "»"
        if a != b:
            assert a in out, (f.stem, a)
            out = out.replace(a, b)
    # 引號裡的按鈕、選項名稱
    for q in dict.fromkeys(re.findall(r"「(.+?)」", src)):
        segs = [x.strip() for x in q.split(" › ")]
        labs = [label_for(x) for x in segs]
        if all(x is None for x in labs):
            continue
        a = "「" + conv(q) + "」"
        b = "「" + " › ".join(l if l is not None else conv(x) for l, x in zip(labs, segs)) + "」"
        if a != b:
            assert a in out, (f.stem, a)
            out = out.replace(a, b)
    for a, b in PAGE_FIX.get(f.stem, []):
        assert a in out, (f.stem, a)
        out = out.replace(a, b)
    (OUT / f.name).write_text(out, encoding="utf8")
left = sorted({c for f in OUT.glob("*.md") for c in re.sub(r"```.*?```|`[^`\n]+`", "", f.read_text(encoding="utf8").replace("格雷資訊", ""), flags=re.S) if c in "檔體資訊錄網頁設說選單軌響"})
print(f"{len(list(OUT.glob('*.md')))} 頁；選單名稱找不到 {bad} 處；殘留正體字：{''.join(left) or '無'}")
sys.exit(1 if bad else 0)
