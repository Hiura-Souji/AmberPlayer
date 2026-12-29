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

## NVIDIA RTX features

With an RTX graphics card, "NVIDIA RTX Video Super Resolution" and "NVIDIA RTX Video HDR" are added. Turning them on switches off shader upscaling and frame interpolation automatically to avoid processing twice. The switches are remembered and applied again the next time the player starts.
