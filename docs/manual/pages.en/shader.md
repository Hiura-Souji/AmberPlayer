# Video enhancement and frame interpolation
> quality

![Video enhancement menu](shader)

«Right-click › Video › Video enhancement (shaders)». Each option names the GPU class it is meant for.

## Upscaling and sharpening

Shaders make low-resolution video look clearer on a large screen. Picking one preset is enough; to stack shaders, tick them under "Individual shaders". A combination you like can be kept with "Remember current set".

If shader files are missing, download them from «Right-click › Video › Video enhancement (shaders) › Download / update shaders» (the same window as «Right-click › Help › Check for updates»).

## Frame interpolation

| Method | Runs on | Good for |
|---|---|---|
| Frame interpolation 60fps (MVTools) | CPU | Most computers |
| AI frame interpolation (RIFE) | GPU | About RTX 3060 and up; mid-range cards up to 720p |

1. The first click opens the install window; click "Install VapourSynth" or "Install RIFE".
2. After installation, **click the menu item again** to turn interpolation on.

!note "Smooth motion (frame blending)" in Preferences is not frame interpolation. It only blends neighboring frames so 24fps looks smoother on a 60Hz display; it does not create new frames.

## AI upscaling (AnimeJaNai)

!note Experimental. The only card tested here is a GTX 1650: it works, but that card manages real time at 480×270 only, and about 5 frames per second at 1280×720. A user reports that an RTX 4080 SUPER upscales 1080p to 4K in real time (23.976 fps, no dropped frames); there is no data yet for cards in between.

Uses the AnimeJaNai models to double the resolution of anime, for example 1080p to 4K. Lines come out cleaner than with shader upscaling, but it needs a very strong GPU.

1. The first click on "AI upscaling AnimeJaNai" opens the install window; click "Install AnimeJaNai upscaling" (about 60 MB).
2. After installation, **click the menu item again** to turn it on.
3. Pick a model under "AnimeJaNai model":

| Model | What the author's own player recommends (1080p to 4K) |
|---|---|
| Performance | RTX 3060 and up |
| Balanced | RTX 3080 and up |

This player uses generic DirectML, which is somewhat slower than the author's player, so expect to need a stronger card.

Tick "Use the sharp model" for sharper lines.

- When the GPU can't keep up, it switches to the Performance model; if that is still too slow, it turns itself off.
- Mid-range GPUs always use the Performance model and are not offered videos at 720p and above. It is not offered on integrated graphics or while a laptop runs on battery.
- Videos above 1080p and HDR videos are left alone.
- It cannot be on at the same time as frame interpolation or RTX Video Super Resolution.
- It needs a DirectX 12 graphics card. If the card or its driver does not support it, a message says it could not start and it turns itself off; the reason is written to `portable_config\_log\vsynth.log`.

!note The models are made by the-database and licensed CC BY-NC-SA 4.0, for non-commercial use only. They are not part of the release package; the installer downloads them straight from the author's GitHub.

## NVIDIA RTX features

With an RTX graphics card, "NVIDIA RTX Video Super Resolution" and "NVIDIA RTX Video HDR" are added. Turning them on switches off shader upscaling, frame interpolation and AI upscaling automatically to avoid processing twice. The switches are remembered and applied again the next time the player starts.
