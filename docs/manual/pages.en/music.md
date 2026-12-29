# Music page and lyrics
> sound

![Music page](music_dark)

When music is playing, the player shows a large cover, the song title and synced lyrics, with the blurred cover as the background.

## Turning it on or off

«Right-click › Audio › Music mode › Music page (cover and lyrics)». It is on by default in the ACG Frosted theme and off in the others.

## Lyrics

Put the lyrics file next to the song. With the **same file name** it is matched automatically:

```
Sunny Day.mp3
Sunny Day.lrc
```

It looks in this order: an `.lrc` in the same folder, a `Lyrics` or `歌詞` subfolder, then lyrics embedded in the file. Lyrics are not fetched from the internet at present.

- Click any line of the lyrics to jump there.
- In a narrow window the layout becomes stacked; in fullscreen the whole page is enlarged.

![Light version](music_light)

## Writing LRC files

LRC is plain text and can be edited in Notepad:

```
[ti:Amber Goodnight]
[00:11.43]傍晚的風吹過窗台
[00:11.43]The evening breeze drifts past the sill
[00:17.14]貓咪打了一個哈欠
```

| Syntax | Effect |
|---|---|
| `[00:11.43]` | Show this line at 11.43 seconds |
| Two lines with the same time | Bilingual; the second line is the translation |
| `[00:34.29][01:31.43]Chorus` | The same line appears at two times |
| `[offset:500]` | All lyrics appear 500 milliseconds earlier |

UTF-8 is recommended. Older Big5 and GBK (Chinese) and Shift-JIS (Japanese) files are read as well.

## Word-by-word highlighting (karaoke)

![Word-by-word highlighting: the text lights up as it is sung](karaoke)

When the lyrics file has a time for every word, the line being sung changes color word by word along with the singing. Such lyrics are called "enhanced LRC", and both notations are understood:

| Notation | Example |
|---|---|
| Angle brackets | `[00:11.43]<00:11.43>傍<00:11.88>晚<00:12.33>的<00:12.78>風<00:13.23>` |
| Square brackets | `[00:11.43]傍[00:11.88]晚[00:12.33]的[00:12.78]風[00:13.23]` |

Each time is when the following character or word starts; the last time is when the line ends (it can be left out). In English, one time per word works.

«Right-click › Audio › Music mode › Karaoke lyric fill» offers:

| Option | Effect |
|---|---|
| Only when lyrics have word timing (default) | Ordinary LRC lines still light up as a whole |
| Also for ordinary lyrics | Lyrics without word timing are filled at a pace estimated from each line's length |
| Off | Every line lights up as a whole |

!tip Together with AI vocal removal and Pitch / key under «Audio», this is enough for singing along.

## Visualization

The same menu can switch to animations such as a spectrum or a waveform. Visualization and the music page are mutually exclusive: choosing an effect turns the page off.

!tip Pressing [[I]] on the music page to see statistics temporarily brings back the normal picture; press it again to return.
