# HDR, Dolby Vision and home theater
> quality

Features for HDR and Dolby Vision videos, for sending audio untouched to an AV receiver, and for DVD and Blu-ray discs. The settings are in «Preferences › Video › HDR & Dolby Vision» and «Preferences › Video › Decoders & passthrough».

## Format badges

![Playback: format badges at the top-right, source info strip above the control bar](play)

For a few seconds after playback starts, the top-right corner shows:

| Badge | Content |
|---|---|
| Picture | Dolby Vision (with profile), HDR10+, HDR10, HLG or SDR; HDR videos also say "HDR output" or "to SDR" |
| Sound | Dolby Atmos, TrueHD, DTS:X, DTS-HD, AAC and so on with the channel count, followed by "Passthrough" or "Decoded on PC" |

When the file name or another message at the top-left is long enough to reach the badges, they wait until that text is gone; if such a message appears while the badges are showing, they are hidden first.

Bring them back at any time with «Right-click › Video › Show format badges». In «Preferences › On-screen display» you can limit them to HDR or surround sound, or turn them off.

Choose how the badges look with "Format badge style" on the same page. Changing it while a video is playing shows the badges once right away:

| Style | Look |
|---|---|
| Follow the theme (default) | ACG Frosted and Amber-chan use slanted stickers; Amber I uses the title card; Sakura pink and Midnight purple use bubble tags; IINA and Apple use spec plates; other themes use two-tone pills |
| Two-tone pill | A coloured cap shows the category (amber for the HDR family, teal for surround or lossless audio, grey for ordinary formats); the name and the output are on the right |
| Spec plate | Thin white frames with letter-spaced capitals in one row; the dot below is green when the signal is output as is and yellow when it is converted |
| Slanted sticker | A slanted colour block with a white frame and a shadow; a small yellow tag shows the actual output |
| Bubble tag | A rounded white tag with a pastel frame |
| Source → actual output | The video's own format on the left, what this PC actually outputs to the right of the arrow |
| Title card | No box: a bar in the theme colour with letter-spaced text |
| Plain text | White text on a dark rounded box (the original look) |

Icons and frames are drawn by Amber Player itself; no vendor logos are used.

mpv does not report HDR Vivid or Audio Vivid, so those two formats get no badge.

## Source info strip

When the mouse is near the bottom and the floating control bar appears, a row of small tags shows at the bottom-left: hardware or software decoding, resolution, HDR or SDR, codec, frame rate, audio format and bitrate, plus download speed for online videos. Turn off "Source info strip" in «Preferences › On-screen display» if you do not want it.

## How HDR and Dolby Vision are output

- The display has HDR turned on ("Use HDR" in Windows display settings): output is HDR.
- HDR is off or not supported: the video is converted to SDR, with tone mapping compressing the brightness.

![The HDR & Dolby Vision page](prefs_hdr)

Dolby Vision is reconstructed in the player and then output the same way. Dual-layer Dolby Vision (Profile 7 FEL), common on UHD Blu-ray, needs an mpv core of 0.42 or later and the gpu-next renderer (the default); update an old core with «Right-click › Help › Check for updates».

| Setting | When to change it |
|---|---|
| HDR video output | To always convert to SDR, or always output HDR |
| Display peak brightness | Projectors, or a picture that is too dark. When converting to SDR, a lower number is brighter; 100 nits is common for projectors |
| HDR tone mapping | Highlights are blown out or the picture is too dark |
| Per-scene brightness detection | Turn off if playback stutters on an older graphics card |
| Text / image subtitle brightness | Subtitles are glaring or greyish with HDR output |
| Remind when HDR is not used | Shows a one-time hint when the display has HDR on but a setting converts to SDR, or the display supports HDR but Windows HDR is off. Turn it off if you do not want it |
| Auto-enable Windows HDR | You keep HDR off and only want it for videos. Experimental, not yet verified |
| Match display refresh rate to the video | 24 fps films judder on a 60 Hz screen. The screen goes black briefly while switching. Experimental, not yet verified |

## Audio passthrough

Passthrough hands the original Dolby or DTS data to an AV receiver or soundbar to decode; Atmos and DTS:X are only complete this way. Choose under "Audio passthrough" in «Preferences › Video › Decoders & passthrough»:

| Option | Good for |
|---|---|
| Off | Headphones, PC speakers, Bluetooth. This is the default |
| Auto | An AV receiver, soundbar or TV. Formats the device accepts are passed through; the rest is decoded on the PC. Experimental, not yet verified; if there is no sound, pick one of the two options below |
| AC3／DTS | Optical or coaxial connections |
| All | When you are sure the device decodes everything |

The player's volume, equalizer and vocal removal do not act on passed-through tracks; use the receiver's volume.

With TrueHD or DTS-HD passthrough, Windows or the receiver may show 192 kHz and 8 channels. That is the carrier format HDMI uses for high-bitrate audio; the track inside keeps its original sample rate and is not upsampled.

## DVD and Blu-ray menus

This feature is experimental, has not yet been verified with a real disc, and is off by default. First turn on "Start discs in their menu" in «Preferences › Playback & screenshots».

Then pick a disc folder (containing VIDEO_TS or BDMV) with «Right-click › Open DVD / Blu-ray / folder», or open an ISO file directly, and playback starts in the disc's own menu.

| Action | How |
|---|---|
| Choose an item | Click it, or use the arrow keys and [[Enter]] |
| Go back | [[Esc]] or [[Backspace]] |
| Root menu, Blu-ray pop-up menu | «Right-click › Playback › Disc menu» |

- Needs an mpv core of 0.42 or later.
- Interactive Blu-ray menus (BD-J) need Java installed on the computer. If the menu cannot start, the main feature is played instead.
- Copy-protected retail discs must be decrypted first; the player has no decryption.
- If the menu misbehaves, turn "Start discs in their menu" off again and the main feature plays directly, as before.
