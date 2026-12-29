# Download, install and update
> start

## Install

1. Download `AmberPlayer-vVERSION-win64.zip` from [GitHub Releases](https://github.com/Hiura-Souji/AmberPlayer/releases).
2. Extract it to any folder, for example `D:\AmberPlayer`.
3. Run `AmberPlayer.exe`. There is no installer and nothing is written to system folders.

The archive already contains tuned settings, fonts and commonly used shaders, so it works as soon as it is extracted.

!warn Do not run it from inside the archive, and do not put it in `C:\Program Files`. The program must be able to write to its own folder to save settings.

## System requirements

| Item | Requirement |
|---|---|
| Operating system | Windows 10 / 11, 64-bit |
| Video site logins, Bahamut Anime | WebView2 Runtime (built into Windows 11) |
| AI vocal removal | Microsoft Visual C++ Redistributable; the program tells you when it is missing |
| Frame interpolation, AI features | Downloaded only when needed; they take no space if unused |

## "Windows protected your PC"

The program is not digitally signed yet, so Windows shows a warning. Once you are sure the file came from the GitHub page above, click "More info › Run anyway".

## Update

1. Choose «Right-click › Help › Check for updates».
2. Click "Update Amber Player". When it finishes you can restart right away and playback continues where it stopped.

![Update window](update)

The manual, background images and file icons are updated together. If you only replaced `AmberPlayer.exe`, the missing files are downloaded automatically the first time the new version starts; if you delete them by mistake later, clicking "Update Amber Player" once brings them back.

The same window also updates the mpv core, yt-dlp and the shaders. The old mpv is backed up when it is updated, so it can be restored with one click if something goes wrong.

!warn Do not extract a new archive over the old folder: it overwrites your own settings in `portable_config`.

## Uninstall

Just delete the folder. If you set up file associations, first go to «Preferences › General › File associations» and click "Remove all".
