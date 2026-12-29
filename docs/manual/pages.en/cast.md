# Cast to TV
> net

In «Right-click › Network / LAN › Cast to TV»; you can also press [[F1]] and search for "cast".

![The Cast to TV menu](cast)

## Start casting

Sends the video you are watching to a TV. Two kinds are supported:

- **DLNA**: found on most smart TVs.
- **Chromecast**: Chromecast, Google TV and TVs with Chromecast built in.

1. Start the video in the player first and choose the subtitle and audio track.
2. Choose "Cast to TV › Cast current video" and wait a few seconds; the menu lists the TVs that were found. A TV that supports both appears twice, marked DLNA or Chromecast after its name.
3. Choose one. The TV starts from the player's current position and the player pauses itself.

The computer and the TV must be on the same network. The first time you cast, Windows may ask whether to allow network access; allow it, or the TV cannot reach the computer.

## Files the TV cannot play are transcoded automatically

There is no need to convert anything yourself; Amber Player decides case by case:

| Situation | What happens | Quality |
|---|---|---|
| The TV can play it as is | The original file is sent | Unchanged |
| Only the container or the audio does not fit (for example DTS audio) | Only the container is changed, only the audio is converted | Unchanged, with hardly any load |
| The TV cannot decode the video (for example 10-bit anime, rare formats), or subtitles are to be included | Re-encoded to H.264 | According to "Transcode quality limit" |

With an NVIDIA, Intel or AMD GPU, hardware encoding is used and the CPU load stays low. HDR video is converted to standard brightness when it is re-encoded.

Transcoding needs FFmpeg (shared with [Downloading online video and audio](download)). If it is not on the computer you are asked; click "Yes" to download it automatically, then cast again when the download has finished.

## Subtitles and audio track

The **subtitles shown** in the player are burned into the picture and sent to the TV; embedded, external and image subtitles all work. The audio is the currently selected track. If you don't want subtitles, untick "Burn the visible subtitles into the picture" or turn subtitles off in the player first.

## Controls while casting

| Menu item | Effect |
|---|---|
| TV: Play / TV: Pause | Controls playback on the TV |
| TV: Jump to the player's current position | Seek in the player first, then choose this and the TV jumps there. If the player has switched to another video, that one is cast instead |
| TV: Stop casting | Ends casting |

## Options

| Option | Description |
|---|---|
| Transcoding › Automatic | Only when the TV cannot play it (default) |
| Transcoding › Always transcode | For when the TV still cannot play it after the automatic check |
| Transcoding › Never | Always sends the original file, as older versions did |
| Transcode quality limit | Resolution limit when re-encoding: 720p, 1080p (default), 4K. Choose 720p if the computer cannot keep up |
| Burn the visible subtitles into the picture | On by default |

## Notes

- While a video is being transcoded, the TV remote cannot seek; use "TV: Jump to the player's current position" above.
- Of online videos, only direct video URLs (.mp4, .m3u8) can be cast; videos from sites like YouTube cannot.
- Protected streams (for example [Bahamut Anime](bahamut)) cannot be cast.
- When transcoding fails, a message is shown on screen; the details are written to `cast.log` in the config folder.
