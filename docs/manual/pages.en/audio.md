# Audio settings
> sound

![Audio menu](audio)

## Common features

| Feature | Description |
|---|---|
| Audio track | Switch language or commentary tracks |
| Audio output device | Switch between speakers, headphones and HDMI |
| Audio effects › Dialogue boost | For when the dialogue is too quiet |
| Audio effects › Volume leveling | Lifts quiet parts and tames explosions; good at night |
| Audio effects › Equalizer | [[F7]], 10 bands |
| Audio effects › Pitch / key | Changes the pitch without changing the speed |
| Audio effects › Channels | Swap left/right, mix to mono, listen to one side only |
| Vocal removal (karaoke) | Removes the vocals and keeps the accompaniment; a quick and an AI method |

## Sound and picture are out of sync

Use "Audio delay +0.1 s" and "Audio delay -0.1 s" in «Right-click › Audio › Audio delay»; "Reset audio delay" restores it. Bluetooth headphones have a delay of their own and are the most common reason to need this.

## Volume above 100%

When the source is too quiet you can keep turning it up. The limit is set in «Preferences › Audio › Maximum volume».

## Bluetooth headphones sound bad

In the Windows sound settings, choose the "Headphones (Stereo)" output device, not "Hands-Free".

## Headphone correction

Every headphone model colors the sound in its own way. Headphone correction flattens it using measurements of that model. It is separate from the 10-band equalizer, and you can use both at once.

1. Press [[F7]] to open the adjustments window and look at "Headphone correction" at the bottom.
2. Press "Choose model…", type a few words of the model name (for example `hd 650` or `sony 1000`), pick your headphones and press "Apply".
3. After that, use the "Enable" switch.

The model list and the measurements come from the open-source [AutoEq](https://github.com/jaakkopasanen/AutoEq) project (more than eight thousand measurements). The list is downloaded the first time you open it, and a model's settings file is downloaded only when you choose that model. Many models have several measurement sources; the source is shown after the name, so try another one if the result does not sound right.

If you already have an Equalizer APO or AutoEq settings file (`ParametricEQ.txt`, `FixedBandEQ.txt` or `GraphicEQ.txt`), press "Import file…" to use it. Settings files are kept in `portable_config\headphone_eq`, one `.txt` per model.

## Different settings for headphones and speakers

Check "Separate settings for each output device" in the [[F7]] adjustments window. The equalizer and the headphone correction are then remembered per output device: switching to your headphones brings back the headphone settings, and switching to the speakers brings back theirs. A device seen for the first time starts with both turned off.
