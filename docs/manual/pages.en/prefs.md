# Preferences
> settings

Press [[F5]] to open them. Every item has an explanation below it; when done, click "Apply" or "OK".

![Preferences](prefs)

| Page | Contents |
|---|---|
| General | Language, file associations, updates |
| Playback & screenshots | Remembering positions, when playback ends, looping, disc menus, screenshot format and folder |
| Video | Upscaling, debanding, sync, smooth motion |
| HDR & Dolby Vision | Output mode, display peak brightness, tone mapping, subtitle brightness, turning on Windows HDR, matching the refresh rate |
| Decoders & passthrough | Hardware decoding, decoders per format, audio passthrough (Off / Auto / AC3＋DTS / All) |
| Filters | Permanent filters such as denoise, sharpen and dialogue boost |
| Audio | Volume, channels, preferred languages, exclusive mode |
| Subtitles, Subtitle style | Language, encoding, font, color, position |
| Dual subtitles | Language and layout of the secondary subtitle |
| Online subs & fonts | Subtitle search languages and keys, auto-loading fonts |
| AI subtitles & vocal removal | Spoken language, model, processing device, translated track, vocal removal model |
| Danmaku | Automatic fetching, opacity, text size, speed, area |
| Window | Border, always on top, how the control bar is shown |
| Appearance | Theme, font, interface size, festive logo, idle screen |
| On-screen display | Messages, time display, seek thumbnails, source info strip, format badges |
| Controls & keys | Wheel, gestures, hold to speed up, shortcuts |
| Network | Quality, cache, proxy server, RTSP |
| Downloads (general), Downloads (more) | Simultaneous downloads, file names, subtitles, SponsorBlock, speed limit |
| Config files & folders | Edit mpv.conf, change the config folder, clean up |

Pages with many items (AI subtitles & vocal removal, Danmaku) have a scroll bar on the right; the mouse wheel scrolls them too.

## If you break something

- "Reset this page" restores only the current page.
- Delete `portable_config\mpv.conf` and restart to get the defaults back.

## Using your existing mpv configuration

Go to «Preferences › Config files & folders › Config folder» and choose your `portable_config`. To switch back, click "Use own config".

## Clearing cache, history and screenshots

1. Open «Right-click › Help › Clear cache, history, screenshots».
2. Tick what you want to clear. The current size or count is shown to the right of each item.
3. Click "Clear"; nothing happens until you confirm.

| Item | After clearing |
|---|---|
| Playback cache and temp files | Rebuilt automatically at the next playback; the first video may open a little slower |
| AI processing cache | The same video has to be processed again |
| Resume positions | Videos start from the beginning |
| Recently played, Opened URL history | The lists become empty; the video files are not touched |
| Screenshots | Moved to the Recycle Bin, so they can be recovered |

Bookmarks, My playlists and settings are not affected.

!tip If the screenshot folder is outside `portable_config`, only images whose names match the screenshot naming pattern are cleared; other pictures are left alone.
