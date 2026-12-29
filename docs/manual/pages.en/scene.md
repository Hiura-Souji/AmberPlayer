# Scene modes
> quality

No need to study parameters: pick a mode and suitable settings are applied.

![Scene modes](scene)

| Mode | What it does |
|---|---|
| Anime | Debanding and smooth motion; anime-specific upscaling when the video is smaller than the screen |
| Movie | High-quality upscaling, less judder, dialogue boost for 5.1 / 7.1 sources |
| Sports / games | Frame interpolation plus light sharpening |
| Music | Same loudness for every song |
| Lecture / talk | Dialogue boost, volume leveling and sharpening |
| Power saving | Effects off, hardware decoding on |
| Standard | Back to your original settings |

## Automatic selection

"Choose automatically by content" is on by default and decides as follows:

- Audio only: Music
- ASS subtitles or a fansub-style file name: Anime
- Longer than 70 minutes: Movie
- "課程" or "lecture" in the file name: Lecture

## Upscaling and interpolation together

Tick "Also interpolate frames in Anime and Movie modes"; from then on those two modes upscale and interpolate at the same time.

- [Install the interpolation components](shader) first.
- Upscaling only happens when the video resolution is lower than the screen's.
- On mid-range GPUs the Anime mode only upscales videos up to 720p; integrated graphics do not upscale.
- Laptops do not interpolate while on battery.

## It steps down when the PC cannot keep up

When too many frames are dropped during playback, the player turns off interpolation, switches to light upscaling, turns upscaling off and finally turns smooth motion off, in that order, and shows a message.

!tip When playback stutters, try "Power saving" first. If it becomes smooth, the effects were too heavy.
