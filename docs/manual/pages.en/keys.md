# Keyboard shortcuts
> settings

## Playback

| Key | Function |
|---|---|
| [[Space]] | Play / pause |
| [[←]] [[→]] | Rewind / forward 5 seconds; hold → to speed up temporarily |
| [[Ctrl+←]] [[Ctrl+→]] | Rewind / forward 30 seconds |
| [[PgUp]] [[PgDn]] | Previous / next |
| [[C]] [[X]] [[Z]] | Faster / slower / normal speed |
| [[.]] [[,]] | Next frame / previous frame |
| [[Ctrl+G]] | Go to time |
| [[Ctrl+B]] | Add bookmark |
| [[L]] | A-B loop |

## Sound and window

| Key | Function |
|---|---|
| [[↑]] [[↓]], wheel | Volume |
| [[M]], middle mouse button | Mute |
| [[Enter]], double-click | Fullscreen |
| [[Esc]] | Leave fullscreen |
| [[Ctrl+M]] | Mini mode |
| [[Ctrl+T]] | Always on top |

## Opening and tools

| Key | Function |
|---|---|
| [[F1]], [[Ctrl+K]] | Search commands |
| [[Shift+F1]] | User guide |
| [[Ctrl+O]] | Open file |
| [[Ctrl+U]] | Open URL |
| [[Ctrl+V]] | Paste a URL and play it |
| [[Ctrl+E]] | Screenshot |
| [[Ctrl+I]] | Media info |
| [[I]] | Statistics on screen ([[1]]–[[6]] and [[0]] switch pages while shown) |
| [[F5]] | Preferences |
| [[F6]] | Playlist |
| [[F7]] | Picture / audio adjustments |

## Customizing shortcuts

1. «Preferences › Controls & keys › Shortcuts».
2. Double-click the function you want to change, then press the new key.
3. It takes effect immediately. Press [[Delete]] to clear a shortcut.

The settings are saved in `portable_config\input.conf` using the same syntax as mpv. Keys not listed there keep mpv's defaults.

## Shortcuts while an input method is on

The player window does not let an input method (IME) take the keys, so shortcuts such as [[`]], [[Space]] and the letter keys keep working while a Chinese, Japanese or Korean IME is in its native mode. You can still type with the IME while mpv's console or a selection list is open, and the composition and candidate windows appear at the cursor on the input line (the position is estimated from what you typed; after recalling history or using completion, when it cannot be estimated, they appear one line above the start of the input line). Search and URL boxes are not affected.

mpv's console (the [[`]] key by default) also opens on the idle screen before anything is playing: while it is open the console is shown instead, and closing it brings the idle screen back. With the floating control bar, the console's input line sits above the bar so that the bar never covers it.

To get the standard Windows behaviour back, turn off «Preferences › Controls & keys › Keep shortcuts working while an IME is on».
