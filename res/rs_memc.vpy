# 琥珀影音 補幀（MVTools 動態補償）
# mpv 會提供 video_in、container_fps、display_fps
import vapoursynth as vs
core = vs.core

clip = video_in
src = container_fps if container_fps and container_fps > 1 else 23.976
# 最多補到 60fps（高更新率螢幕補成 144fps 的話 CPU 會跟不上）
dst = min(display_fps if display_fps and display_fps > 1 else 60.0, 60.0)

# 來源已接近螢幕更新率，或解析度太高（效能不足），就不處理
if src >= dst * 0.9 or clip.width * clip.height > 2560 * 1440:
    clip.set_output()
else:
    fps_den = 1000
    clip = core.std.AssumeFPS(clip, fpsnum=int(round(src * fps_den)), fpsden=fps_den)
    sup = core.mv.Super(clip, pel=1, hpad=16, vpad=16)
    bv = core.mv.Analyse(sup, blksize=16, overlap=8, isb=True, search=3)
    fv = core.mv.Analyse(sup, blksize=16, overlap=8, isb=False, search=3)
    clip = core.mv.BlockFPS(clip, sup, bv, fv, num=int(round(dst * fps_den)), den=fps_den, mode=3, thscd2=48)
    clip.set_output()
