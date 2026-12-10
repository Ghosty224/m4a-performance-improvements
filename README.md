# ViceRadio

A ViceHook plugin for GTA VI in LarpCity that adds a radio station to the wheel and plays your own music on it.

- The station is a copy of a music-only wheel station, so the game opens real streams for it. ViceRadio writes your
  music over those streams after the game decodes them: it is heard through the game's engine, in context.
- The station is live: it keeps playing on real time whether anyone is tuned in or not.
- FLAC and MP3, any number of folders, scanned recursively, shuffled without repeats until every song has played.

## Install

Copy `viceradio.asi` and `viceradio.ttpf` (the station's logo) into `%LOCALAPPDATA%\CNF-Larp-Community\mods`, with a
`viceradio.ini` next to them:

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

C exports of `viceradio.asi`, found with `GetModuleHandleW` and `GetProcAddress`. Every function can be called at any
time from any thread; when the station is not there it returns 0 or does nothing. Audio is interleaved stereo signed
16-bit PCM at 48000 Hz.

```c
typedef struct {
    uint32_t station;       /* name hash of the station: joaat("viceradio") */
    uint32_t song;          /* number of the song, changes on every new song */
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
  seconds) jumps to the oldest frame kept.
- `viceradio_feed_begin` / `viceradio_feed_end` (client): while fed, the local library is idle and the station plays only
  what is fed; the skip keys do nothing.
- `viceradio_feed` (client): queues `frames` frames received from the host and returns the frames taken, 0 when not
  fed. Fed audio plays about 250 ms after it arrives; a gap in the feed plays as silence, then catches up.
- `viceradio_feed_song` (client): the song the host reported, shown from the next fed frame on.
- `viceradio_skip`: next song (1) or back (-1), as the keys do. Ignored while fed.

In a ViceTwice session the station is the host's: the host reads its audio and state and sends them; each client calls
`viceradio_feed_begin` once, then `viceradio_feed_song` and `viceradio_feed` as packets arrive, and
`viceradio_feed_end` when the session ends.
