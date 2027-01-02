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

## Theme maker: build a theme in Preferences

«Preferences › Theme maker» (or «Right-click › Appearance › Custom themes › Make a theme…») lets you build a theme without writing a settings file. Every change shows at once and is saved at the same time.

![The Theme maker page in Preferences](prefs_thememaker)

- The "Theme maker (basics)" page: theme name, which theme it is based on, accent color, background image, frosted glass and its tint strength, control bar style, idle screen style, floating control bar, and corner radius.
- The "Theme maker (characters)" page: scenes, the character and her lines, the small character on an empty playlist, and the theme icon (see "Characters, scenes and lines" below).
- The "Theme maker (colors)" page: the colors of each part of the control bar, the panels and the idle screen, 16 items in all. An item that shows "Theme default" is not set and follows the base theme; press "Default" to clear a color you set.

If you are using a built-in theme, your first change creates a new custom theme based on it; the built-in theme itself is never changed. To start another one, press "New theme…" and give it a name; if the current theme is a custom one, it is copied in full (dark and light versions and background images).

| Item | Description |
|---|---|
| Author, Author's link | Optional. When filled in, they are shown in the «Custom themes» menu (after the name) and in "About this theme…"; only links that start with `http://` or `https://` are accepted |
| Background image | Press "…" to pick a picture. It is copied into the theme folder so that the theme stays complete when you move or share it; typing a full path does the same |
| Dark / light version | Press "Create or switch…" to make the other version of this theme, or to switch to it if it exists |
| Export theme pack | Press "Export…" to pack the theme into one `.ambertheme` file you can send to others (see "Theme packs" below) |
| Reset this page | Puts the items on this page back to following the base theme; the name and the base stay |

The result is `portable_config\themes\<theme name>\theme.ini` (`theme_light.ini` for the light version). It is the same kind of file as the hand-written one described below, so you can mix both ways.

## Characters, scenes and lines

A custom theme can have its own character that changes picture and talks, like the built-in Amber-chan. Everything is set with buttons on the "Theme maker (characters)" page, and the pictures you choose are copied into the theme folder:

![The Seasons theme: one theme with seven scenes; a click switches to the next one and shows a line](theme_seasons_light)

| Item | Description |
|---|---|
| Scenes (several backgrounds) | Press "Add scene pictures…" to add more background pictures. With two or more, a click on the right side of the idle screen switches to the next one. Good for themes whose character is painted into the background |
| Character | Press "Add character pictures…" and choose PNGs with a transparent background. The character stands on the right of the idle screen; with several pictures a click switches to the next one. Shown only when the idle screen style is ACG |
| Lines | Press "Edit lines…" and write one line each. The speech bubble says them in turn when the character is clicked (or the scene changes) |
| Empty-playlist character | The small character standing in the middle of an empty playlist; "When clicked" is the picture shown for a few seconds after a click |
| Theme icon | The program icon while this theme is in use. Choose an `.ico`, or a PNG/JPG to have it converted |

When a theme has both character pictures and several backgrounds, a click changes the character; scenes change only when there are no character pictures. If you picked your own picture with «Appearance › Background image», yours is used and the scenes do not change.

Lines can come in several languages: `figure.txt` is the default, and `figure.en.txt` (English), `figure.ja.txt` (Japanese) and `figure.zh-CN.txt` (Simplified Chinese) are used when the interface is in that language; a missing one falls back to `figure.txt`.

!note All of this follows «Preferences › Appearance & window › Show the mascot»: when it is off, the character is hidden and a click neither changes the scene nor shows a line.

## Making your own theme

You can also write the settings file yourself: create an `.ini` file in `portable_config\themes` and write only the items you want to change:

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
| `bg_image` | The theme's own background image, placed in the same folder. Several separated by `|` make scenes (`bg_image=porch.jpg|festival.jpg`) |
| `figure` | The character on the right of the idle screen; several pictures separated by `|` (`figure=pose1.png|pose2.png`) |
| `figure_list` | The small character on an empty playlist: `figure_list=asleep.png|awake.png`; the second one is optional |
| `author`, `link` | The author and a link to their page (optional) |

**Dark and light as a pair**: put two files in the same folder and add `_light` to the name of the light one (for example `my.ini` and `my_light.ini`). The Dark / Light switch at the top of «Right-click › Appearance» then moves between the two.

**One folder per theme**: when a theme has several files, make a subfolder in `portable_config\themes` and put its `.ini` files (dark and light) and its background images there, for example `themes\MyTheme\my.ini`, `my_light.ini` and `wall.jpg`, so they are not all scattered on one level. Files placed directly in `themes` still work.

The four bundled themes (cat ears, fox ears, rabbit ears and Seasons, each in dark and light) are made this way. They are in `themes\nekomimi`, `kitsune`, `usagi` and `seasons`, and you can use them as examples; Seasons has seven scenes (cherry blossoms, the veranda, the festival, the riverside, the beach, a shrine in autumn leaves and a snowy day) and lines in four languages, so it is the one to look at for scenes. If you do not want them, delete the folders; later updates will not put them back.

When a theme has its own background image (`bg_image`), its background is remembered separately: a picture you chose under another theme does not replace it, and a picture you pick with «Appearance › Background image» while this theme is active applies to this theme only.

Once saved it appears under «Right-click › Appearance › Custom themes». For every available item, see the example file `範例主題.ini` in the same folder.

## Theme packs: installing and sharing themes

A theme pack is a single file with the extension `.ambertheme`. It holds the theme's `.ini` files and background images, plus any character pictures, lines and icon (it is a zip file; rename it to `.zip` to look inside).

**To install one**, use any of these:

- Drag the theme pack onto the Amber Player window. A `.zip` that contains a theme, or a whole theme folder, works too.
- «Right-click › Appearance › Custom themes › Install theme pack…», then pick the file.
- In «Preferences › General › File associations», check `.ambertheme` and apply. After that, double-clicking a theme pack in Explorer installs it.

The theme is applied right away (the light variant if you are using a light theme). Its files go to `portable_config\themes\<theme name>\`, which is then an ordinary theme folder you can edit as described above. If a theme with the same name exists, you are asked before anything is replaced.

**To share your own**, switch to the custom theme, then choose «Right-click › Appearance › Custom themes › Export current theme…». The settings files (dark and light), background images, character pictures, lines and icon in the theme folder are packed into one `.ambertheme` file that you can send to anyone.

!note A theme pack may contain only settings files (`.ini`), images, an icon (`.ico`) and text files (`.txt`, `.md`); other files are skipped. Limits: 24 MB per file, 80 MB in total, 60 files. Background and character pictures named in the settings must be files inside the pack.

## Getting more themes

«Right-click › Appearance › Custom themes › Get more themes…» opens the theme library: the list of themes is on the left, and the preview image, author and description are on the right. Pick one and press "Install and apply"; themes you already have are marked with a check. When there are many themes, type in the search box above the list to filter it (by name, author, tag or description; separate several words with spaces). The Up and Down keys in the search box move the selection. A name too long for the list shows in full when you rest the pointer on its row; on the right, the name, author, tags and description take as many lines as they need, and you can scroll with the wheel when they are long.

![Get more themes: search at the top, the list on the left, preview and description on the right](themelib)

The library lives on GitHub ([AmberPlayer-Themes](https://github.com/Hiura-Souji/AmberPlayer-Themes)), so you can browse it in a web browser too. The list and the preview images are downloaded first; a theme pack is downloaded only when you install it, and it goes through the same checks as a pack dragged onto the window.

To share your own theme, press "Submit my theme…" in that window to see how: you need the theme pack, a preview image and a few lines of description.

## Program icon that follows the theme

The icon in the title bar, on the taskbar and in Alt+Tab takes the accent color of the current theme. With a very bright accent color (near white, bright yellow) the play button turns dark so that it stays visible. The ACG frosted and Amber-chan themes, and custom themes based on them, get a cat-ear icon.

A custom theme can bring its own icon: press "Choose icon or picture…" on the "Theme maker (characters)" page, or put an `icon.ico` in the theme folder yourself.

| Setting («Preferences › Appearance & window») | Description |
|---|---|
| Program icon follows the theme | On by default. Turn it off to always use the original amber icon |
| Cat-ear icon for ACG themes | On by default. Turn it off to keep the ordinary square icon (its color still follows the theme) |
| Change shortcut icons too | Off by default. When on, shortcuts to Amber Player on the desktop, in the Start menu and pinned to the taskbar (whoever created them) change as well; turning it off puts the original icon back |
| Add other shortcuts | Shortcuts kept in other folders are not found automatically; add them here |

!note The icon of the `AmberPlayer.exe` file itself, as shown in Explorer, is stored inside the file and does not change. A pinned taskbar icon sometimes updates only after you sign in to Windows again.
