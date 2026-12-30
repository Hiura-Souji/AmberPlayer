# Automatic hardware tuning
> quality

When Amber Player starts, it checks the graphics card, HDR display, refresh rate, audio device and battery, and chooses suitable settings automatically.

## Hardware info & advice

«Right-click › Scene mode › Hardware info & advice» lists what was detected and points out settings that conflict with this computer, for example:

- 5.1 speakers are connected but the output is set to stereo
- HDR is on for the display but HDR output is off in the player
- There is a graphics card but everything is decoded on the CPU

Each item is explained and the suggested value can be applied with one click.

!note Anything you wrote in `mpv.conf` always wins; automatic tuning never overrides it.

## Decoders

When a video does not play correctly, adjust «Preferences › Video › Decoders & passthrough»:

| Setting | Advice |
|---|---|
| Hardware decoding | Automatic. Change to "Off" if the picture is corrupted or the player crashes |
| Hardware-decoded formats | Common formats |
| Audio passthrough (S/PDIF / HDMI) | With an AV receiver or soundbar choose "AC3／DTS" or "All", or try "Auto" (experimental); keep it off otherwise |
