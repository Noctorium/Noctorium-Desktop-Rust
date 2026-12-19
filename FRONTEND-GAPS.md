# Noctorium Rust as a front-end: what is carried over, and what is not yet

Opened by Noctorium from **Settings › Front end**, this window gets the address of Noctorium's player page in
`NOCTORIUM_ADDRESS` and talks to it over the page's own connection, `/api/live` (see `src/remote.rs`). Nothing
plays here then: Noctorium plays, and this window shows and steers it. Started without `NOCTORIUM_ADDRESS` it is
still the app on its own, as before.

## Carried over: Noctorium does it, this window shows it

- **What plays:** the song, play/pause, the position (moving on between messages), the length, the format.
- **The controls:** play/pause, next, previous, seek, stop, volume, mute, shuffle, repeat, speed.
- **The queue:** its songs and place, shuffle and repeat, autoplay's suggestions. Jump, remove, move, shuffle
  upcoming, clear upcoming, clear, play or keep a suggestion.
- **Playing songs:** from any page (a list, shuffled, play next, add to the queue), song radio, artist radio,
  "not for this radio".
- **Likes:** sent to Noctorium, which likes the song on its service too. The heart here is this window's own list.
- **Search** (Music): the words go to Noctorium, bangs and all, and its songs show by service.
- **Home**: Noctorium's rows of songs, and Refresh asks it for new ones.
- **Library**: the YouTube and SoundCloud playlists of Noctorium's accounts; opening one opens it there.
- **Noctorium's notices** show as this window's toasts; a command it turns down says why.
- **Losing Noctorium:** the bar empties, and the window connects again by itself when Noctorium is back.
- **Left to Noctorium:** scrobbling, Discord and account presence, Connect's now playing, the sleep timer,
  SponsorBlock skips, crossfade. This window does none of them as a front-end, so nothing is done twice.

## Not yet: still this window's own

These pages still use this window's own services and storage: they work, but are not Noctorium's.

- **Home's rows of playlists, Jump back in; Search for radio, lyrics, playlists and people; the Library's own
  playlists, likes and other services; artist pages:** this window's own. What they play goes to Noctorium.
  Next: Noctorium's `local` playlists, `recent`, `likes` with their songs, and the `artist` part.
- **Liked songs:** the hearts are this window's list, not Noctorium's `likes` part, which has keys and no songs.
- **Settings, Services and sign-ins, Downloads, Profile, People, Stats:** this window's own.
- **Lyrics:** fetched here for the song Noctorium plays.
- **Not in this front end yet** (says so instead): mood radios, radio stations, the setup's first mix, Listen
  Together rooms.
- **Connect:** this window can still show up as a device of its own if Connect is on in its settings.
- **Visualiser:** no levels come over `/api/live` to this window yet.
- The Slint window (`--ui slint`) is not a front-end yet; only the default window is.

## Checked

- `cargo test`: the address rules, the page's connection, songs both ways, playback and messages read.
- Against a running engine (`noctorium web --here-only --port 7399`): the window showed the engine's queued song,
  connected again by itself after the engine restarted, and showed the engine's Home rows. `commands_reach_noctorium`
  and `noctorium_searches` (ignored by default) muted and unmuted it, and searched it, through the same connection.
