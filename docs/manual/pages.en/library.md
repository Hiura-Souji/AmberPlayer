# Media library
> play

Turns your video folders into a wall of tiles: one tile per film, one per series, and it remembers how far you got in each. Open it from «Right-click › Media library», or press [[F1]] and type "library".

![Media library](library)

## Getting started

1. Click "Folders…" at the top right, then "Add folder", and choose a folder that holds videos. You can add several
2. Wait for the scan to finish; thumbnails appear one by one

After that the folders are rescanned every time the library is opened, so newly added videos show up. You can also press [[F5]].

## How things are grouped

| Situation | Result |
|---|---|
| Several episodes in one folder (file names differ only by episode number) | Merged into one series tile; click it to see the episodes |
| Season folders such as `Season 1` or `第二季` | Merged with the other seasons into one series |
| A single video | One film tile |
| Samples, trailers, extras, NCOP / NCED | Not shown |

Titles come from the folder and file names; release group, resolution, codec and similar tags are removed automatically. Pictures are looked for in this order:

1. A poster in the folder: `poster.jpg`, `folder.jpg`, `cover.jpg`, or an image with the same name as the video (same as Kodi)
2. Otherwise a frame from the video is used as the thumbnail

When the folder contains `movie.nfo` or `tvshow.nfo`, the title and year in it are used. A `.nomedia` file in a folder keeps it from being scanned.

!tip The media library only looks at what is on your computer and never goes online. For online plot summaries, cast and posters, try the author's other program, MediaShelf.

## Watching

![Episode page of a series](library_series)

| Action | Effect |
|---|---|
| Click a film | Plays it; a half-watched one continues where you stopped |
| Click a series | Shows its episodes; the play button at the top picks the episode you should watch next |
| Double-click an episode | Plays that episode |
| Right-click | Play, Mark as watched / unwatched, Show in File Explorer |
| [[Backspace]], the mouse's Back button | Returns from the episodes to the wall |

"Continue watching" at the top lists only half-watched films and series that still have a next episode, most recent first. The number at the top right of a tile is the count of unwatched episodes; a tick means everything has been watched.

A video counts as watched at 90%; watched videos start from the beginning next time.

!warn What you watch in private playback is not recorded in the media library.
