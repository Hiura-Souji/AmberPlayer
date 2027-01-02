# Preferences
> settings

Press [[F5]] to open them. Categories are on the left; click one and its settings appear on the right. When a category has several pages, switch between them with the tabs at the top. Every item has an explanation below it; when done, click "Apply" or "OK".

![Preferences](prefs)

| Category | Pages inside | Contents |
|---|---|---|
| General | | Language, file associations, updates |
| Playback & screenshots | | Remembering positions, when playback ends, looping, disc menus, screenshot format and folder |
| Controls & keys | | Wheel, gestures, mouse button actions, hold to speed up, shortcuts |
| Video | Video, Filters, Decoders & passthrough, HDR & Dolby Vision | Upscaling, debanding, permanent filters, hardware decoding, audio passthrough, HDR output mode and brightness |
| Audio | | Volume, channels, preferred languages, exclusive mode |
| Subtitles | Subtitles, Dual subtitles, Online subs & fonts, Subtitle style | Language, encoding, secondary subtitle, subtitle search keys, auto-loading fonts, font and color |
| AI & danmaku | AI subtitles & vocal removal, Danmaku | Spoken language, model, translated track, vocal removal model; danmaku opacity, text size, speed |
| Appearance & window | Appearance, Window | Theme, font, interface size, festive logo and outfit, the mascot, preferences layout; border, always on top, how the control bar is shown |
| Theme maker | Theme maker (basics), Theme maker (characters), Theme maker (colors) | Build your own theme: name, author, base theme, accent color, background and scenes, character and lines, theme icon, and the color of each part (see [Customizing the home screen and themes](custom)) |
| Idle screen | | Logo, title, hint text, whether to list recent files, and background image, with a preview at the top |
| On-screen display | | Messages, time display, seek thumbnails, source info strip, format badges |
| Network | | Quality, cache, proxy server, RTSP |
| Downloads | Downloads (general), Downloads (more) | Simultaneous downloads, file names, subtitles, SponsorBlock, speed limit |
| Config files & folders | | Edit mpv.conf, change the config folder, clean up |

## Finding a setting

Type a keyword into "Search settings" at the top left. Only the categories with matches stay on the left, and the matching settings are listed on the right. Press [[Esc]] or the "×" in the box to clear the search.

!tip When this manual says «Preferences › Video › Decoders & passthrough», click "Video" on the left and then the "Decoders & passthrough" tab at the top. In the classic layout, look for the page called "Decoders & passthrough".

## Going back to the old look

| To change | Where |
|---|---|
| Preferences back to the classic layout with one long row of pages | «Preferences › Appearance & window › Preferences layout» |
| Buttons, check boxes and drop-down lists back to the system style | «Preferences › Appearance & window › Control style» |

The layout changes as soon as you click "Apply"; the control style applies to windows opened afterwards.

## Editing the config files directly

«Preferences › Config files & folders» opens `mpv.conf` and `input.conf` in the built-in editor: you can search for text, the cursor's line is shown at the bottom, and closing with unsaved changes asks first. Changes to `mpv.conf` take effect the next time the player starts.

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

## AI control interface

Lets an AI assistant operate the player directly instead of looking at the screen and clicking. It works with any client that supports MCP (Claude, Codex, Gemini and others). It is off by default.

1. Turn on «Preferences › General › AI control interface».
2. Under "AI client settings" below it, press "Copy settings" and paste the snippet into your AI client's MCP settings file (for example `claude_desktop_config.json` for Claude Desktop), then restart that client.

After that you can simply tell the AI "where are we in the video", "jump to minute 12", "add this folder to the playlist" or "switch to the Japanese audio track".

| What the AI can do | Description |
|---|---|
| Read the status | File name, position, duration, volume, speed, playlist, audio and subtitle tracks |
| Control playback | Play, pause, seek, volume, speed |
| Open things | A file, a folder or a URL, optionally appended to the playlist |
| Playlist, audio, subtitles | Jump to an entry, previous and next, switch the audio track, switch or turn off subtitles |
| Menu commands | Search and run menu commands, the same list that [[F1]] searches |

!note Only connections from this computer are accepted. Everything the AI does goes through the same path as the menus and shortcuts, so the limits for Bahamut Anime (no downloads, capped speed) and for protected streams still apply, and commands that clear the history or caches are not available. If the player is not running when the AI client calls it, it is started for you.
