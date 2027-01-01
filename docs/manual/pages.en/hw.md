# Automatic hardware tuning
> quality

When Amber Player starts, it checks the graphics card, HDR display, refresh rate, audio device and battery, and chooses suitable settings automatically.

## Hardware info & advice

«Right-click › Scene mode › Hardware info & advice» starts with the conclusion: whether this PC is entry, mid-range or high-end, and which features it can run (hardware decoding, picture enhancement in scene modes, frame interpolation, RIFE, AI upscaling, HDR output). The cards below list the GPU, display and processor, audio device and the settings that were adjusted automatically. "Copy report" copies everything as text, ready to paste into a bug report.

It also points out settings that conflict with this computer, for example:

- 5.1 speakers are connected but the output is set to stereo
- HDR is on for the display but HDR output is off in the player
- There is a graphics card but everything is decoded on the CPU

Each item is explained and the suggested value can be applied with one click.

!note Anything you wrote in `mpv.conf` always wins; automatic tuning never overrides it.

## 10-bit output

The "Display output signal" card in Hardware info shows how many bits the graphics card is sending to the display right now, in which format (RGB or YCbCr), and the highest depth the display itself reports:

- **Already 10-bit**: nothing to set. Amber Player follows it and renders in 10-bit automatically.
- **The display supports 10-bit but the card sends 8-bit**: the card lists the steps for your graphics card. NVIDIA: NVIDIA Control Panel › Display › Change resolution › Use NVIDIA color settings › Output color depth. AMD: AMD Software › Settings › Display › Color Depth. Choose 10 bpc, then restart the player.
- **The display is 8-bit**: nothing to change. 10-bit video is dithered automatically, so you will not see banding.

If 10 bpc is not in the list, the refresh rate is usually too high for the cable bandwidth; lower the refresh rate one step and it appears.

!note 10-bit output is most complete in fullscreen. In a window, Windows composes the desktop in 8-bit unless HDR is on.

!tip When a TV or monitor is connected over HDMI, also check that "Output dynamic range" is "Full" (NVIDIA) or the pixel format is "RGB 4:4:4 Full" (AMD) in the graphics control panel. With "Limited", black looks grey. Windows offers no way to query this, so Hardware info does not show it.

## Decoders

When a video does not play correctly, adjust «Preferences › Video › Decoders & passthrough»:

| Setting | Advice |
|---|---|
| Hardware decoding | Automatic. Change to "Off" if the picture is corrupted or the player crashes |
| Hardware-decoded formats | Common formats |
| Audio passthrough (S/PDIF / HDMI) | With an AV receiver or soundbar choose "AC3／DTS" or "All", or try "Auto" (experimental); keep it off otherwise |
