# Downloading online video and audio
> net

Saves videos or music from sites such as YouTube and Bilibili to your computer. Open it from «Right-click › Network / LAN › Download online video/audio», or press [[F1]] and type "download".

![Download online video/audio](download)

## How to use it

1. Paste the URLs. One per line, as many as you like; playlist and channel URLs work too. If you are watching an online video, its URL is filled in automatically
2. Choose "Video" or "Music", then the quality and format
3. Click "Add and start"

The list shows the progress, speed and remaining time of each item. Double-click a finished item to play it; downloads continue in the background after the window is closed.

| Button | Effect |
|---|---|
| Play | Plays the selected item (once it has finished) |
| Stop / Retry / Remove | Act on the selected items; several can be selected at once |
| Stop all | Stops everything that has not finished |
| Clear finished | Takes finished items off the list (the files stay) |

Right-clicking the list also offers Copy URL and View log (to see why something failed).

## The download button on the control bar

While you watch an online video, the download button on the control bar downloads it directly, without opening the window:

| Action | Effect |
|---|---|
| Left-click | Downloads the video with the current settings |
| Right-click | Downloads the audio only (using the Music settings) |
| Middle-click | Opens the download window to see progress or change settings |

When no online video is playing, the button opens the download window. Items marked with ♪ in the list are audio-only downloads.

## Options

| Option | Description |
|---|---|
| Quality | "Best", or an upper limit such as 1080p |
| Format | Video: MKV, MP4, WebM; Music: Original, MP3, M4A, Opus, FLAC, WAV |
| Codec | Any, H.264 (most compatible), VP9, AV1 |
| Embed cover, Write song info | Music mode: writes the thumbnail, title and artist into the file |
| Playlist items | Download only some items of a playlist, for example `1-5,8` |
| Save to | `Videos\AmberPlayer` by default |

Subtitles, file naming, number of simultaneous downloads, SponsorBlock, speed limit and more are in «Preferences › Downloads › Downloads (general)» and «Downloads (more)».

## FFmpeg

Merging high-quality video and audio, and converting to MP3, need FFmpeg. If it is not on the computer, the first download asks:

- "Yes": it is downloaded automatically (about 120 MB, only once) and the download starts when it is ready
- "No": formats that need no merging are used instead; the quality may be lower, and music stays in its original format

## Limits

!warn Bahamut Anime videos cannot be downloaded; pasted Bahamut Anime URLs are skipped.

Videos that require a login use the accounts logged in under «Right-click › Network / LAN › Video site logins». They are not used during [private playback](private).
