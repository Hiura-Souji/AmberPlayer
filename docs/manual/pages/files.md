# 資料夾與檔案
> 設定

所有設定都在程式旁邊，整個資料夾複製到隨身碟或別台電腦就能用。

| 位置 | 內容 |
|---|---|
| `AmberPlayer.exe` | 主程式 |
| `libmpv-2.dll` | mpv 核心 |
| `icons` | 檔案類型圖示 |
| `mascot` | 看板娘「琥珀娘」的圖片 |
| `runtime` | Vulkan 執行元件，系統沒有時才會用到 |
| `yt-dlp` | 播放網址用，需要時下載 |
| `vapoursynth` | 補幀、AI 超解析用，需要時下載 |
| `ai` | AI 消人聲、AI 字幕的程式與模型 |
| `portable_config` | 你的所有設定 |

## portable_config 裡面

| 檔案 | 內容 |
|---|---|
| `AmberPlayer.ini` | 介面設定 |
| `mpv.conf` | 播放設定 |
| `input.conf` | 快捷鍵 |
| `idle.ini` | 初始頁自訂 |
| `themes` | 自訂主題 |
| `fonts` | 字幕和提示用的字型 |
| `shaders` | 著色器 |
| `scripts` | mpv 腳本 |

## 備份

只要備份 `portable_config` 就夠了。

!warn 如果登入過影音網站，這個資料夾也包含登入資料，不要傳給別人。

## 檔案關聯

«偏好設定 › 一般 › 檔案關聯» 可以選擇要用琥珀影音開啟的格式，並挑選圖示樣式。只影響目前的使用者，不需要系統管理員權限。
