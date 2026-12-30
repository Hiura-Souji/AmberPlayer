# Customizing the home screen and themes
> look

## Customizing the home screen

Go to «Preferences › Idle screen». There is a preview at the top and changes show immediately; "Cancel" undoes all of them.

![The Idle screen page](prefs_idle)

| Setting | Description |
|---|---|
| Show logo, Logo image, Logo size | Use your own picture, or hide it |
| Show title, Title text, Title size, Title color | The program name by default |
| Show version line, Show hint | The line under the title and the hint at the bottom; both texts can be changed |
| Background image | Pick from thumbnails, or choose your own picture |
| Background color, Dim background image | The color used without a picture; dim the picture when it is too bright to read the text |

Finer details are in the settings file `portable_config\idle.ini`. "Edit idle.ini…" at the bottom of the same page opens it in the built-in editor; **changes apply as soon as you save**.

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

![Festive logos](festival)

There are 16 festivals. Children's Day, Teachers' Day and Mother's Day fall on different dates around the world, and some festivals are only celebrated in certain places, so the "Holiday region" decides which ones appear and when.

| Festival | Shown automatically on |
|---|---|
| New Year | 30 Dec – 1 Jan (until 3 Jan in Japan) |
| Lunar New Year | Lunar New Year's Eve – day 5 |
| Lantern Festival | The day itself and the day before (Taiwan, Mainland China) |
| Valentine's Day | 13 – 14 Feb |
| Children's Day | The day itself and the day before: 4 Apr in Taiwan, 1 Jun in Mainland China, 5 May in Japan, 20 Nov elsewhere |
| Mother's Day | The day itself and the day before: second Sunday of May; in the UK and Ireland, the Sunday three weeks before Easter |
| Dragon Boat Festival | The day itself and the day before (Taiwan, Mainland China) |
| Mid-Autumn Festival | The day itself and the day before (Taiwan, Mainland China, Japan) |
| Teachers' Day | The day itself and the day before: 28 Sep in Taiwan, 10 Sep in Mainland China, 5 Oct in the UK and internationally |
| Double Ninth Festival | The day itself and the day before (Taiwan, Mainland China) |
| Halloween | 29 – 31 Oct |
| Christmas | 20 – 25 Dec |
| Setsubun | The day itself and the day before: 3 Feb, 2 Feb in some years (Japan) |
| Hinamatsuri | 2 – 3 Mar (Japan) |
| Tanabata | 6 – 7 Jul (Japan) |
| Summer festival | 13 – 16 Aug (Japan) |

In «Preferences › Appearance & window › Festive logo and outfit» you can choose:

| Option | Effect |
|---|---|
| Automatic (by date) | The default. Follows the dates above |
| Off | Always the normal logo |
| New Year, Lunar New Year… | Always that one, whatever the date and region |

"Holiday region" on the same page:

| Option | Effect |
|---|---|
| Automatic | The default. The Traditional Chinese interface uses Taiwan, Simplified Chinese uses Mainland China and Japanese uses Japan; other languages follow the Windows region setting |
| Taiwan, Mainland China, Japan, UK and Ireland, International | Always that region's festivals and dates |

- Every theme has its own set of logos: the amber cube, PotPlayer's circle, GOM's orange circle, Modern X's triangle, and the small title bar logos of ACG, YouTube and Bilibili.
- When dates collide, the lunar festival wins: Valentine's Day during Lunar New Year still shows the Lunar New Year logo. In the Japan region it is the other way round.
- With the [Amber-chan theme](theme), Amber-chan on the main screen also wears an outfit for the festival.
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
