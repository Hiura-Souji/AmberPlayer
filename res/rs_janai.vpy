# 琥珀影音 AI 超解析（AnimeJaNai 模型，ONNX Runtime，用顯示卡運算）
# mpv 會提供 video_in；下面幾個全大寫的值由程式寫入
import vapoursynth as vs
core = vs.core

MODEL_PATH = r"@@MODEL@@"
# "DML"＝DirectML（顯示卡，NVIDIA／AMD／Intel 都可以）；空字串＝CPU（非常慢，只用來測試）
PROVIDER = "@@PROVIDER@@"
# DirectML 用第幾張顯示卡（DXGI 列舉順序）
DEVICE_ID = @@DEVICE@@
# 同時跑幾份模型
STREAMS = @@STREAMS@@

clip = video_in

# 超過 1080p 的影片不處理：放大 2 倍會變成 8K，沒有意義也跑不動
if clip.width > 1920 or clip.height > 1088:
    clip.set_output()
else:
    # 與 mpv 對沒有標示的影片的預設一致：720p 以上當 BT.709，其餘當 BT.601
    matrix = "709" if clip.height >= 720 else "170m"
    # 模型吃的是 16 位元浮點數的 RGB（0～1）
    rgb = core.resize.Bicubic(clip, format=vs.RGBH, matrix_in_s=matrix)
    up = core.ort.Model(rgb, network_path=MODEL_PATH, provider=PROVIDER, device_id=DEVICE_ID, num_streams=STREAMS, fp16=False)
    # mpv 會沿用輸入影片的色彩標示，所以轉回去時用同一個矩陣；10 位元輸出避免漸層出現色帶
    clip = core.resize.Bicubic(up, format=vs.YUV420P10, matrix_s=matrix)
    clip.set_output()
