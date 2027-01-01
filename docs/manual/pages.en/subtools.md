# Subtitle tools
> subs

All of them are in «Right-click › Subtitles › Subtitle tools». The original files are never modified; results are saved as new files.

## Subtitle timing / merge

| Function | Use |
|---|---|
| Shift timing | Make everything earlier or later, for example `+500` or `-1500` |
| Convert FPS | For example 23.976 to 25 |
| Merge subtitles | Join several subtitles into one |

After adjusting the delay during playback, click "Use delay" before running it to write the delay into the file.

## Auto sync

For fitting TV-release subtitles to the Blu-ray version of a video. Choose the two videos; the program compares the audio and finds the new position of every subtitle section.

## Auto sync with one video

For when you only have the video you want to watch, not the one the subtitles were made for. This feature is experimental.

1. Open «Right-click › Subtitles › Subtitle tools › Auto sync subtitles (one video; experimental)».
2. Add the subtitle file and check "Video the subtitles are for" (by default, the one playing).
3. Click "Run". The program detects speech in the video and matches it against the timing of every subtitle line to find the offset.

- Speed differences caused by a different frame rate (for example 25 and 23.976) are recognized and corrected too.
- The result says how many seconds the subtitles were shifted and what share of the lines match speech. Nothing is written when the match is not clear enough.
- For a very large offset, raise "Search up to this many seconds either way" (60 by default) and try again.
- Speech detection runs on your computer; no model has to be downloaded.

## Subtitle font check

Lists the fonts a subtitle uses and marks the ones missing on your computer.

## Auto-loading subtitle fonts

If you have a font pack, point «Preferences › Subtitles › Online subs & fonts» to its folder. The fonts a video needs are loaded automatically when it opens, without installing them in Windows.

An external ASS subtitle file is checked as a whole. For an ASS subtitle stored inside an MKV, the fonts named in its style table are checked.

## Load only the fonts in use

Fonts in `portable_config\fonts` work for subtitles and on-screen text without being installed. Every file open used to read every font in that folder (over 100 MB with the bundled ones), which adds several seconds on a slow hard disk, and more if you add fonts of your own.

Now only the fonts in use are read («Preferences › Subtitles › Online subs & fonts › Load only the fonts in use», on by default):

- the subtitle font, the on-screen display (OSD) font, and any other font named in the profiles of `mpv.conf` or in `script-opts`
- the fonts a subtitle file asks for (see the previous section)
- small font files up to 2 MB (icons and symbols)

The other fonts stay in the folder and are read only when needed.

!note An ASS subtitle inside an MKV that names a font only in an override tag (`\fn`), when the video does not carry that font, cannot be covered and is shown in another font. For such a video, turn this switch off to get the old behavior. Also, after you change the OSD font, restart the player to see the new one.

## Organize fonts

Tidies a font folder: removes duplicates, renames, sorts into subfolders. Mistakes can be undone.
