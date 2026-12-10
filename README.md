# ViceRadio

A ViceHook plugin for GTA VI in LarpCity that adds a radio station to the wheel and plays your own music on it.

- It is a station of its own, added beside the game's: none is replaced. It has its name, logo, song titles and artists
  on the wheel.
- Nothing of the game's plays underneath: the station has no track, host, ad or news of the game's. ViceRadio puts one
  live track on it, played by the same kind of sound the game uses for the audio of its televisions and films, so it is
  heard through the game's engine, in context.
- The station is live: it keeps playing on real time whether anyone is tuned in or not.
- FLAC and MP3, any number of folders, scanned recursively, shuffled without repeats until every song has played.

## Install

It needs LarpCity with ViceHook (0.3.2 or later for the skip keys), on the Xbox Series build 1.0.2.1.

Copy `viceradio.asi` and `viceradio.ttpf` (the station's logo) from the release's zip into
`%LOCALAPPDATA%\CNF-Larp-Community\mods`, with a `viceradio.ini` next to them:

```ini
folder = F:\Music
folder = D:\More music
next = PageDown
back = PageUp
```

- `folder`: repeatable. With none, your Windows Music folder is played.
- `next`, `back`: skip keys, working only while you are tuned to the station. `back` restarts the song when more than
  5 seconds in, else goes to the previous song. Key names: PageUp, PageDown, Home, End, Insert, Delete, F5 to F10.

## Build

```
cargo build --release --locked
```

The plugin is `target\release\viceradio.dll`, installed as `viceradio.asi`.

The logo is `assets\viceradio.ttpf`, a texture pool in the game's own format that the game loads itself. To change it,
edit `assets\logo.svg`, export it as a 256x256 `assets\logo.png`, and run:

```
python tools\logo_pool.py radio_viceradio assets\logo.png assets\viceradio.ttpf
```

Without the file the station works, with no logo on the wheel.

## ViceTwice interface

C exports of `viceradio.asi`, found with `GetModuleHandleW(L"viceradio.asi")` and `GetProcAddress`. Every function can be
called at any time from any thread; when the station is not there it returns 0 or does nothing. Audio is interleaved
stereo signed 16-bit PCM at 48000 Hz (about 1.5 Mbit/s uncompressed: how to compress it for the network is up to the
caller).

ViceHook reloads every plugin at once and in no fixed order. Look the functions up when you first need them, keep
trying while the module is missing, drop them when you unload, and never call them from a thread that outlives a reload.

The station is global, like any other in the game: it plays on its own clock whether or not anyone is tuned in, and
every car or speaker set to it plays the same moment. So the host can read and send it all the time, even with its own
radio off, and each guest hears it from whatever is tuned to it in their game.

```c
typedef struct {
    uint32_t station;       /* name hash of the station: joaat("viceradio") */
    uint32_t song;          /* counts the songs played, changes on every new song */
    uint32_t position_ms;   /* live position in the song */
    uint32_t duration_ms;   /* song length, 0 when unknown */
    uint32_t source;        /* 0: the local library, 1: fed by viceradio_feed */
    char title[128];        /* UTF-8, zero-terminated */
    char artist[128];       /* UTF-8, zero-terminated, may be empty */
} ViceRadioState;

uint32_t viceradio_version(void);
int32_t  viceradio_state(ViceRadioState *out);
uint32_t viceradio_read(int16_t *out, uint32_t frames, uint64_t *cursor);
void     viceradio_feed_begin(void);
void     viceradio_feed_end(void);
uint32_t viceradio_feed(const int16_t *pcm, uint32_t frames);
void     viceradio_feed_song(const ViceRadioState *state);
void     viceradio_skip(int32_t direction);
```

- `viceradio_version`: the interface version, now 1. It changes whenever anything here changes.
- `viceradio_state`: fills `out` with the song playing now and returns 1, or returns 0 when nothing plays yet.
- `viceradio_read` (host): copies up to `frames` frames of the station's live audio from `*cursor` on, moves the cursor
  and returns the frames copied. It never reads past the live point, so calling it regularly streams in real time. Start
  with `*cursor = 0`: the first read begins 200 ms before live. A cursor that fell out of the kept audio (about 8
  seconds) jumps there too.
- `viceradio_feed_begin` / `viceradio_feed_end` (guest): while fed, the local library is idle and the station plays only
  what is fed; the skip keys do nothing. Both take effect at once and calling one twice is harmless. Call
  `viceradio_feed_end` when the link drops or your plugin unloads, else the station stays silent.
- `viceradio_feed` (guest): queues `frames` frames received from the host and returns the frames taken: all of them, or
  0 when not fed or when more than 8 seconds are already waiting. Fed audio plays about 250 ms after it arrives; a gap
  in the feed plays as silence, then the 250 ms build up again.
- `viceradio_feed_song` (guest): the state the host reported, for the audio fed after it. `song`, `title`, `artist`,
  `duration_ms` and `position_ms` are used, so a guest who joins mid-song has the right position.
- `viceradio_skip`: next song (1) or back (-1), as the keys do. Ignored while fed.

### A session

The station is the host's for everyone. The guest needs ViceRadio installed, but no music.

- Host, every 20 ms or so, whatever the host is listening to: `viceradio_read` with one cursor and send the audio. Send
  `viceradio_state` when `song` changes, and to each guest who joins.
- Guest: `viceradio_feed_begin` when the session starts, `viceradio_feed_song` for each state and `viceradio_feed` for
  each piece of audio as they arrive, in order, `viceradio_feed_end` when it ends.
- Which car is tuned to the station needs nothing from here: its hash, `joaat("viceradio")`, is the same on every PC and
  works with the game's own radio natives. Do not force a track or a time on it as with the game's stations: it has
  one endless track, and the feed already keeps everyone in step.

## License

AGPL-3.0-only ([LICENSE](LICENSE)).
