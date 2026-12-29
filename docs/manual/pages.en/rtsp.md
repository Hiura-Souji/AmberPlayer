# IP cameras and surveillance
> net

Press [[Ctrl+U]] and enter the camera's URL:

```
rtsp://user:password@192.168.1.50:554/path
```

The path depends on the brand; check the camera's manual. `rtsps`, `rtmp`, `srt` and `udp` are supported too.

## Features

- Low latency by default, so the picture is close to real time
- Reconnects automatically after a disconnect, up to 5 times
- The password is not shown in the title or the playlist

## Cannot connect

The player explains the reason. Common ones:

| Situation | What to do |
|---|---|
| Wrong user name or password | If the password contains symbols such as `@` or `:`, URL-encode them |
| Wrong path | Check the manual; different streams have different paths |
| Corrupted picture, cannot connect | Try UDP in «Preferences › Network › RTSP transport» |
| The picture stutters | Turn off "Low-latency live streams" |
