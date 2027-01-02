<p align="center">
  <img src="docs/icon.png" width="128" alt="Amber Player">
</p>

<h1 align="center">Amber Player 琥珀影音</h1>

<p align="center">
  <a href="README.md">繁體中文</a> ｜ <a href="README.zh-CN.md">简体中文</a> ｜ <b>English</b> ｜ <a href="README.ja.md">日本語</a>
</p>

<p align="center">
  A Windows media player built on <b>mpv</b>, as easy to pick up as PotPlayer<br>
  Rust + native Win32 UI · portable, no install · 正體中文 / 简体中文 / English / 日本語
</p>

<p align="center">
  <a href="https://github.com/Hiura-Souji/AmberPlayer/releases/latest"><b>Download the latest version</b></a>　·　<a href="CHANGELOG.md">Changelog (Chinese)</a>　·　<a href="https://github.com/Hiura-Souji/AmberPlayer/issues">Report an issue</a>
</p>

<p align="center">
  <img src="docs/manual/img/home_acg_dark.png" width="90%" alt="ACG Frosted theme">
</p>

<p align="center"><sub>The screenshots show the Traditional Chinese interface. The player itself can be switched to English.</sub></p>

<table>
  <tr>
    <td width="50%"><img src="docs/manual/img/home_amber.png" alt="The default Amber theme"></td>
    <td width="50%"><img src="docs/manual/img/music_dark.png" alt="Music page with synced lyrics"></td>
  </tr>
  <tr>
    <td align="center">The default "Amber I" theme</td>
    <td align="center">Music page with synced lyrics</td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/manual/img/home_acg_light.png" alt="ACG Frosted theme, light"></td>
    <td width="50%"><img src="docs/manual/img/theme_potplayer.png" alt="PotPlayer theme"></td>
  </tr>
  <tr>
    <td align="center">ACG Frosted, light</td>
    <td align="center">PotPlayer theme</td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/manual/img/partial.png" alt="An incomplete video: missing ranges are marked in red on the seek bar"></td>
    <td width="50%"><img src="docs/manual/img/menu.png" alt="Right-click menu"></td>
  </tr>
  <tr>
    <td align="center">Half-downloaded videos play too; red marks the missing ranges</td>
    <td align="center">A clearly grouped right-click menu</td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/manual/img/library.png" alt="Media library: a wall of movies and series"></td>
    <td width="50%"><img src="docs/manual/img/karaoke.png" alt="Karaoke lyrics filling in word by word"></td>
  </tr>
  <tr>
    <td align="center">Media library: movies and series as tiles, with your progress remembered</td>
    <td align="center">Karaoke lyrics that fill in word by word</td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/manual/img/download.png" alt="Download online video/audio"></td>
    <td width="50%"><img src="docs/manual/img/cast.png" alt="Cast to TV: DLNA and Chromecast"></td>
  </tr>
  <tr>
    <td align="center">Download online video and music</td>
    <td align="center">Cast to TV (DLNA / Chromecast), with automatic transcoding</td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/manual/img/play.png" alt="Playback: format badges at the top-right and the source info strip above the control bar"></td>
    <td width="50%"><img src="docs/manual/img/prefs_hdr.png" alt="The HDR & Dolby Vision page in Preferences"></td>
  </tr>
  <tr>
    <td align="center">Format badges and the source info strip: the source format and the actual output at a glance</td>
    <td align="center">HDR and Dolby Vision settings on one page</td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/manual/img/home_kohaku.png" alt="The Amber-chan theme: the mascot stands on the right of the main screen"></td>
    <td width="50%"><img src="docs/manual/img/prefs.png" alt="Preferences: categories on the left, search at the top"></td>
  </tr>
  <tr>
    <td align="center">The Amber-chan theme: the mascot stands on the main screen and changes outfit when clicked</td>
    <td align="center">Preferences: categories on the left, search at the top; the classic layout is still available</td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/manual/img/theme_seasons_dark.jpg" alt="The Seasons theme: the cherry-blossom path in the dark version"></td>
    <td width="50%"><img src="docs/manual/img/theme_seasons_light.jpg" alt="The Seasons theme: the maple shrine in the light version, with the character saying a line"></td>
  </tr>
  <tr>
    <td align="center">The Seasons theme: one theme with seven scenes; the dark version is night</td>
    <td align="center">Click the idle screen to switch to the next scene and hear a line (the light version is daytime)</td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/manual/img/theme_kitsune.jpg" alt="The fox-ear theme"></td>
    <td width="50%"><img src="docs/manual/img/prefs_thememaker.png" alt="The Theme maker page in Preferences"></td>
  </tr>
  <tr>
    <td align="center">Cat-ear, fox-ear and rabbit-ear themes are bundled; more can be installed from the theme library</td>
    <td align="center">Theme maker: build your own theme in Preferences and export it as a theme pack to share</td>
  </tr>
</table>

<p align="center">
  <img src="docs/manual/img/themelib.png" width="90%" alt="Get more themes: search and list on the left, preview and description on the right"><br>
  Get more themes: browse the theme library inside the player, type to search, install with one click
</p>

<p align="center">
  <img src="docs/manual/img/festival.png" width="90%" alt="Festive logos"><br>
  During holidays, the logo on the idle screen changes to a festive version
</p>

<p align="center">
  <img src="docs/manual/img/kohaku_outfits.png" width="90%" alt="Festival outfits of the mascot Amber-chan"><br>
  Amber-chan, the mascot, dresses up for holidays
</p>

---

## Introduction

mpv has top-tier picture quality and format support, but it has almost no interface and every setting lives in a text file. PotPlayer is easy to use, but it has so many features that they are hard to find, and its settings do not adapt to your PC.

Amber Player aims for the best of both:

- **The mpv core**: decoding, rendering, shaders and scripts are all handled by libmpv, so your existing `mpv.conf`, `input.conf` and lua scripts work as they are.
- **The feel of PotPlayer**: a big right-click menu, a custom-drawn control bar, a playlist panel and plenty of practical features.
- **Features you can find**: press **F1** and type "subtitle", "speed" or "vocal" to find any feature and run it right away.
- **Adapts to your PC**: detects your GPU, HDR display, audio device and laptop battery, then picks suitable settings. No need to study mpv options.

## Highlights

| | |
|---|---|
| 🔍 **Command search (F1)** | Every menu command is searchable, in Chinese or English; press Enter to run it |
| 🎬 **Scene modes** | Anime, Movie, Sports, Music, Lecture and Power saving in one click, or chosen automatically from the video |
| 🖥️ **Automatic hardware tuning** | Settings follow your GPU tier, HDR and audio device; mpv.conf is checked for settings that do not suit this PC |
| 🎤 **AI vocal removal (karaoke)** | UVR MDX-Net models with GPU acceleration; switches to the instrumental track when processing finishes |
| 💬 **AI subtitles** | Generates subtitles locally with SenseVoice / Whisper for videos that have none, and can translate them into a second subtitle |
| 🔴 **Danmaku** | Bullet comments from Bahamut Anime, Bilibili, niconico and YouTube chat replay; local danmaku files load automatically |
| 🎨 **Many looks** | Amber-chan, ACG Frosted, PotPlayer, Modern X, IINA, Windows Media Player, YouTube, Bilibili, Apple and more; the control bar layout changes with the theme |
| 🧡 **Amber-chan, the mascot** | She stands on the main screen of her own theme: click her and she changes outfit and says a line, and on holidays she dresses for the occasion. She also appears in About and the welcome setup, and can be turned off |
| 🖌️ **Theme maker and theme library** | Build your own theme in Preferences: colors, background, frosted glass, a character, several scenes and lines, then export it as a theme pack; or browse the [theme library on GitHub](https://github.com/Hiura-Souji/AmberPlayer-Themes) inside the player, search it, look at the previews and install a theme with one click. Cat ears, fox ears, rabbit ears and Seasons are bundled |
| 🤖 **AI control interface (MCP)** | Off by default. When on, an AI assistant that supports MCP (Claude, Codex, Gemini and others) can operate the player directly: playback, seeking, opening files, playlist, tracks. Local connections only |
| 🎵 **Music page** | Large cover art and synced lyrics (`.lrc` or embedded, bilingual supported); click a line to jump to it; lyrics with word timing fill in word by word, karaoke style |
| ⬇️ **Download online video/audio** | Paste a URL to save video or music: queued parallel downloads, quality and format choice, MP3 conversion, subtitles, playlists (yt-dlp) |
| 🗂️ **Media library** | Turns your video folders into a wall of movies and series, groups episodes, remembers where you stopped, and continues with the next episode in one click |
| 🕶️ **Private playback** | Like a browser's private window: no recent files, URLs or resume positions are kept, and saved logins are not used |
| ✨ **Enhancement and frame interpolation** | ArtCNN, Anime4K and other shaders, RIFE AI interpolation, NVIDIA RTX Video Super Resolution / RTX HDR; experimental: AnimeJaNai AI upscaling |
| 🎞️ **HDR, Dolby Vision and home theater** | Dolby Vision (including dual-layer FEL) and HDR output or conversion to SDR, format badges and a source info strip, audio passthrough; experimental: passthrough auto-detection, DVD / Blu-ray disc menus, display refresh rate matched to the video |
| 🧩 **Plays incomplete files** | Half-downloaded, partly missing or damaged files play directly; the seek bar marks the missing ranges, gaps are skipped, and playback waits when the rest has not been downloaded yet |
| 📸 **Screenshots and export** | One-click screenshot from the camera button (with subtitles, original resolution); export an A-B clip as MP4 / GIF / MP3, or convert the whole file |
| 🎄 **Festive logos** | For 16 holidays including Christmas, Lunar New Year and Mid-Autumn, the idle-screen logo changes to a festive version; holidays follow your region (Taiwan, Mainland China, Japan, UK, international), each theme has its own set, and you can pin the one you like |
| 📝 **Subtitle toolbox** | Automatic font loading, font check, audio-based resync (works with a single video too), timing tools, dual subtitles, online search, machine translation |
| 🌐 **Network streaming** | Plays YouTube, Bilibili and other URLs directly (yt-dlp), IP cameras over RTSP / RTMP / SRT, DLNA, IPTV, LAN folders, phone remote |
| 📺 **Cast to TV** | Cast to a DLNA TV or Chromecast; formats the TV cannot play are transcoded automatically, and subtitles are burned into the picture |
| 📖 **Illustrated manual** | 37 pages with screenshots, contents, index and search: Right-click › Help › Illustrated manual. Available in English, Japanese, Traditional and Simplified Chinese; the one matching the interface language is opened |
| 📦 **Portable** | All settings live in a folder next to the program; copy it to a USB drive and take it with you |

---

## Features

### Playback and controls

- **Command search** (F1 or Ctrl+K, top of the right-click menu): type a keyword to list matching features instantly, with their menu location, shortcut and whether they are currently on.
  English keywords (`subtitle`, `speed`) work in the Chinese interface too; with nothing typed, your recently used commands are listed first.
- **Hold → temporary speed-up**: a short press of → seeks as usual; holding it for more than 0.35 seconds plays at 2× until you let go (the Bilibili / YouTube habit). It can be turned off in Preferences › Controls & keys.
- **Everyday features**: Go to time (Ctrl+G, accepts `1:23:45`, `90`, `+30`, `-10`), bookmarks (Ctrl+B, saved per file, with a manager),
  frame stepping (`.` / `,`), A-B loop, rotate / flip / zoom, action after playback (pause, close, sleep, shut down), sleep timer,
  opening DVD (VIDEO_TS) / Blu-ray (BDMV) / folders, archives (zip / rar / 7z / cbz), and showing the current file in Explorer.
- **Time display**: click the time on the control bar to switch between "Elapsed / total", "Elapsed / remaining" and "Countdown", or choose it in Preferences › On-screen display.
- **Floating control bar**: in fullscreen or floating mode the bar only appears when the mouse moves to the bottom of the picture, so it never covers the video; seek-bar thumbnails are shown above it.
- **Skip intro and outro**: chapters named OP / ED / intro / outro are skipped automatically; without chapters you can use "Skip 85 seconds".
- **Mouse gestures**: drag left / right to seek, drag up / down for volume; double-click the left or right side of the picture for ±10 seconds, and the middle for fullscreen.
- **Mouse buttons** (Preferences › Controls & keys): give Left click, the middle button and the two side buttons an action each (play / pause, fullscreen, mute, previous, next, screenshot…). By default the buttons follow the key settings (input.conf; the bundled settings bind nothing to a left click). Once Left click has an action, the player waits about 0.3 seconds to make sure it is not a double click, so double-click fullscreen keeps working.
- **Mini mode** (Ctrl+M): shrinks to a small always-on-top window in a corner of the screen with the control bar hidden.
- **Single instance**: double-clicking a file hands it to the player that is already open; "Add to Amber Player playlist" in the Explorer right-click menu appends to the end of the list.
- **Taskbar integration**: the taskbar button shows playback progress, and the thumbnail preview has previous, rewind, stop, play, forward, next and fullscreen buttons.
- **mpv-compatible controls**: keyboard and mouse input is all forwarded to mpv, so `input.conf`, uosc and scripts keep working; mpv options can be passed on the command line
  (`AmberPlayer.exe --fs --sub-file=a.ass movie.mkv`).

### Playlist

- Docked panel on the right (F6): double-click to play, Delete to remove, drag to reorder, search (Ctrl+F / F3), and automatic scrolling to the current item.
- Videos in the same folder are added to the list automatically (PotPlayer behavior); sorting supports natural order (episode 2 before episode 10), date, size and shuffle.
- **My playlists**: save several playlists (`.m3u8`) and open them in one click.
- Multi-part videos, collections and YouTube playlists are expanded automatically.

### Media library

- Right-click › Media library…: add the folders that hold your videos and they are arranged into a wall of tiles, with thumbnails generated automatically.
- Several episodes in one folder become a single series tile (season folders are merged too); click it to see the episodes. A video on its own is a movie.
- Remembers where you are in each title: movies resume from where you stopped, series pick the next episode, and "Continue watching" lists what you left halfway.
- Titles come from folder and file names; Kodi-style `poster.jpg`, `movie.nfo` / `tvshow.nfo` are supported. Nothing is fetched from the internet.

### Appearance and themes

Themes change more than colors: **the control bar layout, idle screen, corner radius and font** all follow. Dark / Light is switched at the top of the menu and applies to every theme:

| Theme | Control bar | Idle screen |
|---|---|---|
| Amber I (default) | Centered layout inspired by IINA: play button in the middle, full set of buttons, filling the width, with the Windows title bar | Welcome screen (resume, recent files) |
| Amber II | Standard two rows (seek bar on top, buttons below) with amber accents | Welcome screen |
| PotPlayer | Seek bar + volume on top, ▶ ■ ⏮ ⏭ ⏏ and time below, yellow on hover | Large gray circle with a play button |
| Modern X | Big title, thin seek bar, centered buttons, chapter marks; a vertical toolbar on the left (floating in fullscreen) | Left toolbar + centered triangle |
| IINA | Centered floating panel (play button in the middle, volume on the left, other buttons on the right), time at both ends of the seek bar | Welcome screen |
| Apple | Floating rounded control bar; the main window and dialogs get macOS-style frames | Welcome screen |
| Windows Media Player, KMPlayer, GOM Player, YouTube, Bilibili | Each one's classic layout | Each one's own style |
| Midnight purple, Sakura pink, Forest green | Color themes | Welcome screen |
| ACG Frosted | Floating rounded panel with the seek bar on its top edge | Frosted cards, with the right side left for a background image (five are included; you can use your own) |
| Amber-chan | Same layout as ACG Frosted, with an amber accent | Frosted cards, with the mascot Amber-chan standing on the right (clickable); the theme has its own background image |

- The right-click menu is kept as lean as PotPlayer's: Open / Playback / Video / Audio / Subtitles / Playlist / Scene mode / Screenshots & export, then Window, Appearance, Preferences and Help (Check for updates and Clear cache are under Help). Related features are grouped in submenus such as "Audio effects", "Vocal removal", "Subtitle adjustments" and "Advanced picture". Language, file associations, shortcuts, config files, idle screen, mouse wheel, opacity, UI font and so on live in the pages of Preferences (F5); the F1 command palette still finds them all.
- Right-click › Appearance: Dark / Light at the top, with the themes in a "Themes" submenu, each listed once; "Accent color" changes the highlight color (8 presets, or any color from the color dialog) for every theme. The same menu also holds the control bar style, the floating control bar and the left toolbar.
- **Customizing the idle screen** («Preferences › Idle screen», with a live preview at the top; finer details can be edited in `portable_config\idle.ini`, and changes apply as soon as the file is saved):
  - Replace the logo with your own image (png / jpg / bmp / gif / ico), resize it or hide it. Image paths can be absolute, or relative to `portable_config` (for example `images\logo.png` or `~~/images/logo.png`), so the whole folder still works after moving to another PC.
  - Title text, color and size; the version line and the hint text can be replaced with your own text or hidden (`{app}`, `{version}` and `{mpv}` are available).
  - Background color and background image (filled and cropped, with adjustable dimming); secondary text color. Five background images are included, and any image you put in `portable_config\backgrounds\` is listed in the "Background image" menu.
- **Festive logos**: on holidays, the idle-screen logo changes to a festive version (a Santa hat, lanterns, a rice dumpling on a string…). Each theme's logo has its own set, in exactly the usual position. There are 16 holidays: New Year, Lunar New Year, Lantern Festival, Valentine's Day, Children's Day, Mother's Day, Dragon Boat Festival, Mid-Autumn Festival, Teachers' Day, Double Ninth Festival, Halloween and Christmas, plus Japan's Setsubun, Hinamatsuri, Tanabata and summer festival. Children's Day, Teachers' Day and Mother's Day fall on different dates around the world, so holidays follow a region: the Chinese and Japanese interfaces use their own, other languages use the Windows region, and you can choose one yourself in «Preferences › Appearance & window › Holiday region». On the same page, «Festive logo and outfit» lets you choose automatic, off, or pin a specific one; nothing is shown if you have customized or hidden the logo.
- **Amber-chan, the mascot**: she stands on the right of the main screen in the Amber-chan theme (dark and light). Click her and she changes outfit and says a line; on holidays she wears an outfit for that holiday. She also appears in the About window, the welcome setup and the empty playlist, and her outfit in the welcome setup follows the theme color. Turn her off completely in «Preferences › Appearance & window › Show the mascot “Amber-chan”».
- **Preferences** (F5): categories on the left, a search box at the top, and tabs for the pages inside a category. If you prefer the old one, switch back in «Preferences › Appearance & window › Preferences layout»; «Control style» on the same page restores the system look of buttons and lists. mpv.conf and input.conf can be edited in the built-in editor.
- **The control bar style can be chosen separately**, and «Appearance › Customize control bar buttons» lets you tick which buttons to show, and buttons that are not shown stay available under "⋯" on the control bar; in windowed mode the bar spans the full width, while the floating panel in fullscreen has a maximum width.
- **Custom themes**: «Preferences › Theme maker» builds a theme without editing files (accent color, background image, frosted glass, control bar and idle screen styles, colors by part); changes show at once and are saved, and one button creates the dark / light version or exports a theme pack. You can also write one by hand: put an `.ini` file in `portable_config\themes\`; `base=iina` starts from a built-in theme so you only change some colors (see the example file `範例主題.ini` that is written there on first run). Add `glass=yes` for the frosted effect, and `bg_image=` to bring your own background image. Two files named as a pair (`my.ini`, `my_light.ini`) form a dark / light set, and a theme with several files can live in its own subfolder. Three kemonomimi themes (cat ears, fox ears and rabbit ears, each in dark and light) are bundled; use them as they are or as examples. Drag a theme pack (`.ambertheme`) onto the window to install it, and use «Appearance › Custom themes › Export current theme…» to pack your own theme into one file for sharing.
- **Theme library**: «Appearance › Custom themes › Get more themes…» browses themes shared in the [theme library on GitHub](https://github.com/Hiura-Souji/AmberPlayer-Themes), each with a preview image and a description, and installs them with one click. A search box above the list filters it by name, author, tag or description.
- **A character and scenes of the theme's own**: a custom theme can bring its own character pictures, lines (per language) and several backgrounds as scenes; a click on the idle screen switches to the next one and shows a line. The small character on an empty playlist, the theme icon and the author can be set too, all with buttons on «Preferences › Theme maker (characters)». Four example themes are bundled: cat ears, fox ears, rabbit ears and Seasons (one girl in seven seasonal scenes).
- **Program icon that follows the theme**: the title-bar and taskbar icon takes the accent color of the theme (with a cat-ear shape for ACG-style themes); shortcuts on the desktop, in the Start menu and pinned to the taskbar can change with it.
- **Music page**: when playing music it shows a large cover, the title and synced lyrics (an `.lrc` with the same name, or embedded lyrics; click a line to jump) over a blurred cover. It is on by default in the ACG Frosted theme; for other themes turn on "Music page (cover and lyrics)" under Audio › Music mode (visualization).
  When the lyric file has word timing (enhanced LRC, `<00:12.30>word` or `word[00:12.30]`), the line being sung fills in word by word; under "Karaoke lyric fill" ordinary lyrics can also be filled by estimating each line, or the effect can be turned off.
- Dialogs, menus and scroll bars all follow the theme colors; the UI font, font size and window opacity are adjustable.

### Scene modes (one-click presets)

Right-click › Scene mode, or press F1 and search for the mode name:

| Mode | What it does |
|---|---|
| Anime | Debanding and smooth playback (no interpolation by default, to avoid distorted lines); when the video is smaller than the screen, adds anime-specific upscaling (ArtCNN / Anime4K) |
| Movie | High-quality upscaling (FSRCNNX or ewa_lanczossharp), less 24 fps judder, clearer dialogue for 5.1 / 7.1 sources |
| Sports / games | Frame interpolation (RIFE AI on high-end GPUs, MVTools otherwise) + light sharpening |
| Music | ReplayGain for even volume, visualization for audio-only files |
| Lecture / talk | Dialogue boost + volume leveling + sharpening |
| Power saving | All effects off, hardware decoding |
| Standard | Back to your original settings |

- **Automatic choice** (on by default): audio only → Music; embedded ASS subtitles or a fansub-style file name → Anime; longer than 70 minutes → Movie; "lecture" or "課程" in the file name → Lecture.
- The weight of the effects follows your **GPU tier** (heavy shaders are not used on integrated graphics); **on a laptop, effects are reduced on battery** and restored when plugged in.
- **Also interpolate frames in Anime and Movie modes** (off by default): when ticked, upscaling and interpolation run together under the same conditions as "Sports / games"; if the PC cannot keep up it is turned off automatically and not retried for videos of the same size during that session.
- **Effects are reduced automatically when playback cannot keep up**: if more than 5% of frames are dropped, it turns off interpolation → switches to a lighter upscaler → turns off upscaling → turns off smooth playback, in that order, and tells you.
- Upscaling shaders are not applied to videos of 2160p and above.
- Components that need a separate download (shaders, interpolation) are only used once installed; switching modes never stacks effects and never changes your own settings.

### Automatic hardware tuning

Right-click › Scene mode › Hardware info & advice…:

- The window starts with the conclusion: whether this PC is entry, mid-range or high-end and which features it can run (hardware decoding, picture enhancement in scene modes, frame interpolation, RIFE, AI upscaling, HDR output); "Copy report" copies everything as text.
- At startup it detects the **GPU** (vendor, discrete / integrated, video memory), **HDR display**, **refresh rate**, **default audio device** (channels, Bluetooth, HDMI) and **battery**.
- Hardware-related options that `mpv.conf` does not set are configured automatically: hardware decoding, using the discrete GPU when the PC has both integrated and discrete graphics, HDR passthrough, a larger buffer for Bluetooth, all channels for surround output.
  **Anything written in `mpv.conf` always wins.**
- **Health check**: finds settings in `mpv.conf` that conflict with this PC (for example `stereo` with a 5.1 device connected, HDR output disabled on an HDR display, or software decoding only),
  explains why, and can apply the suggested value in one click.
- **Display output signal**: shows how many bits the graphics card is sending to the display and in which format, and the highest depth the display supports; when the display supports 10-bit but the card sends 8-bit, it lists the steps for your graphics card.
- Warns about common problems such as the low-quality "hands-free" mode of Bluetooth headsets, Bluetooth latency, and heavy shaders on integrated graphics.

### Picture quality

- **Enhancement (shaders)**: presets with readable names (ArtCNN anime upscaling, Anime4K, ESRGAN, FSRCNNX, NNEDI3, adaptive sharpening, QCOM),
  with the recommended GPU tier shown in the menu (for example "about RTX 3060 or better", "fine on integrated graphics"); any `.glsl` can also be ticked individually; missing files are downloaded in one click from "Check for updates" (source: mpv_PlayKit).
  Shaders added to or removed from the `shaders\` folder show up under "Individual shaders" automatically; for your own combination, use "Edit custom presets…" and add a line `name = file1 ; file2` to `shaders\presets.ini`. No recompiling needed.
- **60 fps interpolation**: one-click install of a fixed, compatible set (VapourSynth R73 + Python 3.12.10 embeddable + MVTools v24) into `vapoursynth\`, without touching the system; interpolates up to 60 fps.
- **RIFE AI interpolation** (separate download, about 30 MB): uses the GPU (Vulkan) to turn 24 fps into 48 fps; RIFE 4.26 on high-end GPUs, 4.25 lite on others; limited to 720p and below on mid-range GPUs, and not offered on integrated graphics. Downloads are pinned to a version and verified with SHA-256.
- **AnimeJaNai AI upscaling** (experimental; separate download, about 60 MB): uses the 2x_AnimeJaNai HD V3.1 models from [AnimeJaNai](https://github.com/the-database/mpv-AnimeJaNai) to double the resolution of anime (for example 1080p to 4K), running on the GPU through DirectML, so NVIDIA, AMD and Intel cards all work.
  There are two models, Performance and Balanced, each with a sharp variant. It needs a very strong GPU: for 1080p to 4K the author's own player recommends at least an RTX 3060 (Performance) or RTX 3080 (Balanced), and this player uses generic DirectML, which is somewhat slower.
  The only card tested here is a GTX 1650: it works, but that card manages real time at 480×270 only, and about 5 frames per second at 1280×720. A user reports that an RTX 4080 SUPER upscales 1080p to 4K in real time (23.976 fps, no dropped frames); there is no data yet for cards in between.
  When the GPU can't keep up it switches to the Performance model, and turns itself off if that is still too slow. Videos above 1080p and HDR videos are left alone; mid-range GPUs are not offered 720p and above, and integrated graphics are not offered it at all.
  The models are licensed CC BY-NC-SA 4.0 (non-commercial use only). They are not shipped with the player; the installer downloads them straight from the author's GitHub, pinned to a fixed version and checked by SHA-256.
- **NVIDIA RTX Video Super Resolution / RTX HDR**: only appears on RTX GPUs; upscaling or HDR conversion is done by the driver, and shader upscaling and interpolation are turned off while it is on. The switch is remembered and applied to the next playback.
- **Quick filters**: denoise, sharpen, deblock, deinterlace; **color presets**; **crop black bars** (with auto-detection); **3D video**; **360° / VR** (drag to look around).
- **Video / audio adjustments** (F7): brightness, contrast, saturation, gamma, hue and a 10-band equalizer; plus **headphone correction** (choose your headphone model to flatten its sound with AutoEq measurements, or import an Equalizer APO file), with separate settings for headphones and speakers if you like.

### HDR, Dolby Vision and home theater

- **Format badges**: shown at the top-right for a few seconds when playback starts. Picture: Dolby Vision (with profile), HDR10+, HDR10, HLG or SDR, and whether an HDR video is really "HDR output" or "to SDR";
  sound: Dolby Atmos, TrueHD, DTS:X, AAC and so on with the channel count, and whether it is passed through or decoded on the PC. Show them for every video, only for HDR or surround sound, or not at all.
  Seven styles (two-tone pill, spec plate, slanted sticker, bubble tag, source → actual output, title card, plain text); by default the style follows the theme. Icons and frames are drawn by the player itself, with no vendor logos.
- **Source info strip**: when the floating control bar appears, a row of small tags at the bottom-left shows hardware or software decoding, resolution, HDR or SDR, codec, frame rate, audio format and bitrate, plus download speed for online videos. Can be turned off.
- **HDR & Dolby Vision page** («Preferences › Video › HDR & Dolby Vision»): output mode (auto / always HDR / always convert to SDR), display peak brightness, tone mapping, per-scene brightness detection, and the brightness of text and image subtitles.
- **Dual-layer Dolby Vision (Profile 7 FEL)**: with an mpv core of 0.42 or later and gpu-next, the enhancement layer is composed into the picture with no extra setup.
- **Audio passthrough**: choose AC3 + DTS or everything by hand; "Auto" (experimental) asks the audio device which formats it supports, passes through what the AV receiver, soundbar or TV accepts and decodes the rest on the PC. Off by default.
- **Match display refresh rate to the video** (experimental, off by default): during playback the refresh rate switches to a multiple of the video frame rate, for example 120 or 144 Hz for 24 fps, and is restored when playback stops.
- **Reminder when HDR is not used**: a one-time hint when the display has HDR on but a setting converts to SDR, or the display supports HDR but Windows HDR is off. There is also an experimental "Auto-enable Windows HDR" (off by default).
- **DVD and Blu-ray menus** (experimental, off by default): once turned on in «Preferences › Playback & screenshots», opening a disc folder or an ISO starts in the disc's own menu, operated with the mouse or the arrow keys; «Playback › Disc menu» returns to the root menu during playback.
  Needs an mpv core of 0.42 or later; interactive Blu-ray menus (BD-J) need Java, and if the menu cannot start the main feature is played instead.
- Features marked "experimental" follow the mpv and Windows documentation but have not yet been verified with a real AV receiver, HDR display or disc, so they are all off by default. Reports are welcome.

### Audio

- **AI vocal removal (karaoke)**: uses UVR MDX-Net models (Inst HQ3, or KARA 2 which keeps backing vocals).
  - The runtime (about 15 MB) and the model (51–64 MB) are downloaded automatically on first use.
  - Accelerated on NVIDIA / AMD / Intel GPUs (DirectML); falls back to the CPU when unavailable.
  - A filter is used as a stopgap while processing; when finished it switches to the "AI instrumental" track, and an "AI vocals" track is available too. Results are cached, and the next item in the playlist is processed ahead of time.
  - Protected streams are not processed.
- **Dialogue boost**: raises the center channel for 5.1 / 7.1 sources and uses dialoguenhance for stereo sources. **Volume leveling**: a night mode that lifts quiet sounds and tames explosions.
- **Pitch (key up / down)**, **channel tools** (swap left / right, mono, left only / right only), **remember volume**, and audio device switching.
- **Music mode**: shows a spectrum, waveform or other visualization for audio-only files, the cover when there is one, and loads the `.lrc` lyrics with the same name.

### Subtitles

- **Smart subtitle selection**: judged by language and title, in the order Traditional Chinese bilingual > Traditional Chinese > Simplified Chinese bilingual > Simplified Chinese > Japanese > English, with external subtitles first.
- **Subtitle list**: lists every line, searchable, click to jump; embedded MKV subtitles are read straight from the file, almost instantly.
- **Dual subtitles**: primary + secondary subtitle shown together, picked by language.
- **Online subtitle search**: Shooter (射手网) and OpenSubtitles (the token / API key is stored encrypted with Windows DPAPI).
- **Automatic subtitle font loading** (like SubtitleFontHelper), **font check** (like ListAssFonts), and **font tidy-up** (deduplicate, rename, sort, undoable).
- **Audio-based resync** (like Sushi): fit subtitles made for a TV source to a BD source by comparing the audio to find the offset.
- **Resync with a single video** (experimental, like ffsubsync): when you do not have the video the subtitles were made for, the player detects speech in your video and matches it against the subtitle timings to find the offset. Speed differences caused by a different frame rate are recognized too, and nothing is written when the match is not clear enough.
- **Timing adjust / merge** (like AdjustAssTime): shift, FPS conversion and merging, keeping the original encoding.
- **Machine translation of subtitles**, **subtitles in the black bars**, and subtitle margin adjustment.
- **Danmaku** (Right-click › Subtitles › Danmaku (bullet comments)):
  - Fetched automatically when opening a URL: **Bahamut Anime** (official danmaku), **Bilibili**, **niconico** and **YouTube chat replay** (the last three through yt-dlp).
  - A danmaku file with the same name next to a local video (Bilibili `.xml`, `.danmaku.xml`, `.live_chat.json`, niconico `.comments.json`) is loaded automatically, or use "Load danmaku file…".
  - Adjustable opacity, size, speed, display area, overlap, hiding of top / bottom / colored comments, and blocked keywords (`portable_config\danmaku-block.txt`).
  - Danmaku is rendered as the secondary subtitle, so it stays in step when you pause, seek or change speed; bottom comments sit above normal subtitles and never cover them.
- **AI subtitle generation (speech recognition)**: for videos without subtitles, the dialogue is turned into subtitles on your own PC. Nothing is uploaded.
  - Models: **Alibaba SenseVoice** (Chinese, Japanese, Korean, Cantonese, English; fast on the CPU alone) or **Whisper** (fast base / standard small / high-quality large-v3-turbo).
  - Speech is detected first and recognized sentence by sentence, then each line's start and end are aligned to the audio; it starts from the current position and generates as you watch, and finished parts are saved.
  - Language: automatic, Chinese, English, Japanese or Korean; Chinese results are converted to Traditional or Simplified to match the interface.
  - **Translate into a second subtitle at the same time** (Traditional Chinese, Simplified Chinese, English, Japanese, Korean, using Google Translate), so you can read the original and the translation together.
  - NVIDIA GPU acceleration (CUDA 12), with automatic fallback to the CPU; recognition runs at a lowered priority so playback is not affected.
  - Can be set to generate automatically for videos without subtitles, and the result can be saved as an `.srt` next to the video.
  - The program and models are only downloaded on first use, so they take no space until then. Not available for protected streams (Bahamut Anime and the like).

### Network

- **Open URL** (Ctrl+U) or simply **paste with Ctrl+V**: YouTube, Bilibili and others are handled by yt-dlp; the URL is extracted automatically from Bilibili and Douyin share text.
- **Video site logins**: sign in on the official page in a built-in private browser; only the cookies are kept (Bilibili, iQIYI, Youku and others).
- **YouTube login**: read cookies directly from a browser (Firefox recommended), import a cookies.txt, or sign in to Google in the built-in window, for age-restricted and members-only videos or to get past "confirm you're not a bot". A secondary account is recommended.
- **Bahamut Anime (動畫瘋)**: paste the URL to watch, and the whole season is added to the playlist. Paid members play directly after signing in; guests and free members first watch the ad for each episode on the official player page that pops up, and then the episode continues in Amber Player.
  The terms of service are respected: ads are not skipped, downloading is not offered, and the top speed is 2×.
- **Download online video/audio** (Right-click › Network / LAN › Download online video/audio…): paste URLs (one per line; playlists work too) to download them. The feature set matches YTDL-GUI.
  - Queued parallel downloads with progress, speed and time remaining; stop and retry; double-click a finished item to play it.
  - The download button on the control bar: left-click downloads the video you are watching with the current settings, right-click downloads audio only, middle-click opens the download window.
  - Video: quality, MKV / MP4 / WebM, preferred codec. Music: MP3 / M4A / Opus / FLAC / WAV with embedded cover and tags.
  - Subtitles, file name template, SponsorBlock, speed limit, playlist range, extra arguments and more are in «Preferences › Downloads».
  - FFmpeg is used when merging or converting is needed; if it is missing you are asked the first time and it is downloaded automatically (about 120 MB).
  - Downloading from Bahamut Anime is not offered.
- **Private playback** (Recent files › Private playback): recent files, opened URLs and resume positions are not recorded, and saved logins (cookies) and the Bahamut Anime account are not used; a login made during private playback lasts only until private playback is turned off and is never saved. The title bar shows "Private". If you only want the idle screen to stop listing what you watched, turn off Preferences › Idle screen › Show the recent list (the history is kept and still shows in the right-click menu).
- **DLNA**: browse media servers on your network (NAS, Plex, Jellyfin…).
- **Cast to TV**: send the local video you are watching to a DLNA TV or Chromecast (including Google TV and TVs with Chromecast built in). Formats the TV cannot play are transcoded automatically, without re-encoding whenever possible; the subtitles being shown are burned into the picture. Transcoding uses FFmpeg, which is downloaded automatically if missing.
- **IP cameras / surveillance**: open `rtsp://user:password@IP:554/path` directly (rtsps, rtmp, srt and udp are supported too). Low latency by default, automatic reconnection (up to 5 times), and the password never appears in the title or the playlist; when it cannot connect, the reason is explained (wrong credentials, wrong path, transport). The RTSP transport (TCP / UDP) is in Preferences › Network. Internet shortcuts (.url) and file shortcuts (.lnk) can be dropped in and played; "File associations" can hand rtsp://, rtmp:// and similar URLs to Amber Player.
- **IPTV**: m3u channel lists appear in the menu by group. **Favorite LAN folders**: play `\\NAS\Video` in one click.
- **Phone remote**: scan a QR code with your phone to open a web remote; the URL carries a random key.

### Tools

- **Screenshots**: left-click the camera button on the control bar to take a screenshot (with subtitles, at the video's original resolution), right-click to open the screenshot folder; there is also screenshot to clipboard (with subtitles), burst capture, and a contact sheet (4×4 to 6×6).
- **Clip export**: export an A-B range as MP4, GIF or MP3, or convert the whole file; the subtitles being shown can be burned in. Export and casting are not available for protected streams.
- **Incomplete or damaged videos play too**: half-downloaded files (BitTorrent `.!qB`, browser `.part`), files with a missing middle part or truncated files play directly. The seek bar marks missing ranges in red; when playback reaches a gap it jumps to the next part and tells you how much was skipped; when there is no more data yet it stops and waits instead of moving to the next episode, and continues by itself once the file is complete. If the start of the file or the MP4 index has not been downloaded yet, you are told why it cannot play.
- **Media info** (Ctrl+I): cards with container, codecs, color, HDR, and every audio and subtitle track, and "Copy report" to copy them as text; press I for mpv's on-screen statistics, then 1–6 and 0 to switch pages (page 6 has live A/V sync graphs).
- **yt-dlp version check**: you are reminded if yt-dlp is not the latest version when playing a URL; if a URL fails to play and yt-dlp is too old (or not installed), it is updated automatically and playback is retried once (this can be turned off in the update window).
- **One-click updates**: Amber Player itself (downloaded from GitHub Releases; after updating it can restart at once and resume playback), mpv (the v3 build is chosen automatically when the CPU supports AVX2), yt-dlp and shaders; the old libmpv is backed up and can be restored in one click. A new version is checked for at most once a day at startup, which can be turned off in the update window.
- **Tidy the config folder**: finds mpv scripts that are now built in or no longer needed and moves them to `_disabled\` (not deleted; they can be moved back).
- **File associations and icons**: 86 formats and 6 icon styles (including ACG cat ears and macOS document; you can also add your own icon folder under `icons\`), written for the current user (no administrator rights needed).
- **AI control interface (MCP)**: off by default. When on, an AI assistant that supports MCP (Claude, Codex, Gemini and others) can operate the player directly (status, playback, seeking, opening files, playlist, tracks, menu commands). Local connections only; the limits for Bahamut Anime and protected streams still apply.
- **Shortcut settings**: double-click a function and press the new key; it takes effect at once and is written back to `input.conf`. Any menu command can be bound to a key (`script-message rs-cmd <id>`).

---

## Download and install

1. Download the latest archive from [Releases](https://github.com/Hiura-Souji/AmberPlayer/releases) and extract it to any folder (for example `D:\AmberPlayer`).
2. Run `AmberPlayer.exe` and it is ready to use. The archive includes tuned default settings (`portable_config\`): LXGW WenKai for on-screen text and subtitles, pale-yellow subtitles, Traditional Chinese + Japanese dual subtitles preferred, common quality shaders and so on. The interface language is chosen in the welcome setup (Help › Welcome setup) or in Preferences.
3. When needed, use «Right-click › Help › Check for updates» to download yt-dlp (online video), shaders (enhancement) and VapourSynth (interpolation).
   The programs and models for AI vocal removal and AI subtitles are downloaded automatically the first time you use those features.

**Updating**: use «Right-click › Help › Check for updates», or just replace `AmberPlayer.exe` with the new one. **Do not extract a whole new archive over the old folder**: that overwrites your own settings in `portable_config\`. If the manual, background images or file icons are missing, the new version downloads them after it starts.

**Freeing space and clearing history**: «Right-click › Help › Clear cache, history, screenshots…» clears the playback cache, AI cache, resume positions, recent files, URL history and screenshots separately (screenshots go to the Recycle Bin).

**System requirements**: Windows 10 / 11, 64-bit.

- **AI vocal removal** needs the [Microsoft Visual C++ Redistributable](https://aka.ms/vs/17/release/vc_redist.x64.exe) (already installed on most PCs; if it is missing, the program tells you and opens the download page).
- **Video site logins and Bahamut Anime** need the WebView2 Runtime (built into Windows 11).

### First use

- Drag a video into the window, or right-click to open a file.
- Not sure where a feature is? **Press F1 and search.**
- Want picture quality suited to anime or movies? Right-click "Scene mode", or leave "Choose automatically by content" on.
- Already have your own mpv settings? In Preferences › "Config files & folders" you can point to an external mpv config folder (for example `G:\mpv\portable_config`).

---

## Default shortcuts

They can be changed in Preferences › "Controls & keys" or in `input.conf`.

| Key | Function |
|---|---|
| **F1**, Ctrl+K | **Search commands** |
| Space | Play / pause |
| Enter, double-click | Fullscreen |
| Esc | Leave fullscreen |
| ← → | Rewind / forward (**hold → for temporary speed-up**) |
| ↑ ↓, wheel | Volume |
| PgUp / PgDn | Previous / next |
| C / X / Z | Faster / slower / normal speed |
| `.` / `,` | Next frame / previous frame |
| M, middle button | Mute |
| Ctrl+O | Open file |
| Ctrl+U | Open URL |
| Ctrl+V | Paste a URL and play |
| Ctrl+E | Screenshot |
| Ctrl+G | Go to time |
| Ctrl+B | Add bookmark |
| Ctrl+I | Media info |
| Ctrl+T | Always on top |
| Ctrl+M | Mini mode |
| F5 | Preferences |
| F6 | Playlist |
| F7 | Video / audio adjustments |
| Right-click | Menu |

Keys that `input.conf` does not define keep their mpv defaults.

## Folder layout

```
AmberPlayer\
├─ AmberPlayer.exe
├─ AmberPlayer.chm        ← illustrated manual (Traditional Chinese)
├─ AmberPlayer.*.chm      ← the manual in other languages (en, ja, zh-CN)
├─ libmpv-2.dll           ← mpv core (updatable from "Check for updates")
├─ yt-dlp\                ← optional: online video (downloaded by "Check for updates")
├─ vapoursynth\           ← optional: interpolation (created by "Install VapourSynth")
├─ ai\                    ← optional: programs and models for AI vocal removal and AI subtitles (downloaded on first use)
├─ WebView2Loader.dll     ← for video site logins
├─ icons\                 ← file-type icons
├─ mascot\                ← pictures of the mascot, Amber-chan
├─ runtime\               ← Vulkan runtime (used only when the system has none)
├─ lang\                  ← optional: override or add language files
├─ licenses\              ← full license texts of third-party components
└─ portable_config\       ← config folder (default settings are included in the release)
   ├─ mpv.conf            ← mpv settings (the Preferences window writes here)
   ├─ input.conf          ← shortcuts
   ├─ AmberPlayer.ini     ← UI settings (theme, playlist, scene mode…)
   ├─ profiles.conf       ← conditional settings applied per video (debanding for low bitrate, HDR, etc.)
   ├─ fonts\              ← fonts for subtitles and on-screen text (LXGW WenKai, jf open-huninn, Noto); no installation needed
   ├─ shaders\            ← GLSL shaders
   ├─ backgrounds\        ← background images (put your own here and they are listed in the menu)
   ├─ themes\             ← custom themes
   ├─ playlists\          ← My playlists
   ├─ scripts\            ← mpv lua / js scripts (stats_plus is included: press i for more detailed statistics)
   └─ _cache\             ← shader cache, resume positions
```

## FAQ

**Playback stutters?**
Open Right-click › Scene mode › Hardware info & advice… and see whether it lists "settings that may not suit this PC"; or switch to "Power saving" to check whether the effects are too heavy.

**Bluetooth headphones sound bad or keep cutting out?**
In Windows sound settings, set the output device to "Headphones (Stereo)" instead of "Hands-Free". If audio and video are out of sync, press Ctrl + + / Ctrl + − to adjust the audio delay.

**AI vocal removal says it needs Visual C++?**
Install the [Visual C++ Redistributable](https://aka.ms/vs/17/release/vc_redist.x64.exe) and start the player again.

**Windows shows "Windows protected your PC"?**
The program is not code-signed yet. Click "More info › Run anyway".

**Want to use your existing mpv settings?**
Put `mpv.conf`, `input.conf` and `scripts\` into `portable_config\`, or point to an external folder from the "Config files" menu.

**Don't like the default subtitle style?**
Press F5 for Preferences (the subtitle size can be picked directly under Subtitles › Subtitle style, or in the right-click menu under Subtitles › Subtitle adjustments › Subtitle size), or edit `sub-font`, `sub-color` and related settings in `portable_config\mpv.conf`; deleting `mpv.conf` restores the defaults.

---

## Credits

Amber Player is built on many excellent open-source projects. Each component is used under its own license:

- [mpv](https://mpv.io/) / libmpv, [FFmpeg](https://ffmpeg.org/), [libplacebo](https://code.videolan.org/videolan/libplacebo)
- [shinchiro/mpv-winbuild-cmake](https://github.com/shinchiro/mpv-winbuild-cmake) (libmpv for Windows)
- [yt-dlp](https://github.com/yt-dlp/yt-dlp)
- [ONNX Runtime](https://onnxruntime.ai/), DirectML
- [whisper.cpp](https://github.com/ggml-org/whisper.cpp), OpenAI Whisper models, Silero VAD
- [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx), Alibaba's [SenseVoice](https://github.com/FunAudioLLM/SenseVoice) model
- MDX-Net models from [Ultimate Vocal Remover](https://github.com/Anjok07/ultimatevocalremovergui)
- [VapourSynth](https://www.vapoursynth.com/), [MVTools](https://github.com/dubhater/vapoursynth-mvtools)
- Shaders: ArtCNN, Anime4K, FSRCNNX, NNEDI3, Adaptive Sharpen and others collected in [mpv_PlayKit](https://github.com/hooke007/mpv_PlayKit); the default settings draw on the mpv-lazy bundle
- Fonts: [LXGW WenKai TC](https://github.com/lxgw/LxgwWenkaiTC), [jf open-huninn](https://github.com/justfont/open-huninn-font), [Noto](https://github.com/notofonts)
- UI inspiration: PotPlayer, IINA, ModernX, Windows Media Player

## License

Amber Player is licensed under the [GNU General Public License v3.0](LICENSE) (GPL-3.0) or any later version.
You are free to use, modify and distribute it, but modified versions you distribute must also publish their source code under GPL-3.0.

Bundled third-party components (libmpv, FFmpeg, fonts, shaders and so on) and components downloaded on demand (yt-dlp, ONNX Runtime, AI models and so on) are distributed under their own licenses; see [Third-party components and licenses](THIRD_PARTY_NOTICES.md) (Chinese). The model weights of the Ani4Kv2 / AniSD shaders are CC BY-NC 4.0 and may not be used commercially.

## Author

**格雷資訊** · [grayfree.tw](https://grayfree.tw) · GitHub [@Hiura-Souji](https://github.com/Hiura-Souji)

If this player is useful to you, you are welcome to [support its development](https://portaly.cc/grayfree/support) ☕
