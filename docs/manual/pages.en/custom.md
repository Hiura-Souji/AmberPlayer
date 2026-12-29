# Customizing the home screen and themes
> look

## Customizing the home screen

The settings file is `portable_config\idle.ini`. Open it from «Preferences › Appearance › Idle screen»; **changes apply as soon as you save**.

| Item | Description |
|---|---|
| `logo` | Path of the logo image; `none` hides it |
| `logo_scale` | Logo size, 30–300 |
| `title`, `title_color`, `title_size` | Title text, color and size |
| `subtitle` | The line under the title; the version by default |
| `hint` | The hint text at the bottom |
| `background` | Background color, for example `202020` |
| `background_image` | Background image |
| `background_dim` | How much the background image is dimmed, 0–90 |

The text can contain `{app}`, `{version}` and `{mpv}`. Image paths can be relative, for example `images\logo.png`, so the whole folder still works after being moved to another computer.

## Festive logos

During festivals the logo on the home screen changes to a festive version and changes back by itself afterwards.

![Logos for the 8 festivals](festival)

| Festival | Shown automatically on |
|---|---|
| New Year | 30 Dec – 1 Jan |
| Lunar New Year | Lunar New Year's Eve – day 5 |
| Lantern Festival | The day itself and the day before |
| Valentine's Day | 13 – 14 Feb |
| Dragon Boat Festival | The day itself and the day before |
| Mid-Autumn Festival | The day itself and the day before |
| Halloween | 29 – 31 Oct |
| Christmas | 20 – 25 Dec |

In «Preferences › Appearance › Festive logo» you can choose:

| Option | Effect |
|---|---|
| Automatic (by date) | The default. Follows the dates above |
| Off | Always the normal logo |
| New Year, Lunar New Year… | Always that one, whatever the date |

- Every theme has its own set of logos: the amber cube, PotPlayer's circle, GOM's orange circle, Modern X's triangle, and the small title bar logos of ACG, YouTube and Bilibili.
- When dates collide, the lunar festival wins: Valentine's Day during Lunar New Year still shows the Lunar New Year logo.
- Lunar festival dates are built in up to 2060.
- If you replaced the logo yourself or hid it, it is not changed.
- If you changed the accent color, logos that follow it (GOM, Modern X, ACG, YouTube) stay as they are, because the festive versions are drawn in the default colors.

## Making your own theme

Create an `.ini` file in `portable_config\themes` and write only the items you want to change:

```
name=My theme
base=acg_light
accent=#FF7A3D
bg_image=wall.jpg
glass_alpha=60
```

| Item | Description |
|---|---|
| `name` | The name shown in the menu |
| `base` | Which theme to start from; add `_light` for the light variant |
| `accent` | Accent color |
| `glass` | `yes` turns on the frosted look |
| `glass_alpha` | Strength of the frosted tint, 0–100 |
| `glow1`–`glow3` | Glow colors used when there is no background image |
| `bg_image` | The theme's own background image, placed in the same folder |

Once saved it appears under «Right-click › Appearance › Custom themes». For every available item, see the example file `範例主題.ini` in the same folder.
