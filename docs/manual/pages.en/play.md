# Playback controls
> play

## Basics

| Action | Mouse | Keyboard |
|---|---|---|
| Play / pause | Play button on the control bar | [[Space]] |
| Fullscreen | Double-click the picture | [[Enter]]; [[Esc]] to leave |
| Rewind / forward 5 seconds | Control bar buttons | [[←]] [[→]] |
| Rewind / forward 30 seconds | 　 | [[Ctrl+←]] [[Ctrl+→]] |
| Volume | Wheel | [[↑]] [[↓]] |
| Mute | Press the wheel (middle button) | [[M]] |
| Previous / next | Control bar buttons | [[PgUp]] [[PgDn]] |

## Playback speed

- [[C]] faster, [[X]] slower, [[Z]] back to normal; 0.1× per press.
- **Holding [[→]]** plays at 2× for as long as you hold it. A short press still skips forward 5 seconds.
- By default the pitch does not rise when playback is sped up.

## Mouse gestures

| Gesture | Effect |
|---|---|
| Drag left / right | Seek back / forward |
| Drag up / down | Change the volume |
| Double-click the left or right side | Rewind / forward 10 seconds |
| Double-click the middle | Fullscreen |
| Press and hold for about 0.3 seconds, then drag | Move the window (windowed mode; the pointer becomes a four-way arrow) |

If you prefer not to use them, turn them off in «Preferences › Controls & keys › Mouse gestures». Moving the window with press-and-hold can be turned off separately in «Preferences › Controls & keys › Press and hold, then drag → move the window».

## Using the wheel to seek

«Preferences › Controls & keys › Mouse wheel» offers "Volume", "Seek" and "Do nothing". With Seek, each notch is 5 seconds.

![Mouse wheel setting](prefs_wheel)

## Choosing what the mouse buttons do

«Preferences › Controls & keys» lets you pick an action for four mouse buttons:

| Button | Default |
|---|---|
| Left click | Follow key settings; the bundled settings bind nothing, so nothing happens |
| Middle button (wheel click) | Follow key settings, which is mute |
| Side button (back), Side button (forward) | Follow key settings, which is previous and next |

Actions you can pick: Play / pause, Toggle fullscreen, Mute, Previous, Next, Rewind 5 s, Forward 5 s, Previous chapter, Next chapter, Screenshot, Playlist, Always on top.

- Once **Left click** has an action, the player waits about 0.3 seconds after the click to make sure it is not a double click, so double-click fullscreen keeps working; drags and gestures do not count as a click. If input.conf binds the left button to something, the action picked here replaces it.
- With "Follow key settings (input.conf)" the middle and side buttons do what input.conf says; once you pick an action, this setting wins. While [[Ctrl]], [[Shift]] or [[Alt]] is held, input.conf still decides.

![Mouse button settings](prefs_mouse)

## Window

- **Mini mode** [[Ctrl+M]]: shrinks the player into a screen corner and keeps it on top, handy for watching while working.
- **Always on top** [[Ctrl+T]]; it can also be limited to while a video is playing. Both are in «Right-click › Window».
- **Pause when minimized**: turn it on in «Preferences › Playback & screenshots»; playback continues when the window is restored.

![Mini mode](mini)
