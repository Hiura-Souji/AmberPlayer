# 第三方元件與授權

琥珀影音本身以 [GPL-3.0](LICENSE) 授權。發行包內附或程式會下載的第三方元件，依各自的授權條款散佈，著作權屬於原作者。

## 隨發行包附上

### 核心

| 元件 | 授權 | 來源 |
|---|---|---|
| libmpv（`libmpv-2.dll`，含 FFmpeg、libplacebo、libass 等） | GPL-2.0+／LGPL-2.1+（依編譯選項） | [mpv](https://mpv.io/)、Windows 版由 [shinchiro/mpv-winbuild-cmake](https://github.com/shinchiro/mpv-winbuild-cmake) 編譯 |
| WebView2Loader.dll | Microsoft WebView2 SDK 授權（允許隨應用程式散佈） | [Microsoft.Web.WebView2](https://www.nuget.org/packages/Microsoft.Web.WebView2) |
| Vulkan 執行元件（`runtime\vulkan-1.dll`；系統沒有時才會用到） | Apache-2.0／MIT，全文見 `licenses\VulkanRT-License.txt` | [Khronos Group／LunarG Vulkan Runtime](https://vulkan.lunarg.com/) |
| earshot（人聲偵測，含模型權重；編進主程式，「自動對時（只有一部影片）」用） | MIT 或 Apache-2.0 | [pykeio/earshot](https://github.com/pykeio/earshot) |

### 字型（`portable_config\fonts\`）

詳細著作權聲明與授權全文見 `portable_config\fonts\LICENSE.txt`。

| 字型 | 授權 | 來源 |
|---|---|---|
| 霞鶩文楷 TC、霞鶩文楷等寬 TC | SIL OFL 1.1 | [lxgw/LxgwWenkaiTC](https://github.com/lxgw/LxgwWenkaiTC) |
| jf open 粉圓 2.1 | SIL OFL 1.1 | [justfont/open-huninn-font](https://github.com/justfont/open-huninn-font) |
| Noto Emoji | SIL OFL 1.1 | [googlefonts/noto-emoji](https://github.com/googlefonts/noto-emoji) |
| Noto Sans、Noto Naskh Arabic | Apache-2.0 | [notofonts](https://github.com/notofonts) |
| Noto Sans CJK（簡中、日文、韓文） | Apache-2.0 | [notofonts/noto-cjk](https://github.com/notofonts/noto-cjk) |

### 著色器（`portable_config\shaders\`）

整理自 [hooke007/mpv_PlayKit](https://github.com/hooke007/mpv_PlayKit)。每個檔案開頭都保留原作者的著作權與授權聲明。

| 著色器 | 作者 | 授權 |
|---|---|---|
| Anime4K（`Anime4K_*`） | bloc97 | MIT |
| ArtCNN 架構（`Ani\*_ArtCNN_*`） | Joao Chrisostomo | MIT |
| Ani4Kv2／AniSD 模型權重（`Ani\*`） | Sirosky | **CC BY-NC 4.0（禁止商業使用）** |
| FSRCNNX（`FSRCNNX_*`） | igv | LGPL-3.0+ |
| NNEDI3（`EDI\nnedi3_*`） | bjin | LGPL-3.0+ |
| k7 modernAnime（`ESRGAN\k7_*`） | hooke007 | MIT |
| Adaptive Sharpen（`Adaptive_sharpen\*`） | bacondither | BSD-2-Clause |
| Snapdragon GSR（`QCOM\*`） | Qualcomm（mpv 移植：hooke007） | BSD-3-Clause，見檔頭連結 |

LGPL-3.0 全文見 `licenses\LGPL-3.0.txt`，Apache-2.0 全文見 `licenses\Apache-2.0.txt`。

### 腳本（`portable_config\scripts\`）

| 腳本 | 說明 | 授權 | 來源 |
|---|---|---|---|
| `stats_plus.lua` | 統計資訊（按 i 顯示），以 mpv 內建 stats.lua 為基礎，經 mpv_PlayKit 與格雷資訊修改、中文化並加入更多資訊 | MIT | [Argon-/mpv-stats](https://github.com/Argon-/mpv-stats)、[mpv](https://github.com/mpv-player/mpv)、[hooke007/mpv_PlayKit](https://github.com/hooke007/mpv_PlayKit) |

### 插圖

| 內容 | 來源 |
|---|---|
| 看板娘「琥珀娘」的立繪、主題穿搭、節慶服裝（`mascot\`）與待機背景（`portable_config\backgrounds\amber-*.jpg`） | 格雷資訊用 AI 繪圖工具（Google Gemini、Google Antigravity）產生，再去背、整理 |
| 節慶標誌（編進主程式） | 格雷資訊用 AI 繪圖工具（OpenAI ChatGPT）產生，再對齊、整理 |
| 隨附自訂主題「貓耳娘」「狐耳娘」「兔耳娘」的背景圖（`portable_config\themes\*_night.jpg`、`*_day.jpg`） | 格雷資訊用 AI 繪圖工具（OpenAI ChatGPT）產生，再裁切、壓縮 |

### 設定

`portable_config\profiles.conf` 與 `mpv.conf` 的部分設定參考自 [hooke007/mpv_PlayKit](https://github.com/hooke007/mpv_PlayKit)（mpv-lazy 懶人包）。

## 使用時才下載（不在發行包內）

| 元件 | 授權 | 來源 |
|---|---|---|
| yt-dlp | Unlicense | [yt-dlp/yt-dlp](https://github.com/yt-dlp/yt-dlp) |
| ONNX Runtime（DirectML） | MIT | [microsoft/onnxruntime](https://github.com/microsoft/onnxruntime) |
| UVR MDX-Net 模型 | MIT | [Anjok07/ultimatevocalremovergui](https://github.com/Anjok07/ultimatevocalremovergui) |
| whisper.cpp | MIT | [ggml-org/whisper.cpp](https://github.com/ggml-org/whisper.cpp) |
| Whisper 模型 | MIT | [openai/whisper](https://github.com/openai/whisper) |
| Silero VAD | MIT | [snakers4/silero-vad](https://github.com/snakers4/silero-vad) |
| sherpa-onnx | Apache-2.0 | [k2-fsa/sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) |
| AutoEq 的耳機型號清單與校正設定（「耳機校正」選型號時才下載） | MIT | [jaakkopasanen/AutoEq](https://github.com/jaakkopasanen/AutoEq)（量測資料來自 oratory1990、crinacle、Rtings 等，各筆在清單裡標明來源） |
| SenseVoice 模型 | FunASR 模型授權 | [FunAudioLLM/SenseVoice](https://github.com/FunAudioLLM/SenseVoice) |
| CUDA 執行元件 | NVIDIA CUDA EULA（允許隨應用程式散佈） | 隨 whisper.cpp 官方發行包 |
| VapourSynth、MVTools、Python embeddable | LGPL-2.1／GPL-2.0／PSF | [vapoursynth.com](https://www.vapoursynth.com/) |
| vs-mlrt 的 ONNX Runtime 外掛（含 ONNX Runtime、DirectML） | GPL-3.0／MIT／Microsoft DirectML 授權條款 | [AmusementClub/vs-mlrt](https://github.com/AmusementClub/vs-mlrt) |
| 2x_AnimeJaNai HD V3.1 模型 | CC BY-NC-SA 4.0（限非商業用途；由使用者安裝時直接從原作者下載） | [the-database/mpv-AnimeJaNai](https://github.com/the-database/mpv-AnimeJaNai) |
| 其他著色器 | 依各檔案 | [hooke007/mpv_PlayKit](https://github.com/hooke007/mpv_PlayKit) |
