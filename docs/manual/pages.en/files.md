# Folders and files
> settings

All settings live next to the program, so the whole folder can be copied to a USB drive or another computer and used there.

| Location | Contents |
|---|---|
| `AmberPlayer.exe` | The program |
| `libmpv-2.dll` | The mpv core |
| `icons` | File type icons |
| `mascot` | Pictures of the mascot, Amber-chan |
| `runtime` | Vulkan runtime, used only when the system has none |
| `yt-dlp` | For playing URLs; downloaded when needed |
| `vapoursynth` | For frame interpolation and AI upscaling; downloaded when needed |
| `ai` | Programs and models for AI vocal removal and AI subtitles |
| `portable_config` | All of your settings |

## Inside portable_config

| File | Contents |
|---|---|
| `AmberPlayer.ini` | Interface settings |
| `mpv.conf` | Playback settings |
| `input.conf` | Shortcuts |
| `idle.ini` | Home screen customization |
| `themes` | Custom themes |
| `fonts` | Fonts for subtitles and on-screen messages |
| `shaders` | Shaders |
| `scripts` | mpv scripts |

## Backup

Backing up `portable_config` is enough.

!warn If you have logged in to video sites, this folder also contains the login data. Do not give it to anyone else.

## File associations

«Preferences › General › File associations» lets you choose the formats Amber Player opens and pick an icon style. It only affects the current user and needs no administrator rights.
