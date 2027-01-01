-- 顯示一些播放統計資訊

-- 使用方式與設定請參考 readme：
-- https://github.com/Argon-/mpv-stats

-- 注意：並非所有屬性在任何時候都可用，因此有些項目有時不會顯示
-- 對應官方 player/lua/stats.lua：mpv-player/mpv d11ffba25（2026-11-20，含第 6 頁「同步統計」）


local mp = require 'mp'
local utils = require 'mp.utils'
local input = require 'mp.input'

mp.observe_property("load-stats-overlay", "bool", function(_, value)
    if value == true then
        mp.set_property("load-stats-overlay", "no")
        mp.msg.info("已自動禁用內建 stats.lua 腳本")
    end
end)
-- 選項設定
local o = {
    -- 預設按鍵綁定
    key_page_1 = "1",     -- 第一頁按鍵
    key_page_2 = "2",     -- 第二頁按鍵
    key_page_3 = "3",     -- 第三頁按鍵
    key_page_4 = "4",     -- 第四頁按鍵
    key_page_5 = "5",     -- 第五頁按鍵
    key_page_6 = "6",     -- 第六頁按鍵（同步統計）
    key_page_0 = "0",     -- 第零頁按鍵
    -- 支援滾動的頁面按鍵
    key_scroll_up = "UP", -- 向上滾動按鍵
    key_scroll_down = "DOWN", -- 向下滾動按鍵
    key_search = "/",     -- 搜尋按鍵
    key_exit = "ESC",     -- 退出按鍵
    scroll_lines = 1,     -- 單次滾動行數

    duration = 4,         -- 顯示持續時間（秒）
    redraw_delay = 1,     -- 重繪延遲（切換模式時作為持續時間）
    sync_window = 5,      -- 同步數值取平均值與標準差的秒數（最少 1），同步頁的圖表也顯示這段時間
    ass_formatting = true,-- 使用 ASS 格式化
    persistent_overlay = false, -- 統計資訊是否可被其他輸出覆蓋
    filter_params_max_length = 100, -- 篩選參數最大長度（超過則每行一個）
    file_tag_max_length = 128,     -- 檔案標籤最大長度（位元組）
    file_tag_max_count = 16,       -- 顯示前 N 個檔案標籤
    show_frame_info = false,       -- 是否顯示當前畫格資訊
    term_clip = true,
    track_info_selected_only = true, -- 只顯示選取的軌道資訊
    debug = false,                 -- 除錯模式

    -- 圖表選項與樣式
    plot_perfdata = false,         -- 繪製效能數據
    plot_cache = true,             -- 繪製快取資訊
    plot_tonemapping_lut = false,  -- 繪製色調映射 LUT
    plot_sync_dashes = false,      -- 同步頁圖表：每個數值畫一小段橫線，不連成折線
    plot_sync_band = false,        -- 同步頁圖表：畫出平均值的線，以及上下一個標準差的色帶
    plot_sync_every_frame = false, -- 同步頁每一個影片畫格都重畫一次（比較耗 CPU）
    global_max = true,             -- 使用全域最大值
    flush_graph_data = true,       -- 切換時清除圖表數據緩衝
    plot_bg_border_color = "0000FF", -- 圖表背景邊框顏色 (BBGGRR)
    plot_bg_color = "262626",      -- 圖表背景顏色
    plot_color = "FFFFFF",         -- 圖表線條顏色
    plot_bg_border_width = 1.25,   -- 圖表背景邊框寬度

    -- 文字樣式（設定黑框與深色襯底，確保文字在任何畫面皆清晰）
    font = "",                     -- 字型名稱（空為預設）
    font_mono = "monospace",       -- 等寬字型（數字用）
    font_size = 20,                -- 字型大小
    font_color = "",               -- 字型顏色 (BBGGRR)
    border_size = 2.0,             -- 邊框大小（黑色背景邊框）
    border_color = "000000",       -- 邊框顏色設為純黑
    shadow_x_offset = 1.0,         -- 陰影 X 偏移
    shadow_y_offset = 1.0,         -- 陰影 Y 偏移
    shadow_color = "000000",       -- 陰影顏色設為純黑
    alpha = "11",                  -- 透明度 (00-FF)
    vidscale = "auto",             -- 影片縮放模式

    -- 自訂 ASS 標頭，用於樣式文字輸出
    custom_header = "",

    -- 文字格式化
    -- ASS 格式
    ass_nl = "\\N",
    ass_indent = "\\h\\h\\h\\h\\h",
    ass_prefix_sep = "\\h\\h",
    ass_b1 = "{\\b1}",
    ass_b0 = "{\\b0}",
    ass_it1 = "{\\i1}",
    ass_it0 = "{\\i0}",
    -- 非 ASS 格式（終端機）
    no_ass_nl = "\n",
    no_ass_indent = "\t",
    no_ass_prefix_sep = " ",
    no_ass_b1 = "\027[1m",
    no_ass_b0 = "\027[0m",
    no_ass_it1 = "\027[3m",
    no_ass_it0 = "\027[0m",

    bindlist = "no",               -- 啟動時列印頁面 4 到終端並退出 mpv
}

local update_scale  -- 縮放更新函式
require "mp.options".read_options(o, nil, function ()
    o.sync_window = math.max(o.sync_window, 1)
    update_scale()  -- 讀取選項後更新縮放
end)
o.sync_window = math.max(o.sync_window, 1)

local format = string.format  -- 字串格式化函式
local max = math.max          -- 數學最大值
local min = math.min          -- 數學最小值

-- 縮放後的度量值（依字型大小調整）
local font_size = o.font_size
local border_size = o.border_size
local shadow_x_offset = o.shadow_x_offset
local shadow_y_offset = o.shadow_y_offset
local plot_bg_border_width = o.plot_bg_border_width

-- 重繪及清除畫面計時器
local display_timer = nil
-- 快取統計更新計時器
local cache_recorder_timer
-- 目前頁面及頁面映射
local curr_page = o.key_page_1
local pages = {}               -- 頁面表格
local scroll_bound = false    -- 滾動邊界鎖定
local searched_text           -- 搜尋文字
local tm_viz_prev = nil       -- 前次色調映射視覺化
local overlay = false         -- 目前這一頁是否畫在覆蓋層上

-- OSD ASS 標頭/尾巴序列（常用）
local ass_start = mp.get_property_osd("osd-ass-cc/0")
local ass_stop = mp.get_property_osd("osd-ass-cc/1")

-- 圖表環形緩衝區 (.pos: 目前位置, .len: 長度, .max: 最大值)
local cache_ahead_buf, cache_speed_buf  -- 快取緩衝
-- 同步頁要記錄的屬性：每個屬性保留最近 sync_window 秒的數值與時間
local sync_props = {"avsync", "vo-presentation-delay",
                    "video-speed-correction", "audio-speed-correction",
                    "vsync-ratio", "vsync-jitter",
                    "frame-drop-count", "decoder-frame-drop-count",
                    "vo-delayed-frame-count", "mistimed-frame-count"}
local sync
local function init_sync()
    sync = {now = 0}
    for _, prop in ipairs(sync_props) do
        sync[prop] = {head = 1, tail = 0, time = {}, value = {}}
    end
end
init_sync()
local perf_buffers = {}                 -- 效能緩衝表格
local process_key_binding               -- 處理按鍵綁定函式

local property_cache = {}               -- 屬性快取

-- 取得屬性快取（若無則回傳預設值）
local function get_property_cached(name, def)
    if property_cache[name] ~= nil then
        return property_cache[name]
    end
    return def
end

-- 圖表新增值（更新環形緩衝）
local function graph_add_value(graph, value)
    graph.pos = (graph.pos % graph.len) + 1
    graph[graph.pos] = value
    graph.max = max(graph.max, value)
end

-- 非 ASS 文字處理
local function no_ASS(t)
    if not o.use_ass then  -- 若不使用 ASS，直接回傳
        return t
    elseif not overlay then
        return ass_stop .. t .. ass_start
    else
        return mp.command_native({"escape-ass", tostring(t)})
    end
end

-- 加粗文字
local function bold(t)
    return o.b1 .. t .. o.b0
end

-- 斜體文字
local function it(t)
    return o.it1 .. t .. o.it0
end

-- 產生文字樣式 ASS 標頭（名稱顏色：柔和銀灰 &HE0E0E0&，外框與陰影為黑色）
local function text_style()
    if not o.use_ass then
        return ""
    end
    if o.custom_header and o.custom_header ~= "" then
        return o.custom_header
    else
        local style = "{\\r\\an7\\fs" .. font_size .. "\\bord" .. border_size .. "\\1c&HE0E0E0&\\3c&H000000&\\4c&H000000&"

        if o.font ~= "" then
            style = style .. "\\\\fn" .. o.font
        end

        if o.shadow_x_offset < math.huge then
            style = style .. "\\\\xshad" .. shadow_x_offset
        end

        if o.shadow_y_offset < math.huge then
            style = style .. "\\\\yshad" .. shadow_y_offset
        end

        return style .. "}"
    end
end

-- 檢查是否有視訊輸出視窗
local function has_vo_window()
    return mp.get_property_native("vo-configured") and mp.get_property_native("video-osd")
end

local function generate_graph(values, i, len, v_max, v_avg, scale, x_tics)
    if not values[i] then
        return ""
    end

    local x_max = (len - 1) * x_tics
    local y_offset = border_size
    local y_max = font_size * 0.66
    local x = 0

    if v_max > 0 then
        if v_avg and v_avg > 0 then
            scale = min(scale, v_max / (2 * v_avg))
        end
        scale = scale * y_max / v_max
    end

    local s = {format("m 0 0 n %f %f l ", x, y_max - scale * values[i])}
    i = ((i - 2) % len) + 1

    for _ = 1, len - 1 do
        if values[i] then
            x = x - x_tics
            s[#s+1] = format("%f %f ", x, y_max - scale * values[i])
        end
        i = ((i - 2) % len) + 1
    end

    s[#s+1] = format("%f %f %f %f", x, y_max, 0, y_max)

    local bg_box = format("{\\bord%f}{\\3c&H%s&}{\\1c&H%s&}m 0 %f l %f %f %f 0 0 0",
                          plot_bg_border_width, o.plot_bg_border_color, o.plot_bg_color,
                          y_max, x_max, y_max, x_max)
    return format("%s{\\r預設資訊}{\\pbo%f}{\\shad0}{\\alpha&H00}{\\p1}%s{\\p0}" ..
                  "{\\bord0}{\\1c&H%s}{\\p1}%s{\\p0}%s",
                  o.prefix_sep, y_offset, bg_box, o.plot_color, table.concat(s), text_style())
end


local function append(s, str, attr)
    if not str then
        return false
    end
    attr.prefix_sep = attr.prefix_sep or o.prefix_sep
    attr.indent = attr.indent or o.indent
    attr.nl = attr.nl or o.nl
    attr.suffix = attr.suffix or ""
    attr.prefix = attr.prefix or ""
    attr.no_prefix_markup = attr.no_prefix_markup or false
    
    -- 項目名稱：柔和銀灰帶黑框 (&HE0E0E0&)；數值：溫潤淡金琥珀色帶黑框 (&H82E0FF&)
    if o.use_ass and not attr.no_prefix_markup then
        attr.prefix = "{\\1c&HE0E0E0&\\3c&H000000&}" .. bold(attr.prefix) .. "{\\1c&H82E0FF&\\3c&H000000&}"
    else
        attr.prefix = attr.no_prefix_markup and attr.prefix or bold(attr.prefix)
    end

    local index = #s + (attr.nl == "" and 0 or 1)
    s[index] = s[index] or ""
    s[index] = s[index] .. format("%s%s%s%s%s%s%s", attr.nl, attr.indent,
                     attr.prefix, o.use_ass and "{\\1c&H82E0FF&\\3c&H000000&}" or "",
                     attr.prefix_sep, no_ASS(str), attr.suffix)
    return true
end

local function append_property(s, prop, attr, excluded, cached)
    excluded = excluded or {[""] = true}
    local ret
    if cached then
        ret = get_property_cached(prop)
    else
        ret = mp.get_property_osd(prop)
    end
    if not ret or excluded[ret] then
        if o.debug then
            print("No value for property: " .. prop)
        end
        return false
    end
    return append(s, ret, attr)
end

-- Call fn with every value a sync property had in the last o.sync_window
-- seconds, and the time it held from and to.
local function sync_values(prop, fn)
    local samples, start = sync[prop], sync.now - o.sync_window
    for i = samples.head, samples.tail do
        local from, to = max(samples.time[i], start), samples.time[i + 1] or sync.now
        if samples.value[i] and from < to then
            fn(samples.value[i], from, to)
        end
    end
end

-- Return the mean and the standard deviation of a sync property over the
-- last o.sync_window seconds.
local function sync_mean_dev(prop)
    local time, sum = 0, 0
    sync_values(prop, function(value, from, to)
        time = time + to - from
        sum = sum + value * (to - from)
    end)
    if time == 0 then
        return
    end
    local mean, squares = sum / time, 0
    sync_values(prop, function(value, from, to)
        squares = squares + (value - mean) ^ 2 * (to - from)
    end)
    return mean, math.sqrt(squares / time)
end

local sync_units = {
    ["avsync"] = {offset = 0, scale = 1e3, digits = 2, suffix = " ms"},
    ["vo-presentation-delay"] = {offset = 0, scale = 1e3, digits = 2, suffix = " ms"},
    ["video-speed-correction"] = {offset = 1, scale = 100, digits = 4, suffix = "%"},
    ["audio-speed-correction"] = {offset = 1, scale = 100, digits = 4, suffix = "%"},
    ["vsync-ratio"] = {offset = 0, scale = 1, digits = 3, suffix = "", unsigned = true},
    ["vsync-jitter"] = {offset = 0, scale = 1, digits = 4, suffix = "", unsigned = true},
}

local function append_sync(s, prop, attr)
    local value, unit = mp.get_property_number(prop), sync_units[prop]
    if not value then
        return false
    end
    local mean, dev = sync_mean_dev(prop)
    local text = format("%" .. (unit.unsigned and "" or "+") .. "." .. unit.digits .. "f",
                        ((mean or value) - unit.offset) * unit.scale)
    if dev then
        text = text .. format(" ±%." .. unit.digits .. "f", dev * unit.scale)
    end
    attr.suffix = unit.suffix
    return append(s, text, attr)
end

-- Cover lo to hi with four divisions of a round size. Returns the index of the first and the size.
local function graph_range(lo, hi, min_div, unsigned)
    -- A division of half the extent of the values holds them and none below
    -- a quarter of it does, so one of the five from that quarter on fits.
    local pow = 10 ^ math.floor(math.log(max((hi - lo) / 4, min_div)) / math.log(10))
    for _, mantissa in ipairs({1, 2, 5, 10, 20}) do
        local div = mantissa * pow
        local first = math.floor((lo + hi) / 2 / div + 0.5) - 2
        if unsigned then
            first = max(first, 0)
        end
        if div >= min_div and first * div <= lo and hi <= (first + 4) * div then
            return first, div
        end
    end
end

local sync_colors = {surface = "19191A", grid = "353838", zero = "818789", label = "B7C2C3",
                     trace = "E58739"}

local sync_marks = {
    {color = "3B3BD0", props = {"frame-drop-count", "decoder-frame-drop-count"}},
    {color = "5A83EC", props = {"vo-delayed-frame-count"}},
    {color = "19B2FA", props = {"mistimed-frame-count"}},
}

-- The time between grid lines, 1, 2 or 5 times a power of ten with six of them at most.
local function graph_time_step(window)
    local pow = 10 ^ math.floor(math.log(window / 6) / math.log(10))
    for _, mantissa in ipairs({1, 2, 5, 10}) do
        if window <= 6 * mantissa * pow then
            return mantissa * pow
        end
    end
end

-- Returns the y below the graph, or nil if there is no value to show.
local function sync_graph(events, prop, title, x, y, width, last)
    local unit, lo, hi, count, newest = sync_units[prop], math.huge, -math.huge, 0
    sync_values(prop, function(value)
        lo = min(lo, value)
        hi = max(hi, value)
        count = count + 1
        newest = value
    end)
    if count == 0 then
        return
    end
    -- A division is 20 times the last shown digit or more.
    local base, div = graph_range((lo - unit.offset) * unit.scale,
                                  (hi - unit.offset) * unit.scale, 2 * 10 ^ (1 - unit.digits),
                                  unit.unsigned)
    lo, hi = base * div, (base + 4) * div

    local fs = font_size
    local strip, labels_w, h, line, hair = fs * 1.3, fs * 3.2, fs * 4.1, fs / 10, fs / 20
    local hist_w = fs * 4.8
    local plot_w = width - labels_w - hist_w
    -- The drawings are relative to the upper left corner of the plot.
    local px, py = x + labels_w, y + fs * 0.4 + strip
    local start = sync.now - o.sync_window
    local function pos_x(time)
        return (time - start) / o.sync_window * plot_w
    end
    local function pos_y(value)
        return h * (hi - (value - unit.offset) * unit.scale) / (hi - lo)
    end
    -- The Default style is not affected by the OSD options of the user.
    local function draw(color, alpha, shapes)
        events[#events+1] = format("{\\rDefault\\an7\\pos(%.2f,%.2f)\\bord0\\shad0\\1c&H%s&" ..
                                   "\\1a&H%s&\\p1}", px, py, color, alpha) .. shapes .. "{\\p0}"
    end
    local function point(dx, dy)
        return format("%.2f %.2f ", dx, dy)
    end
    local function rect(x0, y0, x1, y1)
        return "m " .. point(x0, y0) .. "l " .. point(x1, y0) .. point(x1, y1) .. point(x0, y1)
    end
    -- The first alignment and position of an event count.
    local function text(align, tx, ty, tags, str)
        events[#events+1] = format("{\\an%d\\pos(%.2f,%.2f)}%s{%s}%s", align, tx, ty, text_style(),
                                   tags, str)
    end

    draw(sync_colors.surface, "18", rect(0, -strip, plot_w + hist_w, h))
    local grid = {}
    for i = 1, 3 do
        grid[#grid+1] = rect(0, h * i / 4 - hair / 2, plot_w, h * i / 4 + hair / 2)
    end
    local step = graph_time_step(o.sync_window)
    for i = 1, math.ceil(o.sync_window / step) - 1 do
        local gx = plot_w * (1 - i * step / o.sync_window)
        grid[#grid+1] = rect(gx - hair / 2, 0, gx + hair / 2, h)
    end
    draw(sync_colors.grid, "00", table.concat(grid))
    if o.plot_sync_band then
        local mean, dev = sync_mean_dev(prop)
        local my = pos_y(mean)
        draw(sync_colors.trace, "D0", rect(0, max(pos_y(mean + dev), 0), plot_w,
                                           min(pos_y(mean - dev), h)))
        draw(sync_colors.label, "60", rect(0, my - hair / 2, plot_w, my + hair / 2))
    end
    if lo < 0 and hi > 0 then
        local zero = h * hi / (hi - lo)
        draw(sync_colors.zero, "00", rect(0, zero - hair / 2, plot_w, zero + hair / 2))
    end

    -- The columns are fixed in time, so that a trace keeps its shape when it moves on.
    local cols = 400
    local col_time = o.sync_window / cols
    local top, bottom = {}, {}
    local function column(time)
        return math.floor(time / col_time)
    end
    sync_values(prop, function(value, from, to)
        local vy = pos_y(value)
        for col = column(from), column(to) do
            top[col] = min(top[col] or vy, vy - line / 2)
            bottom[col] = max(bottom[col] or vy, vy + line / 2)
        end
    end)
    local function col_x(col)
        return min(max(pos_x(col * col_time), 0), plot_w)
    end
    local function outline(upper, upper_offset, lower, lower_offset)
        local path = {}
        local col = column(start)
        while col <= column(sync.now) do
            if top[col] then
                local first = col
                while top[col + 1] do
                    col = col + 1
                end
                path[#path+1] = "m " .. point(col_x(first), upper[first] + upper_offset) .. "l "
                for i = first, col do
                    path[#path+1] = point(col_x(i + 0.5), upper[i] + upper_offset)
                end
                path[#path+1] = point(col_x(col + 1), upper[col] + upper_offset)
                path[#path+1] = point(col_x(col + 1), lower[col] + lower_offset)
                for i = col, first, -1 do
                    path[#path+1] = point(col_x(i + 0.5), lower[i] + lower_offset)
                end
                path[#path+1] = point(col_x(first), lower[first] + lower_offset)
            end
            col = col + 1
        end
        return table.concat(path)
    end
    if count > cols then
        -- More values than columns fill their extent. Both edges of it and a
        -- wash between them keep it from becoming a block.
        draw(sync_colors.trace, "B0", outline(top, 0, bottom, 0))
        draw(sync_colors.trace, "00",
             outline(top, 0, top, line) .. outline(bottom, -line, bottom, 0))
    elseif o.plot_sync_dashes then
        local dashes = {}
        sync_values(prop, function(value, from, to)
            local vy = pos_y(value)
            dashes[#dashes+1] = rect(pos_x(from), vy - line * 0.625,
                                     max(pos_x(to) - hair, pos_x(from) + line), vy + line * 0.625)
        end)
        draw(sync_colors.trace, "00", table.concat(dashes))
    else
        draw(sync_colors.trace, "00", outline(top, 0, bottom, 0))
    end
    local function dot(r)
        local cx, cy, k = plot_w - fs * 0.3, pos_y(newest), r * 0.5523
        return "m " .. point(cx - r, cy) ..
               "b " .. point(cx - r, cy - k) .. point(cx - k, cy - r) .. point(cx, cy - r) ..
               "b " .. point(cx + k, cy - r) .. point(cx + r, cy - k) .. point(cx + r, cy) ..
               "b " .. point(cx + r, cy + k) .. point(cx + k, cy + r) .. point(cx, cy + r) ..
               "b " .. point(cx - k, cy + r) .. point(cx - r, cy + k) .. point(cx - r, cy)
    end
    draw(sync_colors.surface, "00", dot(fs * 0.3))
    draw(sync_colors.trace, "00", dot(fs * 0.2))

    -- The share of the time at each value, as bars to the right of the plot.
    draw(sync_colors.grid, "00", rect(plot_w - hair / 2, 0, plot_w + hair / 2, h))
    local bins, share, peak = 20, {}, 0
    sync_values(prop, function(value, from, to)
        local bin = min(math.floor(pos_y(value) / h * bins), bins - 1)
        share[bin] = (share[bin] or 0) + to - from
        peak = max(peak, share[bin])
    end)
    local bars = {}
    for bin = 0, bins - 1 do
        if share[bin] then
            local bx, length = plot_w + hair * 7, share[bin] / peak * (hist_w - hair * 14)
            bars[#bars+1] = rect(bx, h * bin / bins + hair, bx + max(length, line),
                                 h * (bin + 1) / bins - hair)
        end
    end
    draw(sync_colors.trace, "40", table.concat(bars))

    for _, mark in ipairs(sync_marks) do
        local ticks = {}
        for _, counter in ipairs(mark.props) do
            local samples = sync[counter]
            for i = samples.head + 1, samples.tail do
                local value, prev = samples.value[i], samples.value[i - 1]
                if value and prev and value > prev and samples.time[i] >= start then
                    local tx = pos_x(samples.time[i])
                    ticks[#ticks+1] = rect(tx - hair * 1.5, 0, tx + hair * 1.5, fs * 0.45)
                end
            end
        end
        if #ticks > 0 then
            draw(mark.color, "00", table.concat(ticks))
        end
    end

    text(7, px + fs * 0.4, py - strip + fs * 0.15, "", title)
    local small = format("\\fs%.2f\\1c&H%s&", fs * 0.7, sync_colors.label)
    for i = 0, 4 do
        local value = (base + 4 - i) * div
        text(6, px - fs * 0.35, py + h * i / 4, small,
             format("%" .. ((value == 0 or unit.unsigned) and "" or "+") .. "g", value))
    end
    if not last then
        return py + h
    end
    for i = -math.floor(o.sync_window / step), 0 do
        text(8, px + plot_w * (1 + i * step / o.sync_window), py + h + fs * 0.1, small,
             format("%g s", i * step))
    end
    return py + h + fs * 1.1
end

local function sorted_keys(t, comp_fn)
    local keys = {}
    for k,_ in pairs(t) do
        keys[#keys+1] = k
    end
    table.sort(keys, comp_fn)
    return keys
end

local function scroll_hint(search)
    local hint = format("(提示：使用 %s / %s 鍵捲動", o.key_scroll_up, o.key_scroll_down)
    if search then
        hint = hint .. "，" .. o.key_search .. " 鍵搜尋"
    end
    hint = hint .. ")"
    if not o.use_ass then return " " .. hint end
    return format(" {\\fs%s}{\\1c&HAAAAAA&\\3c&H000000&}%s{\\1c&H82E0FF&\\3c&H000000&}{\\fs%s}", font_size, hint, font_size)
end

local function append_perfdata(header, s, dedicated_page)
    local vo_p = mp.get_property_native("vo-passes")
    if not vo_p then
        return
    end

    local last_s, avg_s, peak_s = {}, {}, {}
    for frame, data in pairs(vo_p) do
        last_s[frame], avg_s[frame], peak_s[frame] = 0, 0, 0
        for _, pass in ipairs(data) do
            last_s[frame] = last_s[frame] + pass["last"]
            avg_s[frame]  = avg_s[frame]  + pass["avg"]
            peak_s[frame] = peak_s[frame] + pass["peak"]
        end
    end

    local function pp(i)
        return format("%5d", i / 1000)
    end

    local function p(n, m)
        local i = 0
        if m > 0 then
            i = tonumber(n) / m
        end
        local w = (700 * math.sqrt(i)) + 200
        if not o.use_ass then
            local str = format("%3d%%", i * 100)
            return w >= 700 and bold(str) or str
        end
        return format("{\\b%d}%3d%%{\\b0}", w, i * 100)
    end

    local style_label = o.use_ass and "{\\1c&HE0E0E0&\\3c&H000000&}" or ""  
    local font = o.use_ass and format("{\\fn%s}", o.font) or ""
    local font_mono = o.use_ass and format("{\\fn%s}", o.font_mono) or ""
    local indent = o.use_ass and "\\h" or " "

    local h = dedicated_page and header or s
    h[#h+1] = format("%s%s{\\1c&HE0E0E0&\\3c&H000000&}%s{\\1c&H82E0FF&\\3c&H000000&}%s%s%s%s%s%s",
                     dedicated_page and "" or o.nl, dedicated_page and "" or o.indent,
                     bold("畫格時間："), o.prefix_sep, style_label,
                     "(最新 / 平均 / 峰值 μs)", font, text_style(),
                     dedicated_page and scroll_hint() or "")

    for _,frame in ipairs(sorted_keys(vo_p)) do
        local data = vo_p[frame]
        local f = "%s%s%s%s{\\1c&H82E0FF&\\3c&H000000&}%s / %s / %s %s%s%s%s%s%s"

        if dedicated_page then
            s[#s+1] = format("%s%s{\\1c&HE0E0E0&\\3c&H000000&}%s：", o.nl, o.indent,
                             bold(frame:gsub("^%l", string.upper)))

            for _, pass in ipairs(data) do
                s[#s+1] = format(f, o.nl, o.indent, o.indent,
                                 font_mono, pp(pass["last"]),
                                 pp(pass["avg"]), pp(pass["peak"]),
                                 o.prefix_sep .. indent, p(pass["last"], last_s[frame]),
                                 font, o.prefix_sep, o.prefix_sep, pass["desc"])

                if o.plot_perfdata and o.use_ass then
                    s[#s] = s[#s] ..
                              generate_graph(pass["samples"], pass["count"],
                                             pass["count"], pass["peak"],
                                             pass["avg"], 0.9, 0.25)
                end
            end

            s[#s+1] = format(f, o.nl, o.indent, o.indent,
                             font_mono, pp(last_s[frame]),
                             pp(avg_s[frame]), pp(peak_s[frame]),
                             o.prefix_sep, bold("總計"), font, "", "", "")
        else
            s[#s+1] = format(f, o.nl, o.indent, o.indent, font_mono,
                            pp(last_s[frame]), pp(avg_s[frame]), pp(peak_s[frame]),
                            "", "", font, o.prefix_sep, o.prefix_sep,
                            frame:gsub("^%l", string.upper))
        end
    end
end

local cmd_prefixes = {
    osd_auto=1, no_osd=1, osd_bar=1, osd_msg=1, osd_msg_bar=1, raw=1, sync=1,
    async=1, expand_properties=1, repeatable=1, nonrepeatable=1, nonscalable=1,
    set=1, add=1, multiply=1, toggle=1, cycle=1, cycle_values=1, ["!reverse"]=1,
    change_list=1,
}
local name_prefixes = {
    define=1, delete=1, enable=1, disable=1, dump=1, write=1, drop=1, revert=1,
    ab=1, hr=1, secondary=1, current=1,
}

local function cmd_subject(cmd)
    cmd = cmd:gsub(";.*", ""):gsub("%-", "_")
    local TOKEN = '^%s*["\']?([%w_!]*)'
    local tok, sname, subw

    repeat tok, cmd = cmd:match(TOKEN .. '["\']?(.*)')
    until not cmd_prefixes[tok]

    sname = tok == "script_message_to" and cmd:match(TOKEN)
         or tok == "script_binding" and cmd:match(TOKEN .. "/")
    if sname and sname ~= "" then
        return "script: " .. sname
    end

    repeat subw, tok = tok:match("([^_]*)_?(.*)")
    until tok == "" or not name_prefixes[subw]
    return subw:len() > 1 and subw or "[unknown]"
end

local function keyname_cells(k)
    local klen = k:len()
    if klen > 1 and k:byte(klen) >= 0x80 then
        repeat klen = klen-1
        until klen == 1 or k:byte(klen) >= 0xc0
    end
    return klen
end

local function get_kbinfo_lines()
    local bindings = mp.get_property_native("input-bindings", {})
    local active = {}
    for _, bind in pairs(bindings) do
        if bind.priority >= 0 and (
               not active[bind.key] or
               (active[bind.key].is_weak and not bind.is_weak) or
               (bind.is_weak == active[bind.key].is_weak and
                bind.priority > active[bind.key].priority)
           ) and not bind.cmd:find("script-binding stats/__forced_", 1, true)
           and bind.section ~= "input_forced_console"
        then
            active[bind.key] = bind
        end
    end

    local ordered = {}
    local kspaces = ""
    for _, bind in pairs(active) do
        bind.subject = cmd_subject(bind.cmd)
        if bind.subject ~= "ignore" and (
                searched_text == nil or
                (bind.key .. bind.cmd .. (bind.comment or "")):lower():find(searched_text, 1, true)
            )
        then
            ordered[#ordered+1] = bind
            _,_, bind.mods = bind.key:find("(.*)%+.")
            _, bind.mods_count = bind.key:gsub("%+.", "")
            if bind.key:len() > kspaces:len() then
                kspaces = string.rep(" ", bind.key:len())
            end
        end
    end

    local function align_right(key)
        return kspaces:sub(keyname_cells(key)) .. key
    end

    table.sort(ordered, function(a, b)
        if a.subject ~= b.subject then
            return a.subject < b.subject
        elseif a.mods_count ~= b.mods_count then
            return a.mods_count < b.mods_count
        elseif a.mods ~= b.mods then
            return a.mods < b.mods
        elseif a.key:len() ~= b.key:len() then
            return a.key:len() < b.key:len()
        elseif a.key:lower() ~= b.key:lower() then
            return a.key:lower() < b.key:lower()
        else
            return a.key > b.key
        end
    end)

    local LTR = string.char(0xE2, 0x80, 0x8E)
    local term = not o.use_ass
    local kpre = term and "" or format("{\\q2\\fn%s}%s", o.font_mono, LTR)
    local kpost = term and " " or format(" {\\fn%s}", o.font)
    local spre = term and kspaces .. "   "
                       or format("{\\q2\\fn%s}%s   {\\fn%s}{\\fs%d\\u1\\1c&HE0E0E0&\\3c&H000000&}",
                                 o.font_mono, kspaces, o.font, 1.3*font_size)
    local spost = term and "" or format("{\\u0\\fs%d}%s", font_size, text_style())

    local info_lines = {}
    local subject = nil
    for _, bind in ipairs(ordered) do
        if bind.subject ~= subject then
            subject = bind.subject
            append(info_lines, "", {})
            append(info_lines, "", { prefix = spre .. subject .. spost })
        end
        if bind.comment then
            bind.cmd = bind.cmd .. "  # " .. bind.comment
        end
        append(info_lines, bind.cmd, { prefix = kpre .. no_ASS(align_right(bind.key)) .. kpost })
    end
    return info_lines
end

local function append_general_perfdata(s)
    for i, data in ipairs(mp.get_property_native("perf-info") or {}) do
        append(s, data.text or data.value, {prefix="["..tostring(i).."] "..data.name.."："})

        if o.plot_perfdata and o.use_ass and data.value then
            local buf = perf_buffers[data.name]
            if not buf then
                buf = {0, pos = 1, len = 50, max = 0}
                perf_buffers[data.name] = buf
            end
            graph_add_value(buf, data.value)
            s[#s] = s[#s] .. generate_graph(buf, buf.pos, buf.len, buf.max, nil, 0.8, 1)
        end
    end
end

local function append_display_sync(s)
    if not mp.get_property_bool("display-sync-active", false) then
        return
    end

    local vspeed = append_property(s, "video-speed-correction", {prefix="顯示同步 (DS)："})
    if vspeed then
        append_property(s, "audio-speed-correction",
                        {prefix="/", nl="", indent=" ", prefix_sep=" ", no_prefix_markup=true})
    else
        append_property(s, "audio-speed-correction",
                        {prefix="顯示同步 (DS)：" .. o.prefix_sep .. " - / ", prefix_sep=""})
    end

    append_property(s, "mistimed-frame-count", {prefix="時序錯誤 (Mistimed)：", nl="",
                                                indent=o.prefix_sep .. o.prefix_sep})
    append_property(s, "vo-delayed-frame-count", {prefix="延遲：", nl="",
                                                  indent=o.prefix_sep .. o.prefix_sep})

    local vr = append_property(s, "vsync-ratio", {prefix="垂直同步比例："})
    append_property(s, "vsync-jitter", {prefix="垂直同步抖動：",
                        nl=vr and "" or o.nl,
                        indent=vr and o.prefix_sep .. o.prefix_sep})
end

local function append_filters(s, prop, prefix)
    local length = 0
    local filters = {}

    for _,f in ipairs(mp.get_property_native(prop, {})) do
        local n = f.name
        if f.enabled ~= nil and not f.enabled then
            n = n .. " (disabled)"
        end

        if f.label ~= nil then
            n = "@" .. f.label .. ": " .. n
        end

        local p = {}
        for _,key in ipairs(sorted_keys(f.params)) do
            p[#p+1] = key .. "=" .. f.params[key]
        end
        if #p > 0 then
            p = " [" .. table.concat(p, " ") .. "]"
        else
            p = ""
        end

        length = length + n:len() + p:len()
        filters[#filters+1] = no_ASS(n) .. it(no_ASS(p))
    end

    if #filters > 0 then
        local ret
        if length < o.filter_params_max_length then
            ret = table.concat(filters, ", ")
        else
            local sep = o.nl .. o.indent .. o.indent
            ret = sep .. table.concat(filters, sep)
        end
        s[#s+1] = o.nl .. o.indent .. "{\\1c&HE0E0E0&\\3c&H000000&}" .. bold(prefix) .. "{\\1c&H82E0FF&\\3c&H000000&}" .. o.prefix_sep .. ret
    end
end

local function add_header(s)
    s[#s+1] = text_style()
end

local function add_file(s, print_cache, print_tags)
    append(s, "", {prefix="檔案：", nl="", indent=""})
    append_property(s, "filename", {prefix_sep="", nl="", indent="", no_prefix_markup=true})
    if mp.get_property_osd("filename") ~= mp.get_property_osd("media-title") then
        append_property(s, "media-title", {prefix="標題："})
    end

    if print_tags then
        append_property(s, "duration", {prefix="長度："})
        local tags = mp.get_property_native("display-tags")
        local tags_displayed = 0
        for _, tag in ipairs(tags) do
            local value = mp.get_property("metadata/by-key/" .. tag)
            if tag ~= "標題" and tags_displayed < o.file_tag_max_count
               and value and value:len() < o.file_tag_max_length then
                append(s, value, {prefix=string.gsub(tag, "_", " ") .. "："})
                tags_displayed = tags_displayed + 1
            end
        end
    end

    local editions = mp.get_property_number("editions")
    local edition = mp.get_property_number("current-edition")
    local ed_cond = (edition and editions > 1)
    if ed_cond then
        append_property(s, "edition-list/" .. tostring(edition) .. "/title",
                       {prefix="版本："})
        append_property(s, "edition-list/count",
                        {prefix="(" .. tostring(edition + 1) .. "/", suffix=")", nl="",
                         indent=" ", prefix_sep=" ", no_prefix_markup=true})
    end

    local ch_index = mp.get_property_number("chapter")
    if ch_index and ch_index >= 0 then
        append_property(s, "chapter-list/" .. tostring(ch_index) .. "/title", {prefix="章節：",
                        nl=ed_cond and "" or o.nl})
        append_property(s, "chapter-list/count",
                        {prefix="(" .. tostring(ch_index + 1) .. " /", suffix=")", nl="",
                         indent=" ", prefix_sep=" ", no_prefix_markup=true})
    end

    local fs = append_property(s, "file-size", {prefix="檔案大小："})
    append_property(s, "file-format", {prefix="格式/協定：",
                                       nl=fs and "" or o.nl,
                                       indent=fs and o.prefix_sep .. o.prefix_sep})

    if not print_cache then
        return
    end

    local demuxer_cache_state = mp.get_property_native("demuxer-cache-state", {}) or {}
    local cache_speed = demuxer_cache_state["raw-input-rate"] or mp.get_property_number("cache-speed", 0)
    local is_network = mp.get_property_native("demuxer-via-network", false)
    
    local demuxer_cache = demuxer_cache_state["fw-bytes"] or 0
    local demuxer_secs = mp.get_property_number("demuxer-cache-duration", 0)

    if demuxer_cache + demuxer_secs > 0 or is_network or cache_speed > 0 then
        local has_cache = demuxer_cache > 0 or demuxer_secs > 0
        local c1 = nil
        if has_cache then
            c1 = append(s, utils.format_bytes_humanized(demuxer_cache), {prefix="總快取："})
            append(s, format("%.1f", demuxer_secs), {prefix="(", suffix=" 秒)", nl="",
                   no_prefix_markup=true, prefix_sep="", indent=o.prefix_sep})
        end

        local is_stream = mp.get_property_bool("demuxer-via-network", false)

        if is_stream then
            do
                local speed = mp.get_property_number("cache-speed", 0)
                local cache_dur = mp.get_property_number("demuxer-cache-duration", 0)
                local cache_time = mp.get_property_number("demuxer-cache-time", 0)

                if speed and speed > 0 then
                    local speed_str
                    if speed > 1024*1024 then
                        speed_str = string.format("%.2f MB/s", speed/1024/1024)
                    else
                        speed_str = string.format("%d KB/s", speed/1024)
                    end
                    append(s, speed_str, {prefix="下載速度："})
                end

                if cache_dur and cache_dur > 0 then
                    append(s, string.format("%.1f", cache_dur), {prefix="快取長度：", suffix=" 秒"})
                end

                if cache_dur and cache_time and cache_dur > 0 then
                    local percent = math.floor((cache_time/cache_dur)*100)
            
                    local status = ""
                    if percent < 20 then
                        status = " ⚠危險"
                    elseif percent < 50 then
                        status = " ⚠警告"
                    else
                        status = " ✓穩定"
                    end
        
                    append(s, percent .. "%" .. status, {prefix="快取填充："})
                end
            end
        end
    end
end

local function crop_noop(w, h, r)
    return r["crop-x"] == 0 and r["crop-y"] == 0 and
           r["crop-w"] == w and r["crop-h"] == h
end

local function crop_equal(r, ro)
    return r["crop-x"] == ro["crop-x"] and r["crop-y"] == ro["crop-y"] and
           r["crop-w"] == ro["crop-w"] and r["crop-h"] == ro["crop-h"]
end

local function append_resolution(s, r, prefix, w_prop, h_prop, video_res)
    if not r then
        return
    end
    w_prop = w_prop or "w"
    h_prop = h_prop or "h"
    if append(s, r[w_prop], {prefix=prefix}) then
        append(s, r[h_prop], {prefix="x", nl="", indent=" ", prefix_sep=" ",
                           no_prefix_markup=true})
        if r["aspect"] ~= nil and not video_res then
            append(s, format("%.2f:1", r["aspect"]), {prefix="", nl="", indent="",
                                                      no_prefix_markup=true})
            append(s, r["aspect-name"], {prefix="(", suffix=")", nl="", indent=" ",
                                         prefix_sep="", no_prefix_markup=true})
        end
        if r["sar"] ~= nil and video_res then
            append(s, format("%.2f:1", r["sar"]), {prefix="", nl="", indent="",
                                                      no_prefix_markup=true})
            append(s, r["sar-name"], {prefix="(", suffix=")", nl="", indent=" ",
                                         prefix_sep="", no_prefix_markup=true})
        end
        if r["s"] then
            append(s, format("%.2f", r["s"]), {prefix="(", suffix="x)", nl="",
                                               indent=o.prefix_sep, prefix_sep="",
                                               no_prefix_markup=true})
        end
        if r["crop-w"] and (not video_res or
                            not crop_noop(r[w_prop], r[h_prop], r)) then
            append(s, format("[x: %d, y: %d, w: %d, h: %d]",
                            r["crop-x"], r["crop-y"], r["crop-w"], r["crop-h"]),
                            {prefix="", nl="", indent="", no_prefix_markup=true})
        end
    end
end

local function pq_eotf(x)
    if not x then
        return x;
    end

    local PQ_M1 = 2610.0 / 4096 * 1.0 / 4
    local PQ_M2 = 2523.0 / 4096 * 128
    local PQ_C1 = 3424.0 / 4096
    local PQ_C2 = 2413.0 / 4096 * 32
    local PQ_C3 = 2392.0 / 4096 * 32

    x = x ^ (1.0 / PQ_M2)
    x = max(x - PQ_C1, 0.0) / (PQ_C2 - PQ_C3 * x)
    x = x ^ (1.0 / PQ_M1)
    x = x * 10000.0

    return x
end

local function append_hdr(s, hdr, video_out)
    if not hdr then
        return
    end

    local function has(val, target)
        return val and math.abs(val - target) > 1e-4
    end

    local display_prefix = video_out and "顯示：" or "母帶顯示器："

    local indent = ""
    local has_dml = has(hdr["min-luma"], 0.203) or has(hdr["max-luma"], 203)
    local has_cll = hdr["max-cll"] and hdr["max-cll"] > 0
    local has_fall = hdr["max-fall"] and hdr["max-fall"] > 0

    if has_dml or has_cll or has_fall then
        append(s, "", {prefix=video_out and "" or "HDR10：", prefix_sep=video_out and "" or nil})
        if has_dml then
            hdr["min-luma"] = hdr["min-luma"] <= 1e-6 and 0 or hdr["min-luma"]
            append(s, format("%.2g / %.0f", hdr["min-luma"], hdr["max-luma"]),
                {prefix=display_prefix, suffix=" cd/m²", nl="", indent=indent})
            indent = o.prefix_sep .. o.prefix_sep
        end
        if has_cll then
            append(s, string.format("%.0f", hdr["max-cll"]), {prefix="MaxCLL (最大內容亮度)：",
                                    suffix=" cd/m²", nl="", indent=indent})
            indent = o.prefix_sep .. o.prefix_sep
        end
        if has_fall then
            append(s, hdr["max-fall"], {prefix="MaxFALL (最大畫面平均亮度)：", suffix=" cd/m²", nl="",
                                        indent=indent})
        end
    end

    indent = o.prefix_sep .. o.prefix_sep

    if hdr["scene-max-r"] or hdr["scene-max-g"] or
       hdr["scene-max-b"] or hdr["scene-avg"] then
        append(s, "", {prefix="HDR10+："})
        append(s, format("%.1f / %.1f / %.1f", hdr["scene-max-r"] or 0,
                         hdr["scene-max-g"] or 0, hdr["scene-max-b"] or 0),
               {prefix="MaxRGB (最大 RGB 值)：", suffix=" cd/m²", nl="", indent=""})
        append(s, format("%.1f", hdr["scene-avg"] or 0),
               {prefix="平均：", suffix=" cd/m²", nl="", indent=indent})
    end

    if hdr["max-pq-y"] and hdr["avg-pq-y"] then
        append(s, "", {prefix="PQ(Y)："})
        append(s, format("%.2f cd/m² (%.2f%% PQ)", pq_eotf(hdr["max-pq-y"]),
                         hdr["max-pq-y"] * 100), {prefix="最大：", nl="",
                         indent=""})
        append(s, format("%.2f cd/m² (%.2f%% PQ)", pq_eotf(hdr["avg-pq-y"]),
                         hdr["avg-pq-y"] * 100), {prefix="平均：", nl="",
                         indent=indent})
    end
end

local function append_img_params(s, r, ro)
    if not r then
        return
    end

    append_resolution(s, r, "解析度：", "w", "h", true)
    if ro and (r["w"] ~= ro["dw"] or r["h"] ~= ro["dh"]) then
        if ro["crop-w"] and (crop_noop(r["w"], r["h"], ro) or crop_equal(r, ro)) then
            ro["crop-w"] = nil
        end
        append_resolution(s, ro, "Output 解析度：", "dw", "dh")
    end

    local indent = o.prefix_sep .. o.prefix_sep
    r = ro or r

    local pixel_format = r["hw-pixelformat"] or r["pixelformat"]
    append(s, pixel_format, {prefix="格式："})
    append(s, r["colorlevels"], {prefix="色階：", nl="", indent=indent})
    if r["chroma-location"] and r["chroma-location"] ~= "unknown" then
        append(s, r["chroma-location"], {prefix="色度位置：", nl="", indent=indent})
    end

    append(s, r["colormatrix"], {prefix="色彩矩陣："})
    if r["prim-red-x"] or r["prim-red-y"] or
       r["prim-green-x"] or r["prim-green-y"] or
       r["prim-blue-x"] or r["prim-blue-y"] or
       r["prim-white-x"] or r["prim-white-y"] then
        append(s, string.format("[%.3f %.3f, %.3f %.3f, %.3f %.3f, %.3f %.3f]",
                                r["prim-red-x"] or 0, r["prim-red-y"] or 0,
                                r["prim-green-x"] or 0, r["prim-green-y"] or 0,
                                r["prim-blue-x"] or 0, r["prim-blue-y"] or 0,
                                r["prim-white-x"] or 0, r["prim-white-y"] or 0),
            {prefix="色域 (Primaries)：", nl="", indent=indent})
        append(s, r["primaries"], {prefix="in", nl="", indent=" ", prefix_sep=" ",
                                   no_prefix_markup=true})
    else
        append(s, r["primaries"], {prefix="色域 (Primaries)：", nl="", indent=indent})
    end
    append(s, r["gamma"], {prefix="轉換特徵 (Transfer)：", nl="", indent=indent})
end

local function append_fps(s, prop, eprop)
    local fps = mp.get_property_osd(prop)
    local efps = mp.get_property_osd(eprop)
    local single = eprop == "" or (fps ~= "" and efps ~= "" and fps == efps)
    local unit = prop == "display-fps" and " Hz" or " fps"
    local suffix = single and "" or " (specified)"
    local esuffix = single and "" or " (estimated)"
    local prefix = prop == "display-fps" and "刷新率：" or "幀率："
    local nl = o.nl
    local indent = o.indent

    if fps ~= "" and append(s, fps, {prefix=prefix, suffix=unit .. suffix}) then
        prefix = ""
        nl = ""
        indent = ""
    end

    if not single and efps ~= "" then
        append(s, efps,
               {prefix=prefix, suffix=unit .. esuffix, nl=nl, indent=indent})
    end
end

local function add_video_out(s)
    local vo = mp.get_property_native("current-vo")
    if not vo then
        return
    end

    append(s, "", {prefix="顯示：", nl=o.nl .. o.nl, indent=""})
    append(s, vo, {prefix_sep="", nl="", indent="", no_prefix_markup=true})

    append_property(s, "display-names", {prefix_sep="", prefix="(", suffix=")",
                    no_prefix_markup=true, nl="", indent=" "}, nil, true)
    append(s, mp.get_property_native("current-gpu-context"),
           {prefix="背景 (Context)：", nl="", indent=o.prefix_sep .. o.prefix_sep})
    local av = append_sync(s, "avsync", {prefix="影音同步："})
    append_sync(s, "vo-presentation-delay", {prefix="呈現延遲：", nl=av and "" or o.nl,
                                             indent=av and o.prefix_sep .. o.prefix_sep})
    append_fps(s, "display-fps", "estimated-display-fps")
    if append_property(s, "decoder-frame-drop-count",
                       {prefix="掉幀：", suffix=" (解碼器)"}) then
        append_property(s, "frame-drop-count", {suffix=" (輸出)", nl="", indent=""})
    end
    append_display_sync(s)
    append_perfdata(nil, s, false)

    if mp.get_property_native("deinterlace-active") then
        append_property(s, "deinterlace", {prefix="去交錯："})
    end

    local scale = nil
    if not mp.get_property_native("fullscreen") then
        scale = get_property_cached("current-window-scale")
    end

    local od = mp.get_property_native("osd-dimensions")
    local rt = mp.get_property_native("video-target-params")
    local r = rt or {}

    r["s"] = scale
    r["crop-x"] = od["ml"]
    r["crop-y"] = od["mt"]
    r["crop-w"] = od["w"] - od["ml"] - od["mr"]
    r["crop-h"] = od["h"] - od["mt"] - od["mb"]

    if not rt then
        r["w"] = r["crop-w"]
        r["h"] = r["crop-h"]
        append_resolution(s, r, "解析度：", "w", "h", true)
        return
    end

    append_img_params(s, r)
    append_hdr(s, r, true)
end

local function add_video(s)
    local r = mp.get_property_native("video-params")
    local ro = mp.get_property_native("video-out-params")
    if not r then
        r = ro
    end
    if not r then
        return
    end

    local track = mp.get_property_native("current-tracks/video")
    local track_type = (track and track.image) and "影像：" or "影片："
    append(s, "", {prefix=track_type, nl=o.nl .. o.nl, indent=""})
    if track and append(s, track["codec-desc"], {prefix_sep="", nl="", indent="", no_prefix_markup=true}) then
        append(s, track["codec-profile"], {prefix="[", nl="", indent=" ", prefix_sep="",
               no_prefix_markup=true, suffix="]"})
        if track["codec"] ~= track["decoder"] then
            append(s, track["decoder"], {prefix="[", nl="", indent=" ", prefix_sep="",
                   no_prefix_markup=true, suffix="]"})
        end
        append_property(s, "hwdec-current", {prefix="硬解：", nl="",
                        indent=o.prefix_sep .. o.prefix_sep,
                        no_prefix_markup=false, suffix=""}, {no=true, [""]=true}, true)
    end
    local has_prefix = false
    if o.show_frame_info then
        if append_property(s, "estimated-frame-number", {prefix="影格："}) then
            append_property(s, "estimated-frame-count", {indent=" / ", nl="",
                                                        prefix_sep=""})
            has_prefix = true
        end
        local frame_info = mp.get_property_native("video-frame-info")
        if frame_info and frame_info["picture-type"] then
            local attrs = has_prefix and {prefix="(", suffix=")", indent=" ", nl="",
                                          prefix_sep="", no_prefix_markup=true}
                                      or {prefix="畫面類型："}
            append(s, frame_info["picture-type"], attrs)
            has_prefix = true
        end
        if frame_info and frame_info["interlaced"] then
            local attrs = has_prefix and {indent=" ", nl="", prefix_sep=""}
                                      or {prefix="畫面類型："}
            append(s, "交錯式 (Interlaced)", attrs)
        end
    end

    if mp.get_property_native("current-tracks/video/image") == false then
        append_fps(s, "container-fps", "estimated-vf-fps")
    end
    append_img_params(s, r, ro)
    append_hdr(s, ro)
    append_property(s, "video-bitrate", {prefix="位元率："})
    append_filters(s, "vf", "濾鏡：")
end

local function add_audio(s)
    local r = mp.get_property_native("audio-params")
    local ro = mp.get_property_native("audio-out-params") or r
    r = r or ro
    if not r then
        return
    end

    local merge = function(rr, rro, prop)
        local a = rr[prop] or rro[prop]
        local b = rro[prop] or rr[prop]
        return (a == b or a == nil) and a or (a .. " ➜ " .. b)
    end

    append(s, "", {prefix="音訊：", nl=o.nl .. o.nl, indent=""})
    local track = mp.get_property_native("current-tracks/audio")
    if track then
        append(s, track["codec-desc"], {prefix_sep="", nl="", indent="", no_prefix_markup=true})
        append(s, track["codec-profile"], {prefix="[", nl="", indent=" ", prefix_sep="",
               no_prefix_markup=true, suffix="]"})
        if track["codec"] ~= track["decoder"] then
            append(s, track["decoder"], {prefix="[", nl="", indent=" ", prefix_sep="",
                   no_prefix_markup=true, suffix="]"})
        end
    end
    append_property(s, "current-ao", {prefix="音訊輸出 (AO)：", nl="",
                                      indent=o.prefix_sep .. o.prefix_sep})
    local dev = append_property(s, "audio-device", {prefix="裝置："})
    local ao_mute = mp.get_property_native("ao-mute") and " (Muted)" or ""
    append_property(s, "ao-volume", {prefix="音量 (AO)：", suffix="%" .. ao_mute,
                                     nl=dev and "" or o.nl,
                                     indent=dev and o.prefix_sep .. o.prefix_sep})
    if math.abs(mp.get_property_native("audio-delay")) > 1e-6 then
        append_property(s, "audio-delay", {prefix="影音延遲："})
    end
    local cc = append(s, merge(r, ro, "channel-count"), {prefix="聲道："})
    append(s, merge(r, ro, "format"), {prefix="格式：", nl=cc and "" or o.nl,
                            indent=cc and o.prefix_sep .. o.prefix_sep})
    append(s, merge(r, ro, "samplerate"), {prefix="取樣率：", suffix=" Hz"})
    append_property(s, "audio-bitrate", {prefix="位元率："})
    append_filters(s, "af", "濾鏡：")
end

local function eval_ass_formatting()
    o.use_ass = o.ass_formatting and has_vo_window()
    if o.use_ass then
        o.nl = o.ass_nl
        o.indent = o.ass_indent
        o.prefix_sep = o.ass_prefix_sep
        o.b1 = o.ass_b1
        o.b0 = o.ass_b0
        o.it1 = o.ass_it1
        o.it0 = o.ass_it0
    else
        o.nl = o.no_ass_nl
        o.indent = o.no_ass_indent
        o.prefix_sep = o.no_ass_prefix_sep
        o.b1 = o.no_ass_b1
        o.b0 = o.no_ass_b0
        o.it1 = o.no_ass_it1
        o.it0 = o.no_ass_it0
    end
end

local function split(str, pat, plain)
    local init = 1
    local r, i, find, sub = {}, 1, string.find, string.sub
    repeat
        local f0, f1 = find(str, pat, init, plain)
        r[i], i = sub(str, init, f0 and f0 - 1), i+1
        init = f0 and f1 + 1
    until f0 == nil
    return r
end

local function finalize_page(header, content, apply_scroll)
    local term_height = mp.get_property_native("term-size/h", 24)
    local from, to = 1, #content
    if apply_scroll then
        local max_content_lines = (o.use_ass and 40 or term_height - 2) - #header
        local max_offset = o.use_ass and #content or #content - max_content_lines + 1
        from = max(1, min((pages[curr_page].offset or 1), max_offset))
        to = min(#content, from + max_content_lines - 1)
        pages[curr_page].offset = from
    end
    local output = table.concat(header) .. table.concat(content, "", from, to)
    if not o.use_ass and o.term_clip then
        local clip = mp.get_property("term-clip-cc")
        local t = split(output, "\n", true)
        output = clip .. table.concat(t, "\n" .. clip)
    end
    return output, from
end

local function default_stats()
    local stats = {}
    add_header(stats)
    add_file(stats, true, false)
    add_video_out(stats)
    add_video(stats)
    add_audio(stats)
    return finalize_page({}, stats, false)
end

local function vo_stats()
    local header, content = {}, {}
    add_header(header)
    append_perfdata(header, content, true)
    header = {table.concat(header)}
    return finalize_page(header, content, true)
end

local kbinfo_lines = nil
local function keybinding_info(after_scroll, bindlist)
    local header = {}
    local page = pages[o.key_page_4]
    add_header(header)
    local prefix = bindlist and page.desc or page.desc .. "：" .. scroll_hint(true)
    append(header, "", {prefix=prefix, nl="", indent=""})
    header = {table.concat(header)}

    if not kbinfo_lines or not after_scroll then
        kbinfo_lines = get_kbinfo_lines()
    end

    return finalize_page(header, kbinfo_lines, not bindlist)
end

local function float2rational(x)
    local max_den = 100000
    local m00, m01, m10, m11 = 1, 0, 0, 1
    local a = math.floor(x)
    local frac = x - a
    while m10 * a + m11 <= max_den do
        local temp = m00 * a + m01
        m01 = m00
        m00 = temp
        temp = m10 * a + m11
        m11 = m10
        m10 = temp

        if frac == 0 then
            break
        end

        x = 1 / frac
        a = math.floor(x)
        frac = x - a
    end
    return m00, m10
end

local function add_track(c, t, i)
    if not t then
        return
    end

    local type = t.image and "影像" or t["type"]:sub(1, 1):upper() .. t["type"]:sub(2)
    append(c, "", {prefix=type .. "：", nl=o.nl .. o.nl, indent=""})
    append(c, t["title"], {prefix_sep="", nl="", indent="", no_prefix_markup=true})
    append(c, t["id"], {prefix="ID："})
    append(c, t["src-id"], {prefix="分離器 ID：", nl="", indent=o.prefix_sep .. o.prefix_sep})
    append(c, t["program-id"], {prefix="程式 ID：", nl="", indent=o.prefix_sep .. o.prefix_sep})
    append(c, t["ff-index"], {prefix="FFmpeg 索引：", nl="", indent=o.prefix_sep .. o.prefix_sep})
    append(c, t["external-filename"], {prefix="檔案："})
    append(c, "", {prefix="標記 (Flags)："})
    local flags = {"default", "forced", "dependent", "visual-impaired",
                   "hearing-impaired", "original", "commentary", "image",
                   "albumart", "external"}
    local any = false
    for _, flag in ipairs(flags) do
        if t[flag] then
            append(c, flag, {prefix=any and ", " or "", nl="", indent="", prefix_sep=""})
            any = true
        end
    end
    if not any then
        table.remove(c)
    end
    if append(c, t["codec-desc"], {prefix="編碼："}) then
        append(c, t["codec-profile"], {prefix="[", nl="", indent=" ", prefix_sep="",
               no_prefix_markup=true, suffix="]"})
        if t["codec"] ~= t["decoder"] then
            append(c, t["decoder"], {prefix="[", nl="", indent=" ", prefix_sep="",
                   no_prefix_markup=true, suffix="]"})
        end
    end
    append(c, t["lang"], {prefix="語言："})
    append(c, t["demux-channel-count"], {prefix="聲道："})
    append(c, t["demux-channels"], {prefix="聲道佈局："})
    append(c, t["demux-samplerate"], {prefix="取樣率：", suffix=" Hz"})
    local function B(b) return b and string.format("%.2f", b / 1024) end
    local bitrate = append(c, B(t["demux-bitrate"]), {prefix="位元率：", suffix=" kbps"})
    append(c, B(t["hls-bitrate"]), {prefix="HLS 位元率：", suffix=" kbps",
                                    nl=bitrate and "" or o.nl,
                                    indent=bitrate and o.prefix_sep .. o.prefix_sep})
    append_resolution(c, {w=t["demux-w"], h=t["demux-h"], ["crop-x"]=t["demux-crop-x"],
                          ["crop-y"]=t["demux-crop-y"], ["crop-w"]=t["demux-crop-w"],
                          ["crop-h"]=t["demux-crop-h"]}, "解析度：")
    if not t["image"] and t["demux-fps"] then
        append_fps(c, "track-list/" .. i .. "/demux-fps", "")
    end
    append(c, t["format-name"], {prefix="格式："})
    append(c, t["demux-rotation"], {prefix="旋轉："})
    if t["demux-par"] then
        local num, den = float2rational(t["demux-par"])
        append(c, string.format("%d:%d", num, den), {prefix="像素比例："})
    end
end

local function track_info()
    local h, c = {}, {}
    add_header(h)
    local desc = pages[o.key_page_5].desc
    append(h, "", {prefix=format("%s:%s", desc, scroll_hint()), nl="", indent=""})
    h = {table.concat(h)}
    table.insert(c, o.nl .. o.nl)
    add_file(c, false, true)
    for i, track in ipairs(mp.get_property_native("track-list")) do
        if track['selected'] or not o.track_info_selected_only then
            add_track(c, track, i - 1)
        end
    end
    return finalize_page(h, c, true)
end

local function perf_stats()
    local header, content = {}, {}
    add_header(header)
    local page = pages[o.key_page_0]
    append(header, "", {prefix=format("%s:%s", page.desc, scroll_hint()), nl="", indent=""})
    append_general_perfdata(content)
    header = {table.concat(header)}
    return finalize_page(header, content, true)
end

local function opt_time(t)
    if type(t) == type(1.1) then
        return mp.format_time(t)
    end
    return "?"
end

local function cache_stats()
    local stats = {}

    add_header(stats)
    append(stats, "", {prefix="快取資訊：", nl="", indent=""})

    local info = mp.get_property_native("demuxer-cache-state")
    if info == nil then
        append(stats, "Unavailable.", {})
        return finalize_page({}, stats, false)
    end

    local a = info["reader-pts"]
    local b = info["cache-end"]

    append(stats, opt_time(a) .. " - " .. opt_time(b), {prefix = "封包佇列："})

    local r = nil
    if a ~= nil and b ~= nil then
        r = b - a
    end

    local r_graph = nil
    if not display_timer.oneshot and o.use_ass and o.plot_cache then
        r_graph = generate_graph(cache_ahead_buf, cache_ahead_buf.pos,
                                 cache_ahead_buf.len, cache_ahead_buf.max,
                                 nil, 0.8, 1)
        r_graph = o.prefix_sep .. r_graph
    end
    append(stats, opt_time(r), {prefix = "預讀：", suffix = r_graph})

    local state = "reading"
    local seek_ts = info["debug-seeking"]
    if seek_ts ~= nil then
        state = "seeking (to " .. mp.format_time(seek_ts) .. ")"
    elseif info["eof"] == true then
        state = "eof"
    elseif info["underrun"] then
        state = "underrun"
    elseif info["idle"]  == true then
        state = "inactive"
    end
    append(stats, state, {prefix = "狀態："})

    local speed = info["raw-input-rate"] or 0
    local speed_graph = nil
    if not display_timer.oneshot and o.use_ass and o.plot_cache then
        speed_graph = generate_graph(cache_speed_buf, cache_speed_buf.pos,
                                     cache_speed_buf.len, cache_speed_buf.max,
                                     nil, 0.8, 1)
        speed_graph = o.prefix_sep .. speed_graph
    end
    append(stats, utils.format_bytes_humanized(speed) .. "/s", {prefix="速度：",
        suffix=speed_graph})

    append(stats, utils.format_bytes_humanized(info["total-bytes"]),
           {prefix = "記憶體快取："})
    append(stats, utils.format_bytes_humanized(info["fw-bytes"]),
           {prefix = "前向記憶體快取："})

    local fc = info["file-cache-bytes"]
    if fc ~= nil then
        fc = utils.format_bytes_humanized(fc)
    else
        fc = "(disabled)"
    end
    append(stats, fc, {prefix = "磁碟快取："})

    append(stats, info["debug-low-level-seeks"], {prefix = "媒體搜尋："})
    append(stats, info["debug-byte-level-seeks"], {prefix = "串流搜尋："})

    append(stats, "", {prefix="範圍：", nl=o.nl .. o.nl, indent=""})

    append(stats, info["bof-cached"] and "yes" or "no",
           {prefix = "快取起始："})
    append(stats, info["eof-cached"] and "yes" or "no",
           {prefix = "快取結尾："})

    local ranges = info["seekable-ranges"] or {}
    for n, range in ipairs(ranges) do
        append(stats, mp.format_time(range["start"]) .. " - " ..
                      mp.format_time(range["end"]),
               {prefix = format("Range %s：", n)})
    end

    return finalize_page({}, stats, false)
end

-- 同步統計頁。有圖表時整頁是一串覆蓋層事件，因為圖表的標籤需要固定位置。
local function sync_stats()
    local stats = {}
    add_header(stats)
    append(stats, "", {prefix="同步資訊：", nl="", indent=""})
    append_property(stats, "video-sync", {prefix="同步模式："})
    append_fps(stats, "display-fps", "estimated-display-fps")
    append_fps(stats, "container-fps", "estimated-vf-fps")

    local graphs = not display_timer.oneshot and o.use_ass
    local function mark(i)
        if not graphs then
            return ""
        end
        local size = font_size * 0.6
        return format("{\\rDefault\\bord0\\shad0\\1c&H%s&\\p1}m 0 0 l %f 0 %f %f 0 %f{\\p0}%s%s",
                      sync_marks[i].color, size, size, size, size, text_style(), o.prefix_sep)
    end
    if append_property(stats, "decoder-frame-drop-count",
                       {prefix="掉幀：", suffix=" (解碼器)",
                        indent=o.indent .. mark(1)}) then
        append_property(stats, "frame-drop-count", {suffix=" (輸出)", nl="", indent=""})
    end
    local display_sync = mp.get_property_bool("display-sync-active", false)
    if display_sync then
        append_property(stats, "vo-delayed-frame-count",
                        {prefix="延遲：", nl="", indent=o.prefix_sep .. o.prefix_sep .. mark(2)})
        append_property(stats, "mistimed-frame-count",
                        {prefix="時序錯誤 (Mistimed)：", nl="", indent=o.prefix_sep .. o.prefix_sep .. mark(3)})
    end

    local values = {{"avsync", "影音同步："}, {"vo-presentation-delay", "呈現延遲："}}
    if display_sync then
        values[#values+1] = {"video-speed-correction", "影片速度修正："}
        values[#values+1] = {"audio-speed-correction", "音訊速度修正："}
        values[#values+1] = {"vsync-ratio", "垂直同步比例："}
        values[#values+1] = {"vsync-jitter", "垂直同步抖動："}
    end
    if not graphs then
        for _, value in ipairs(values) do
            append_sync(stats, value[1], {prefix=value[2]})
        end
        return finalize_page({}, stats, false)
    end

    local events = {}
    local x, y = font_size * 0.75, font_size * 0.75
    local top, width = y, font_size * 47.2
    local function line(str)
        events[#events+1] = format("{\\pos(%.2f,%.2f)}%s%s", x, y, text_style(), str)
        y = y + font_size
    end
    for i, str in ipairs(stats) do
        line(i == 1 and str or str:sub(#o.nl + 1))
    end
    local shown = {}
    for _, value in ipairs(values) do
        local title = {}
        if append_sync(title, value[1], {prefix=value[2], indent=""}) then
            shown[#shown+1] = {value[1], title[1]:sub(#o.nl + 1)}
        end
    end
    for i, value in ipairs(shown) do
        local below = sync_graph(events, value[1], value[2], x, y, width, i == #shown)
        if below then
            y = below
        else
            line(o.indent .. value[2])
        end
    end
    -- With the box style every event gets a box that covers the events before
    -- it. Hide them and add an empty drawing below with the one box of the page.
    if mp.get_property("osd-border-style") == "background-box" then
        for i, event in ipairs(events) do
            events[i] = event .. "{\\4a&HFF&}"
        end
        table.insert(events, 1, format("{\\pos(%.2f,%.2f)\\bord0\\1a&HFF&\\p1}" ..
                                       "m 0 0 l %.2f 0 %.2f %.2f 0 %.2f{\\p0}",
                                       x, top, width, width, y - top, y - top))
    end
    return table.concat(events, "\n")
end

local function record_cache_stats()
    local info = mp.get_property_native("demuxer-cache-state")
    if info == nil then
        return
    end

    local a = info["reader-pts"]
    local b = info["cache-end"]
    if a ~= nil and b ~= nil then
        graph_add_value(cache_ahead_buf, b - a)
    end

    graph_add_value(cache_speed_buf, info["raw-input-rate"] or 0)
end

cache_recorder_timer = mp.add_periodic_timer(0.25, record_cache_stats)
cache_recorder_timer:kill()

curr_page = o.key_page_1
pages = {
    [o.key_page_1] = { idx = 1, f = default_stats, desc = "預設資訊" },
    [o.key_page_2] = { idx = 2, f = vo_stats, desc = "進階畫格時間", scroll = true },
    [o.key_page_3] = { idx = 3, f = cache_stats, desc = "快取統計" },
    [o.key_page_4] = { idx = 4, f = keybinding_info, desc = "按鍵綁定", scroll = true },
    [o.key_page_5] = { idx = 5, f = track_info, desc = "軌道資訊", scroll = true },
    [o.key_page_6] = { idx = 6, f = sync_stats, desc = "同步統計", overlay = true },
    [o.key_page_0] = { idx = 0, f = perf_stats, desc = "內部效能資訊", scroll = true },
}


local function record_sync(name, value)
    local samples = sync[name]
    sync.now = mp.get_time()
    samples.tail = samples.tail + 1
    samples.time[samples.tail] = sync.now
    samples.value[samples.tail] = value
    while samples.head < samples.tail and
          samples.time[samples.head + 1] <= sync.now - o.sync_window do
        samples.time[samples.head] = nil
        samples.value[samples.head] = nil
        samples.head = samples.head + 1
    end
end

-- 清掉畫面上的統計資訊（覆蓋層與 OSD 訊息的清法不同）
local function clear_screen()
    if overlay then mp.set_osd_ass(0, 0, "") else mp.osd_message("", 0) end
end

local function print_page(page, after_scroll)
    eval_ass_formatting()
    local to_overlay = o.persistent_overlay or pages[page].overlay and o.use_ass or false
    if to_overlay ~= overlay then
        clear_screen()
        overlay = to_overlay
    end
    local ass_content = pages[page].f(after_scroll)
    if overlay then
        mp.set_osd_ass(0, 0, ass_content)
    else
        mp.osd_message((o.use_ass and ass_start or "") .. ass_content,
                       display_timer.oneshot and o.duration or o.redraw_delay + 1)
    end
end

local function redraw_sync()
    if curr_page == o.key_page_6 then
        print_page(curr_page)
    end
end

update_scale = function ()
    local scale_with_video
    if o.vidscale == "auto" then
        scale_with_video = mp.get_property_native("osd-scale-by-window")
    else
        scale_with_video = o.vidscale == "yes"
    end

    local scale = 288 / 720
    local osd_height = mp.get_property_native("osd-height")
    if not scale_with_video and osd_height > 0 then
        scale = 288 / osd_height
    end
    font_size = o.font_size * scale
    border_size = o.border_size * scale
    shadow_x_offset = o.shadow_x_offset * scale
    shadow_y_offset = o.shadow_y_offset * scale
    plot_bg_border_width = o.plot_bg_border_width * scale
    if display_timer:is_enabled() then
        print_page(curr_page)
    end
end

local function scroll_delta(d)
    if display_timer.oneshot then display_timer:kill() ; display_timer:resume() end
    pages[curr_page].offset = (pages[curr_page].offset or 1) + d
    print_page(curr_page, true)
end
local function scroll_up() scroll_delta(-o.scroll_lines) end
local function scroll_down() scroll_delta(o.scroll_lines) end

local function reset_scroll_offsets()
    for _, page in pairs(pages) do
        page.offset = nil
    end
end
local function bind_scroll()
    if not scroll_bound then
        mp.add_forced_key_binding(o.key_scroll_up, "__forced_" .. o.key_scroll_up,
                                  scroll_up, {repeatable=true})
        mp.add_forced_key_binding(o.key_scroll_down, "__forced_" .. o.key_scroll_down,
                                  scroll_down, {repeatable=true})
        scroll_bound = true
    end
end
local function unbind_scroll()
    if scroll_bound then
        mp.remove_key_binding("__forced_"..o.key_scroll_up)
        mp.remove_key_binding("__forced_"..o.key_scroll_down)
        scroll_bound = false
    end
end

local add_page_bindings
local remove_page_bindings

local function filter_bindings()
    input.get({
        prompt = "濾鏡按鍵綁定：",
        opened = function ()
            searched_text = ""
            remove_page_bindings()
            bind_scroll()
        end,
        edited = function (text)
            reset_scroll_offsets()
            searched_text = text:lower()
            print_page(curr_page)
            if display_timer.oneshot then
                display_timer:kill()
                display_timer:resume()
            end
        end,
        closed = function ()
            searched_text = nil
            if display_timer:is_enabled() then
                add_page_bindings()
                print_page(curr_page)
                if display_timer.oneshot then
                    display_timer:kill()
                    display_timer:resume()
                end
            end
        end,
    })
end

local function bind_search()
    mp.add_forced_key_binding(o.key_search, "__forced_"..o.key_search, filter_bindings)
end

local function unbind_search()
    mp.remove_key_binding("__forced_"..o.key_search)
end

local function bind_exit()
    if not display_timer.oneshot then
        mp.add_forced_key_binding(o.key_exit, "__forced_" .. o.key_exit, function ()
            process_key_binding(false)
        end)
    end
end

local function unbind_exit()
    mp.remove_key_binding("__forced_" .. o.key_exit)
end

local function update_scroll_bindings(k)
    if pages[k].scroll then
        bind_scroll()
    else
        unbind_scroll()
    end

    if k == o.key_page_4 then
        bind_search()
    else
        unbind_search()
    end
end

add_page_bindings = function()
    local function a(k)
        return function()
            reset_scroll_offsets()
            update_scroll_bindings(k)
            curr_page = k
            print_page(k)
            if display_timer.oneshot then display_timer:kill() ; display_timer:resume() end
        end
    end
    for k, _ in pairs(pages) do
        mp.add_forced_key_binding(k, "__forced_"..k, a(k), {repeatable=true})
    end
    update_scroll_bindings(curr_page)
    bind_exit()
end

remove_page_bindings = function()
    for k, _ in pairs(pages) do
        mp.remove_key_binding("__forced_"..k)
    end
    unbind_scroll()
    unbind_search()
    unbind_exit()
end

process_key_binding = function(oneshot)
    reset_scroll_offsets()
    if display_timer:is_enabled() then
        if display_timer.oneshot and oneshot then
            display_timer:kill()
            print_page(curr_page)
            display_timer:resume()
        elseif not display_timer.oneshot and not oneshot then
            display_timer:kill()
            cache_recorder_timer:stop()
            mp.unobserve_property(record_sync)
            mp.unobserve_property(redraw_sync)
            init_sync()
            if tm_viz_prev ~= nil then
                mp.set_property_native("tone-mapping-visualize", tm_viz_prev)
                tm_viz_prev = nil
            end
            clear_screen()
            remove_page_bindings()
        end
    else
        if not oneshot and o.plot_tonemapping_lut then
            tm_viz_prev = mp.get_property_native("tone-mapping-visualize")
            mp.set_property_native("tone-mapping-visualize", true)
        end
        if not oneshot then
            cache_ahead_buf = {0, pos = 1, len = 50, max = 0}
            cache_speed_buf = {0, pos = 1, len = 50, max = 0}
            cache_recorder_timer:resume()
            for _, prop in ipairs(sync_props) do
                mp.observe_property(prop, "number", record_sync)
            end
            if o.plot_sync_every_frame then
                -- time-pos changes with every frame. Observed after the sync
                -- properties, it comes when their values are recorded.
                mp.observe_property("time-pos", "number", redraw_sync)
            end
        end
        display_timer:kill()
        display_timer.oneshot = oneshot
        display_timer.timeout = oneshot and o.duration or o.redraw_delay
        add_page_bindings()
        print_page(curr_page)
        display_timer:resume()
    end
end

display_timer = mp.add_periodic_timer(o.duration,
    function()
        if display_timer.oneshot then
            display_timer:kill() ; clear_screen() ; remove_page_bindings()
            if searched_text then
                input.terminate()
            end
        else
            print_page(curr_page)
        end
    end)
display_timer:kill()

mp.add_key_binding(nil, "display-stats", function() process_key_binding(true) end,
    {repeatable=true})

mp.add_key_binding(nil, "display-stats-toggle", function() process_key_binding(false) end,
    {repeatable=false})

for k, page in pairs(pages) do
    mp.add_key_binding(nil, "display-page-" .. page.idx, function()
        curr_page = k
        process_key_binding(true)
    end, {repeatable=true})

    mp.add_key_binding(nil, "display-page-" .. page.idx .. "-toggle", function()
        curr_page = k
        process_key_binding(false)
    end, {repeatable=false})
end

mp.register_event("video-reconfig",
    function()
        if display_timer:is_enabled() and not display_timer.oneshot then
            print_page(curr_page)
        end
    end)

if o.bindlist ~= "no" then
    mp.set_property("msg-level", "all=no,statusline=status")
    mp.set_property("term-osd", "force")
    mp.set_property_bool("msg-module", false)
    mp.set_property_bool("msg-time", false)
    mp.add_timeout(0, function()
        if o.bindlist:sub(1, 1) == "-" then
            o.no_ass_b0 = ""
            o.no_ass_b1 = ""
        end
        o.ass_formatting = false
        o.no_ass_indent = " "
        eval_ass_formatting()
        mp.osd_message(keybinding_info(false, true))
        mp.add_timeout(0, function()
            mp.command("flush-status-line no")
            mp.command("quit")
        end)
    end)
end

mp.observe_property("osd-height", "native", update_scale)
mp.observe_property("osd-scale-by-window", "native", update_scale)

local function update_property_cache(name, value)
    property_cache[name] = value
end

mp.observe_property('current-window-scale', 'native', update_property_cache)
mp.observe_property('display-names', 'string', update_property_cache)
mp.observe_property('hwdec-current', 'string', update_property_cache)