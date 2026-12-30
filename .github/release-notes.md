以 **mpv** 為核心、PotPlayer 般好上手的 Windows 影音播放器。可攜免安裝，介面支援正體中文、简体中文、English、日本語。

## 下載

下載下方的 `AmberPlayer-vX.Y.Z-win64.zip`，解壓到任何資料夾，執行 `AmberPlayer.exe` 即可。

- 系統需求：Windows 10／11 64 位元
- 壓縮檔內含：`AmberPlayer.exe`、`libmpv-2.dll`（mpv 核心）、`WebView2Loader.dll`、副檔名圖示、圖文操作手冊、看板娘圖片，以及**調整好的預設設定**（`portable_config\`：mpv.conf、霞鶩文楷／jf open 粉圓／Noto 字型、常用畫質著色器、背景圖片），解壓就能直接用
- **更新舊版**：用程式內 «右鍵 › 說明 › 檢查更新»，或只換 `AmberPlayer.exe`。不要整包解壓覆蓋，會蓋掉你的設定
- 以下元件不包含在壓縮檔內，需要時在程式內一鍵下載：
  - **yt-dlp**（網路影片）、**著色器**（畫質增強）、**VapourSynth**（補幀）：«右鍵 › 說明 › 檢查更新»
  - **AI 消人聲、AI 字幕**的執行程式與模型：第一次使用該功能時自動下載
- `-files.zip`（程式自動補檔用）和 `-debug.zip`（除錯資訊）一般使用者不需要下載

## 功能特色

- 🔍 **功能搜尋（F1）**：所有功能都能用關鍵字搜尋並直接執行
- 🎬 **情境模式**：動畫、電影、運動、音樂、網課、省電一鍵套用，也能依影片內容自動選擇
- 🖥️ **硬體自動調整**：依顯示卡、HDR 螢幕、聲音裝置、電池自動設定；`mpv.conf` 有寫的以你的設定為準
- 🎨 **多種外觀**：琥珀、琥珀娘（主畫面有看板娘）、ACG 磨砂、PotPlayer、Modern X、IINA、Apple、Windows 媒體播放器、YouTube、B 站等，深色／淺色、自訂主題色
- 🎵 **音樂播放頁**：大封面與同步歌詞（`.lrc` 或內嵌歌詞），點歌詞可跳轉
- 📖 **圖文操作手冊**：右鍵 › 說明 › 操作手冊
- 📝 **字幕**：智慧選擇、雙語字幕、字幕清單、線上搜尋、字型自動載入與檢查、依聲音自動對時（只有一部影片也行）、時間調整、機器翻譯
- 💬 **AI 字幕**：SenseVoice／Whisper 在本機產生字幕，可同時翻譯成第二字幕，支援 NVIDIA 顯示卡加速
- 🎤 **AI 消人聲（卡拉 OK）**：UVR MDX-Net 模型，支援顯示卡加速
- 🔴 **彈幕**：動畫瘋、B 站、niconico、YouTube 聊天室重播，本機彈幕檔自動載入
- 🖼️ **畫質**：ArtCNN、Anime4K、FSRCNNX 等著色器組合，MEMC 補幀 60fps，降噪、銳化、裁切黑邊、3D、360°
- 🌐 **網路串流**：YouTube、B 站等網址直接播放、巴哈姆特動畫瘋（付費會員）、網路攝影機 RTSP／RTMP／SRT、DLNA 與投放、IPTV、手機遙控
- 🛠️ **工具**：截圖、縮圖一覽、片段匯出 MP4／GIF／MP3、媒體資訊、書籤、A-B 循環、睡眠計時
- 📦 **可攜**：所有設定放在程式旁的 `portable_config\`，原本的 `mpv.conf`、`input.conf`、lua 腳本可直接使用

## 注意事項

- 程式沒有程式碼簽章，Windows 跳出「已保護您的電腦」時，按「其他資訊 › 仍要執行」。
- AI 消人聲需要 [Visual C++ 可轉散發套件](https://aka.ms/vs/17/release/vc_redist.x64.exe)；影音網站登入、動畫瘋需要 WebView2 執行階段（Windows 11 內建）。
- 動畫瘋遵守服務條款：不略過廣告、不提供下載、最高 2 倍速。

完整說明請見 [README](https://github.com/Hiura-Souji/AmberPlayer#readme)，第三方元件授權見 [THIRD_PARTY_NOTICES](https://github.com/Hiura-Souji/AmberPlayer/blob/main/THIRD_PARTY_NOTICES.md)。

---

**格雷資訊** · [grayfree.tw](https://grayfree.tw) · 如果這個播放器對你有幫助，歡迎[贊助支持](https://portaly.cc/grayfree/support) ☕
