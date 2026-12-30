# Terminal sound: the plan

Written 2026-12-30, decided the same day (see [Decided](#decided)), and built the same day on
`feat/term-sound` (see [As built](#as-built)). Listening by hand is still to do.

## What the video shows

A 28-second recording of a terminal program drawing ASCII-art scenes (a tree, a jellyfish, a
rotating monolith) in a Game Boy palette, with a scrolling log under them. Its soundtrack,
read from a spectrogram of the video:

| When | Sound |
|---|---|
| 0.0 s | A low thump as the window opens. |
| 0.2 s | A short square-wave beep, about 980 Hz: the program starting. |
| 0.6 to 1.5 s | About 25 ticks at an even 26 a second, one per character of the command being typed: a click with a short pitched tail falling from about 800 Hz. |
| from 1.7 s | Higher blips, about 2.5 kHz with a downward chirp, one per log line that appears. |
| from 2.2 s | Music: a soft synthesised pad holding chords that change every second or two, and short melodic notes over it, in the manner of a chiptune. It swells and fades with what is on screen. |
| 10 s, 17.5 s, 21.5 s, 26.5 s | A noise sweep, a whoosh, at each change of scene. |
| the end | The music fades out. |

The sound follows what appears on the screen: characters tick, lines blip, a new screen
whooshes, and the music runs underneath.

## What it is in Ony

In terminal tabs (the local shell, SSH, external tools), two settings, both off by default:

- **Sound effects**, played as the terminal shows things:
  - a **tick** for each character printed, slightly varied in pitch, quieter for spaces;
  - a **blip** for each new line;
  - a **chime** for the terminal bell;
  - a **start** sound when a session starts, and an **end** sound when it ends.
- **Background music**, generated in Ony while a terminal tab is on screen: a pad and a melody
  in a chosen mood. **New seed** makes a new piece. The music grows busier while output pours in,
  and calmer when the terminal is quiet.

Nothing is downloaded and no service is asked: every sound is synthesised by Ony as it plays.
So there are no sound files to license, and nothing leaves the computer.

## How Ony sees the characters

Alacritty's engine reads the pseudo-terminal on a thread of its own and writes into the
screen, so Ony never sees the bytes today. `EventLoop` accepts any type that implements
`EventedPty` (checked in alacritty_terminal 0.26.0), so `ony-term` can wrap the pseudo-terminal
in one of its own whose reader hands each block of bytes on unchanged and also gives a copy to
a counter:

- The counter runs `vte`'s parser (already in the build, through alacritty_terminal) over the
  copy and counts:
  - characters printed;
  - line feeds;
  - clears of the screen (`CSI 2 J`, `ESC c`);
  - switches to and from the alternate screen (`CSI ? 1049 h` and `l`);
  - bells.

  Colours, cursor moves and other escape sequences make no sound.
- Counts go into atomic integers. The view takes them once a frame and turns them into sounds,
  so the reading thread never waits.
- **Many characters at once** (`cat` of a large file) do not become thousands of ticks: at
  most 24 ticks a second are played, spread evenly over the frame, as in the video. More
  than that is a flood, which ticks 8 times a second until it stops (see As built: No rush).

## The sound engine: a new crate, `ony-sound`

- **Output through `cpal`** (Apache-2.0): CoreAudio on macOS, WASAPI on Windows, ALSA on Linux,
  which PipeWire and PulseAudio both serve. One output stream for the whole app, opened only
  once a sound setting is on, and closed when both are off.
- **The synthesiser is Ony's own:** oscillators (square, triangle, sine), noise, envelopes and
  a simple filter, enough for the sounds above. No sample files, no other audio library.
- **The audio thread never waits:** no locks and no allocation in the output callback.
  Requests reach it through a fixed-size queue (`rtrb`, MIT or Apache-2.0, or one written in
  Ony), and voices come from a fixed pool, so a flood of requests is dropped rather than
  queued.
- **Styles:** *Soft*, *Chip* (square waves, as in the video) and *Typewriter*. Each style is a
  set of parameters for the same synthesiser.

## The music generator

- A piece comes from a **seed** and a **mood** (*Calm*, *Focus*, *Night*). The seed picks the
  key, the tempo, the chord progression and the melody's shape. The same seed and mood always
  give the same piece, so one you like can be kept.
- **Layers:**
  - a pad on the chords;
  - a slow bass;
  - an arpeggio or melody from the chord's notes, in a pentatonic scale so that nothing
    clashes.
- **It follows the terminal:**
  - The rate of output over the last few seconds sets how busy the arpeggio is and how open
    the filter.
  - With nothing printed for half a minute, the music thins to the pad.
- **New seed** in Settings makes a new seed, shown beside it, and the music playing changes to
  it at once. **Play** and **Stop** there let the music be heard with no terminal on screen.
  The seed is kept in the preferences.

## Settings and controls

Under a new **Settings › Terminal › Sound** page:

| Setting | Default |
|---|---|
| Sound effects | off |
| Style | Chip |
| Effects volume | 50% |
| Background music | off |
| Mood | Calm |
| Seed, shown, with **New seed** and **Play**/**Stop** | 1 |
| Music volume | 30% |
| Play only while Ony is the active app | on |

- **Mute**, in the View menu and on a rebindable shortcut, silences both at once without
  changing the settings.
- **Effects come only from the terminal on screen**, in the active window: background tabs,
  hidden panes and other windows are silent. They follow only what programs print: the keys
  typed make no sound, and neither does their echo (see As built).
- **The music plays while a terminal tab is on screen** in the active window, and fades out
  over a second or two when another kind of tab, or no tab, is shown; it comes back where it
  left off.
- **Silence:** a locked window, a window being closed, and RDP and VNC tabs (which have their
  own sound) make no sound.
- Every string goes through `t("Ony.Sound.…")`, in `resources/en.lproj/Ony.strings` only.

## Per connection: `OnyTermSound`

A connection or a folder can turn sound off for itself, for example a folder of production
servers.

| Attribute | Meaning | Default |
|---|---|---|
| `OnyTermSound` | `off`: this connection's terminal tabs make no effects and play no music. Empty or anything else: they follow Settings. | empty |
| `InheritOnyTermSound` | Take the value from the folder | `false`, as for every `Inherit…` flag |

- The editor shows it on the terminal connections' page as one checkbox, *Silent*, with its
  Inherit flag, for SSH, the local shell and external tools.
- With the setting off for a connection on screen, Ony is silent there; the music fades out as
  it does when a terminal leaves the screen.
- Sound is never turned on by the file: `OnyTermSound` can only silence. A file from someone
  else cannot make a computer whose Settings say off start making sound.

## Backwards compatibility

- The settings are preferences of this computer, so older releases ignore the new keys, and
  this release reads older preferences as sound off.
- `OnyTermSound` is an `Ony*` attribute: an older release keeps it as text and saves it back
  unchanged, as it keeps every attribute it does not know. The file stays `ony: 1`. Step 4
  tests this against v0.1.4-beta's code, and `ONY_FORMAT.md` documents the attribute.

## Security and resources

- No network, no files written, no microphone. Output only, which needs no permission on any
  of the three systems.
- What is printed is counted, never kept: the counter sees the bytes and keeps four numbers.
- Turned off, there is no audio stream and no counting cost beyond one check per read.
- CPU: the synthesiser's work per second is fixed, whatever the output, because of the tick
  limit and the voice pool. Measured in step 4 with `yes` running in two panes.

## Testing

- **Unit (`ony-sound`):**
  - each sound rendered into a buffer, deterministic for a fixed seed, never above full scale;
  - the tick limit and the slower ticks of a flood;
  - the voice pool under a flood;
  - the music: the same seed and mood give the same notes, every note is in the key, and
    activity changes the density.
- **Unit (`ony-term`):**
  - the counter on printed text, coloured text (colours not counted), line feeds, clears,
    the alternate screen, bells, and sequences split across two reads;
  - the wrapped pseudo-terminal passes every byte through unchanged, checked against the
    unwrapped one.
- **GPUI tests** with a test sink in place of the audio device, and a local shell running
  `cat`:
  - typed text that comes back makes no sound (see As built);
  - a new line the program prints makes a blip;
  - a background tab and a locked window make nothing;
  - a key press makes no sound until its character appears;
  - Mute, the settings and `OnyTermSound: off` (set on a folder and inherited) turn it all off;
  - the music stops when a non-terminal tab is shown, and goes on when the terminal comes back.
- **Break and restore:** each new test is shown failing with the change undone.
- **By hand, on each system:** listening, with headphones and speakers: the styles, the music
  over a long `ssh` session, `vim` and `htop`, and Bluetooth output, whose delay is worth
  hearing.

## In order

Each step is a branch of its own, and leaves Ony working.

1. **`deps/cpal`:** `cpal` pinned exactly, with the licence check of every crate it brings
   (none may be GPL-3 or LGPL-3), and ALSA's development package in
   `scripts/install-deps.sh` and `build/deps.env` for Linux. Nothing changes on screen.
2. **`feat/sound-engine`:** `ony-sound`: the synthesiser, the effects, the voice pool, the
   output, and the test sink. Nothing changes on screen.
3. **`feat/term-output-counter`:** the wrapped pseudo-terminal and the counter in `ony-term`,
   with the pass-through check. Nothing changes on screen.
4. **`feat/term-sound`:** effects in terminal tabs, the Sound page's effect settings, Mute,
   `OnyTermSound` in `ony-core`, the editor and `ONY_FORMAT.md` with the test against
   v0.1.4-beta, and the CPU measure.
5. **`feat/term-music`:** the generator, its settings and New seed.
6. **`docs/term-sound`:** README (the terminal chapter), `ONY_DEVPLAN.md`, the strings.

## Decided

On 2026-12-30:

1. **The default style is *Chip*,** square waves, as in the video.
2. **Only what appears on screen makes a sound.** A key press has no sound of its own.
3. **A connection or folder can be silent,** through `OnyTermSound`, which can only turn sound
   off.
4. **The music plays only while a terminal tab is on screen.**
5. **The moods are *Calm*, *Focus* and *Night*.**

## As built

What differs from the plan above, and why:

- **One branch, `feat/term-sound`,** holds all six steps, as separate commits when it is
  committed.
- **No `rtrb`:** `crossbeam-queue`'s `ArrayQueue`, already in the build, is the queue to the
  audio thread.
- **`ony-term` names `polling` =3.12.0,** the version alacritty_terminal is built with, because
  the pseudo-terminal trait the counter implements uses its types. Nothing new is downloaded.
- **The editor's control is a menu,** *From Settings* or *Silent*, like *Keep the desktop
  awake*, rather than a checkbox: it shows inheritance the same way.
- **The music is composed on the audio thread,** an eighth note at a time, in fixed-size state
  made when the engine starts, so it never allocates there. Its fade is a straight line of
  1.5 seconds.
- **The start sound** waits for the first frame that is heard, within two seconds of the tab
  opening, because a window is drawn once before it comes to the front.
- **The cost,** measured in a release build on this Mac: a second of sound with all 32 voices
  and the rush (since removed) took 33 ms, 3.3% of one core. Typing uses a few voices.
- **Tests:** `ony-sound` (synth, effects, pacer, engine, composer), `ony-term` (the counter,
  and real programs in a pseudo-terminal), `ony-core` (`OnyTermSound` and its inheritance) and
  GPUI tests (a key alone is silent, a window behind is silent, a silent connection, mute, the
  music following the tab shown). Every one was shown to fail with the code broken.
  `ONY_SOUND_SAMPLES=<folder> cargo test -p ony-sound -- --ignored write_samples` writes WAV
  files of each style and mood.
- **Settings plays the music.** Generate was not clear about what it made, and there was no way
  to hear a piece without a terminal on screen. Settings shows the seed, with **New seed** and
  **Play**/**Stop**; Play keeps the music a little busy, as for a terminal showing some text,
  and stops when Settings closes or music is turned off. A new piece starts at the next eighth
  note rather than the next bar, so that New seed is heard at once.
- **The Chip tick and blip follow the video,** measured there: the tick 935 Hz falling to
  690 Hz over 21 ms with a faint tail, the blip for each new line a pure 2569 Hz tone falling to
  2411 Hz. Both fall evenly in decibels. Ticks are held to 24 a second and blips to 10, the
  video's pace.
- **Typing is silent, echo included.** Asked after trying it: the echo of a key ticked, which
  sounded like a keyboard click. The terminal view tells the counter what was typed before
  sending it; printed characters that are those keys, in order, and the new line of Return are
  not counted. An editing key (arrows, Tab, Backspace, Control keys) makes what it draws again
  on the line silent up to the next new line. Anything else printed is counted and ends the
  wait, and nothing is waited for longer than a second.
- **No whoosh.** Asked after trying it: clearing the screen, and a program such as `vim`
  taking it, make no sound. The whoosh, and the wait for the music's beat that went with it,
  are gone. The terminal still counts clears and the alternate screen; nothing plays them.
- **No rush.** Asked after listening: the noise played for a flood of output sounded like a
  whoosh and drowned the ticks. A flood, more than 24 ticks a second can follow, now ticks 8
  times a second, in every style, until a quarter of a second after it stops. Output is a flood
  only once it has been more than the ticks can follow for a quarter of a second, so a burst,
  such as a line's `[ ok ]` printed at once, ticks as usual.
- **The README's video** (`docs/media/terminal-sound.mp4`) is the app itself, recorded by the
  `screenshot` build: `ONY_SCREENSHOT_RECORD` writes the frames, and `ONY_SCREENSHOT_SOUND` the
  sound, from the orders the window sent, played again by `ony_sound::render`. It ran in a test
  profile (`ONY_TEST_PROFILE`) with sound on and a plain bash prompt; the script's
  `pref:terminalMusic=true` turns the Focus music on half way, and ffmpeg put the two together.
