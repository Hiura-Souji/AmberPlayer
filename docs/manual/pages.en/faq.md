# FAQ
> help

## It will not start and says libmpv could not be loaded

Current versions find the cause themselves; just follow what the message says:

- **The Vulkan runtime (vulkan-1.dll) is missing**: it comes with the graphics driver, so PCs without a driver, virtual machines and remote desktops often lack it. Choose Yes to download it automatically; updating the graphics driver also fixes it.
- **libmpv-2.dll is missing or incomplete**: usually not every part of a split archive was downloaded, or extraction did not start from the first part. Choose Yes to download a complete copy.
- **Windows is too old**: 64-bit Windows 10 or 11 is required.

Older versions (v0.1.15 and earlier) only say that libmpv failed to load. If you see that, update your graphics driver first, or use a newer version.

## It takes a long time to appear after I click the icon

Startup slows down when the computer is busy (just booted, the disk is tied up by another program, or memory is short). The slowest part is reading the 126 MB playback core from disk.

- If nothing has appeared after about 1.5 seconds, a small "Starting…" window is shown in the middle of the screen so you can see the program is running. Click it to hide it.
- Clicking the icon again while you wait does not open a second copy: the new one waits for the first to appear and hands it the file to play (while «Preferences › General › Single window» is on).
- Every start that takes longer than 1.5 seconds adds one line to `portable_config\_log\start.log` listing how many milliseconds each step took. Attach it when you report a problem.

## The screen stays black for a long time after opening a file

- Every open that takes more than 3 seconds to show a picture adds one line to `portable_config\_log\load_slow.log`, listing the longest waits and the step each one came after.
- On a slow hard disk, reading fonts is often the slowest part. While «Preferences › Subtitles › Online subs & fonts › Load only the fonts in use» is on (the default), only the few fonts in use are read. See [Load only the fonts in use](subtools).
- If the player is on a hard disk, moving it to an SSD makes opening (and starting) much faster.

## The right-click menu appears late

When preparing the menu takes more than 0.15 seconds, or more than 0.3 seconds pass between the right-click and the menu appearing, one line is added to `portable_config\_log\menu_slow.log` showing which stage was slow. Attach this file when you report the problem.

## Playback stutters

1. Choose «Right-click › Scene mode › Power saving» and see whether it gets smoother.
2. If it does, the effects are too heavy. Turn off frame interpolation or use a lighter video enhancement.
3. If it still stutters, check the settings in «Right-click › Scene mode › Hardware info & advice».

## Sound but no picture, or a corrupted picture

Go to «Preferences › Video › Decoders & passthrough» and change "Hardware decoding" to "Off". On old graphics cards, also change "Video output" to `gpu` on the "Video" page.

## No sound

- Make sure it is not muted; press [[M]] to toggle.
- Choose the right device in «Right-click › Audio › Audio output device».
- "Audio passthrough" must be off unless an AV receiver is connected; if a receiver is connected but there is no sound, choose "AC3／DTS".

## It is turned on in Preferences, but frames are not interpolated

The setting in Preferences is "Smooth motion (frame blending)", which does not create new frames. For real interpolation see [Video enhancement and frame interpolation](shader).

## YouTube does not play

Try in this order: update yt-dlp, [log in to YouTube](url), use another network.

## Subtitles show boxes or garbled text

- Garbled text: change the [subtitle encoding](sub).
- Boxes: a font is missing; find it with the [subtitle font check](subtools).

## This manual opens blank

Windows blocks CHM files downloaded from the internet. When you open the manual from «Right-click › Help › Illustrated manual», the program removes the block automatically.

If you opened it by double-clicking the file, close the manual, right-click the file and choose "Properties", tick "Unblock" at the bottom, click OK and open it again.

## Reporting a problem

Report it at [GitHub Issues](https://github.com/Hiura-Souji/AmberPlayer/issues) and include:

- The version, shown in «Right-click › Help › About Amber Player»
- What you did when it happened
- For a crash, the `crash.log` in `portable_config\_log`

!note All log files are kept in `portable_config\_log`: `crash.log` (crashes), `hang.log` (freezes), `start.log`, `load_slow.log`, `menu_slow.log`, `paint_slow.log` (slow repaints of the idle screen), `close.log` and so on. Logs that older versions left in the config folder and next to the program are moved there the first time the new version starts.

## Can a partly downloaded video with missing parts be played?

Yes. Just drag the file in, for example a `.!qB` file a BitTorrent client is still downloading, or a browser's `.part` file.

![The red sections on the seek bar are the missing parts](partial)

- **Red sections on the seek bar** are the parts that are missing or not downloaded yet.
- **When playback reaches a missing part**, it jumps to the next position that has data and shows how much was skipped.
- **When nothing after that has been downloaded yet**, playback stops and waits instead of moving to the next episode. It continues automatically once the data arrives.
- **When it cannot play at all**, the beginning of the file is usually missing, or the MP4 index at the end of the file has not been downloaded yet; the reason is shown on screen.

Turning on "sequential download" in the BitTorrent client makes watching while downloading smoother.

!note After a missing part is skipped, the picture may freeze for a few seconds with sound only, until the next keyframe arrives. This comes from how video is compressed; it is not a crash.
