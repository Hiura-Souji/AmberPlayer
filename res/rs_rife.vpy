# 琥珀影音 補幀（RIFE AI，ncnn Vulkan，用顯示卡運算）
# mpv 會提供 video_in、container_fps、display_fps；MODEL_PATH 由程式寫入
import vapoursynth as vs
core = vs.core

MODEL_PATH = r"@@MODEL@@"

clip = video_in
src = container_fps if container_fps and container_fps > 1 else 23.976
disp = display_fps if display_fps and display_fps > 1 else 60.0
# 只補成 2 倍（24→48、30→60），不追螢幕更新率：144Hz 螢幕要補成 6 倍，顯示卡一定跟不上
dst = min(disp, src * 2)

# 來源已接近螢幕更新率，或解析度超過 1080p（RIFE 太吃效能），就不處理
if dst < src * 1.5 or clip.width * clip.height > 1920 * 1088:
    clip.set_output()
else:
    fps_den = 1000
    clip = core.std.AssumeFPS(clip, fpsnum=int(round(src * fps_den)), fpsden=fps_den)
    # 場景切換時不補（避免兩個不同畫面混在一起）
    use_sc = hasattr(core, "misc")
    if use_sc:
        clip = core.misc.SCDetect(clip, threshold=0.1)
    fmt = clip.format.id
    matrix = "709" if clip.height >= 720 else "170m"
    rgb = core.resize.Bicubic(clip, format=vs.RGBS, matrix_in_s=matrix)
    rgb = core.rife.RIFE(rgb, model_path=MODEL_PATH, fps_num=int(round(dst * fps_den)), fps_den=fps_den, gpu_thread=2, sc=use_sc)
    clip = core.resize.Bicubic(rgb, format=fmt, matrix_s=matrix)
    clip.set_output()
