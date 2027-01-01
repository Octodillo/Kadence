# Kadence user guide

Kadence is a digital audio workstation for KDE Plasma. This guide walks
through making a song: setting up audio, recording, arranging, editing
MIDI, mixing and exporting. It describes Kadence 0.1.

## Getting started

### Audio

Kadence plays and records through PipeWire's JACK interface, which every
Plasma desktop has, or through JACK itself. Open **Configure Kadence…**
(Ctrl+Shift+,) and pick **Audio**:

- **Device**: the output Kadence plays through. *JACK / PipeWire output* is
  the usual choice.
- **Sample rate** and **Buffer size**: a smaller buffer lowers the latency
  (shown next to it) but needs a faster computer. 128 or 256 frames is a
  good start; lower it if you play instruments live.

If there is no audio server, Kadence still runs and shows a notice; it
plays silently until you choose a working device. Kadence looks for the
server's socket before connecting, in the usual places for PipeWire and
JACK. If your server listens somewhere else, start Kadence with
`KADENCE_AUDIO=server` to connect anyway. Kadence then cannot tell when a
server that went away comes back: apply the audio settings to reconnect.

Kadence plays on your default output device and moves with it when you
change the default, for example by plugging in headphones. An output you
have rewired yourself in a patchbay stays where you put it.

### MIDI

Plug in a MIDI keyboard or controller before or after starting Kadence. The
**MIDI** settings page lists the devices PipeWire sees and which of them
new tracks listen to. Each track can also listen to just one device or
channel (see [Recording](#recording)).

### Plugins

Kadence looks for CLAP, VST3 and LV2 plugins in these folders and the
folders inside them, in this order:

| Format | Folders |
|---|---|
| CLAP | the folders in `$CLAP_PATH`, `~/.clap`, then `clap` in each system folder |
| VST3 | the folders in `$VST3_PATH`, `~/.vst3`, then `vst3` in each system folder |
| LV2 | `~/.lv2`, then `lv2` in each system folder |

The system folders are `/usr/local/lib`, `/usr/local/lib64`, `/usr/lib`,
`/usr/lib64` and, on Debian and Ubuntu, `/usr/lib/x86_64-linux-gnu` (or the
one named after your computer's architecture). So CLAP plugins from your
distribution are found in `/usr/lib/clap` or `/usr/lib64/clap`, for example.

`CLAP_PATH`, `VST3_PATH` and `LV2_PATH` are optional environment variables
that each hold a list of folders separated by colons. The folders in
`CLAP_PATH` and `VST3_PATH` are searched before the others; `LV2_PATH`, if
set, replaces the LV2 folders above.

The plugin section of the **Audio** settings page lists the ones of these
folders that exist on your system, along with those in your home folder,
and shows what was found. **Add Folder…** adds
another folder, which is searched after these for all three formats, and
**Rescan** looks again. Each plugin
runs in a process of its own, so a plugin that crashes is switched off and
reported instead of closing Kadence.

Plugins load in the background, a few at a time, so a project with large
instruments opens at once and you can work while they arrive. Until its
plugin is ready a device is bypassed, and its heading among the rows under
its track says that it is loading.

That process asks for real-time priority, directly or through RealtimeKit
(`rtkit`) or the desktop portal, so the plugin's audio keeps up while the
computer is busy. A plugin that did not get it still plays, but its sound
may drop out under load, and its heading says so. If no plugin gets
it, Kadence also says so once. Most Plasma desktops run RealtimeKit; check
that the `rtkit` package is installed and its service running.
RealtimeKit grants a limited number of programs, so with many plugins some
may go without: allowing your user real-time priority (on many
distributions, by joining the `realtime` or `audio` group) lifts the
limit.

In the Flatpak, install plugins from Flathub (their IDs start with
`org.freedesktop.LinuxAudio.Plugins.`) or put them in `~/.clap`, `~/.vst3`
or `~/.lv2`, which the Flatpak may read; if you had to create the folder,
restart Kadence so it can see it. The Flathub plugins are found in
`/app/extensions/Plugins/clap`, `/app/extensions/Plugins/vst3` and
`/app/extensions/Plugins/lv2`. The system folders above are then the
Flatpak runtime's, not your system's, so plugins installed with your
distribution's packages are not found.

## Projects

A project is a folder that holds the project file (`Song.kadence`) and the
audio it uses, so it can be copied or backed up as one. **New Project**
(Ctrl+N), **Open Project…** (Ctrl+O), **Open Project Folder…**, **Save**
(Ctrl+S) and **Save As…** (Ctrl+Shift+S) are in the main menu, with
**Open Recent**.

- Saving keeps the ten versions before it in the project's `backups`
  folder. Saving again without a change adds nothing to it.
- A project from Kadence 0.1 had its notes in MIDI clips. Opening it puts
  the notes that were heard onto their instrument tracks; the clips and
  their names are gone. The first save keeps the old file as
  `backups/NAME-before-v5.kadence`, which is never cleared away. If you
  recovered unsaved work of such a project, that is kept too, as
  `backups/NAME-before-v5-recovered.kadence`.
- **Save As…** makes a new project folder and copies the project's audio
  into it. Choosing the open project's own file there just saves it.
- Don't move or rename a project's folder while the project is open:
  Kadence then can't save into it, and says so. Move it back, save, and
  close the project first.
- While a project has unsaved changes, Kadence keeps a recovery copy (you
  can turn this off in **General** settings). After a crash, Kadence offers
  to **Recover** it the next time you open the project.
- Audio recorded before a project's first save is kept with its recovery
  copy and moves into the project folder when you save. Discarding the
  recovery copy deletes those recordings with it. If Kadence crashes when
  there is no recovery copy, the next start moves the recordings to a
  folder of their own in `recordings` in Kadence's data folder (usually
  `~/.local/share/kadence`).
- If audio files were moved, **Find Missing Audio Files…** relinks them,
  for clips and samplers alike. **Collect Audio Files** copies the audio
  clips and samplers play from outside the project folder into it. Only
  files that open as audio are copied.

Every edit can be undone with Ctrl+Z and redone with Ctrl+Shift+Z.

## The three pages

Kadence has three pages, switched from the sidebar on the left:

- **Arrange** (Ctrl+1): tracks and clips on a timeline.
- **Mix** (Ctrl+2): every channel strip side by side, with its meter. You
  never need it: the Arrange page has all of each track's controls (see
  [Controls and automation in the Arrange page](#controls-and-automation-in-the-arrange-page)).
  It is there for an overview of the whole mix.
- **Edit** (Ctrl+3): the piano roll, with the notes of all instruments
  along the whole song.

**Play**/**Stop** (Space) and **Record** (R) are on every page's toolbar,
and **Loop** (Ctrl+L) on the Arrange page's. **Loop** repeats what is
selected on the page you are on: the selected clips, or on the Edit page
the time range, or else four bars from the playhead. Under the Arrange page's
toolbar, the transport bar shows the position in bars and beats, the tempo
and time signature, and the metronome.

The sidebar's **Transport** entry has the rest, and each works from every
page:

| | Key | |
| --- | --- | --- |
| **Go to Start** | Home | |
| **Go to End** | End | The end of the last clip or note. |
| **Previous Bar** | , | Back to the start of the bar, then a bar at a time. |
| **Next Bar** | . | |
| **Stop All Sound** | Shift+Space | **Stop** lets reverb and delay tails ring out; this cuts them off. |
| **Metronome** | C | |
| **Follow Playhead** | Shift+F | Whether the timeline scrolls along while playing. |

**Stop** puts the playhead back where playback started, so the next take
starts from the same place; if you moved the playhead while playing, it
returns to where you put it. To have it stay where it stopped instead, turn
off **Return to where playback started when it stops** in **General**
settings.

A key that a focused control uses itself goes to the control: typing in a
text field never starts playback or mutes a track.

## Tracks

**Add Track** offers three kinds:

- **Audio Track** (Ctrl+T) for recorded or imported audio.
- **Instrument Track** (Ctrl+Shift+T) for MIDI. It starts with Kadence's
  synth; click the instrument button on the track's **Instrument** row
  (the arrow on its header opens the rows) or on its channel strip to
  choose the choir, the sampler or a plugin instrument instead.
  The choir sings every note with several voices, on its lyric or else on
  a vowel: **Section**
  chooses sopranos, altos, tenors or basses (**Auto** goes by the pitch of
  each note), **Singers** how many sing each note, and **Spread** how far
  apart they are in pitch and timing and how much each voice wanders in
  pitch and strength while it holds a note (at none, every voice is
  perfectly still). A sung note starts soft and dark and comes into full
  voice over about half a second, however short the **Attack**, so
  very short notes are softer than long ones. It has no recorded voices in it, so
  it sounds like a choir heard through a synthesizer. The sampler
  is silent until it has a sample: give it one in the **Sample** row under
  its track (see
  [Controls and automation](#controls-and-automation-in-the-arrange-page)),
  which can also hold several samples to switch between. **Show Instrument
  Settings** in the instrument button's menu on the Mix page takes you to
  those rows.
  It plays the file (WAV, FLAC, Ogg Vorbis, MP3 or AIFF) over every key,
  at its recorded pitch on middle C. The file is copied into the project
  like imported audio, and **Undo** brings back the sample before. Files
  up to ten minutes long can be loaded. In a project that has not been
  saved yet the file stays where it is until **Collect Audio Files** copies
  it in. If it goes missing, its **Sample** row says so, and **Find Missing
  Audio Files…** finds it like a clip's file.
- **Bus**, to group tracks or share an effect such as reverb.

Right-click a track header to rename, move, delete or show its automation.
On a touch screen, hold a finger on it; from the keyboard, press Menu or
Shift+F10 on a focused header or timeline. The page menu also has **Rename
Track…** (F2), **Move Track Up** and **Down** (Alt+Up, Alt+Down) and **Delete
Track** for the selected track.
On the Arrange page, Up and Down select the track above or below, and
**Mute Track** (M), **Solo Track** (S) and **Arm Track for Recording**
(Shift+R) switch the selected track; they are in the track's menu too.
A soloed track plays even while it is muted, and is muted again when its
solo ends. That goes for the track's own mute only: through a muted bus it
stays silent.

A track header has a **mute** button and a **solo** button. While any
track is soloed, the tracks that are not are silent, and none of their own
mute buttons change. Solo overrides mute: a muted track plays while it is
soloed, and is muted again when the solo ends.

## Recording

1. **Arm** the track (the record button on its header, or Shift+R for the
   selected track).
2. Choose what it records with the small arrow beside the record button:
   the audio input on an audio track, or the MIDI input on an instrument
   track (*all inputs*, one device, or one channel of a device). The arrow
   is highlighted while something other than the default is chosen. An armed instrument track plays what you play,
   even while stopped.
3. Turn on the **Metronome** if you want a click. Its settings set the
   count-in and the volume.
4. Press **Record** (R). Press it again, or **Stop**, to finish. The
   playhead returns to where the take started, ready for another.

What you play on an instrument track is added to its notes, beside those
already there. A recorded take can be undone like any edit.

Closing Kadence, or starting or opening another project, while recording
ends the take and keeps it, so you are asked whether to save it like any
other change. **Save As…** (and the first save of a new project) ends the
take too; **Save** in a saved project lets it run on.

## Arranging

- **Import Audio…** (Ctrl+I) adds audio files at the playhead, or drop
  files from Dolphin onto the timeline. WAV, FLAC, AIFF, MP3 and Ogg Vorbis
  are read.
- An instrument track has no clips: its notes run along the whole song,
  and its row shows a small picture of them. Double-click the row to see
  that place on the **Edit** page.
- Drag an audio clip to move it, drag its edges to trim it. Edits snap to
  the grid.
- Hold Ctrl while dragging a clip to drag a copy of it instead, with
  copies of the other selected clips, to another place or another audio
  track. Escape takes the copies back.
- Right-click a clip for **Split at Playhead** (Ctrl+E), **Duplicate**
  (Ctrl+D), **Delete**, the fade shape, **Remove Fades** and **Reset Clip
  Gain**. A right-click beside the clips deselects them and opens the
  timeline's menu instead: **Paste**, **Delete** and the other commands
  for a selected stretch of time, adding a track and importing audio.
- Drag the small handles at an audio clip's top corners to fade it in and
  out, and the one at the top centre up or down to change its gain.
- Click in the ruler to move the playhead. Shift-drag in the ruler to set
  the loop range.
- Zoom with Ctrl+plus and Ctrl+minus, or **Zoom to Fit** (Ctrl+0).

### Time ranges

Drag in the ruler to select a **time range**: a stretch of the song on
every track at once, shown as a band down the page. It snaps to the grid.
A click in the ruler or on the tracks ends it, and so does **Select All**;
Escape while dragging brings back what was selected before.

- **Delete** empties the range: notes that start in it and automation
  points in it go, and audio clips are cut at its edges, so the part of a
  clip before the range and the part after it stay where they are.
- **Delete Time** (Ctrl+Shift+Del) empties the range and closes the gap:
  everything after it moves earlier by the length of the range.
- **Insert Time** (Ctrl+Shift+Ins) opens a gap as long as the range at its
  start: everything from there on moves later, and a clip that lies across
  the start is cut there. The range stays, now over the empty stretch.
- A note belongs where it starts: one that starts before the range and
  sounds into it stays whole, at its length.
- Automation plays before and after the range what it played: where its
  line crosses an edge of the range, it gets a point on that edge. A bent
  line that is cut there keeps its look as closely as one bend can. A lane
  whose points were all in the range keeps its value on the edges.
- The loop and the playhead stay where they are when time is inserted or
  deleted.
- A box of a linked region cannot be cut. Delete leaves a box alone that
  lies only partly in the range. Delete Time and Insert Time change nothing
  when a box lies across an edge they would cut at, and Kadence names the
  region.
- **Loop** (Ctrl+L) repeats the range, and **Select Loop Range**
  (Ctrl+Shift+L) makes the looped stretch the time range.

Each of these is one step for Undo. Cut, Copy, Paste and Duplicate do not
take a time range on this page yet.

### Cut, copy and paste

**Cut** (Ctrl+X), **Copy** (Ctrl+C) and **Paste** (Ctrl+V) are in the
page's menu and in the right-click menus of the Arrange and Edit pages.
They take what is selected on the page in front: clips on the Arrange page,
notes on the Edit page, and on either page the selected automation points
before anything else.

- On the Edit page, Paste puts things at the **mouse pointer's** time,
  snapped to the grid, when the pointer is over the piano roll (not its
  keyboard). Notes keep their pitches, and the playhead stays. From the
  right-click menu it is where you clicked.
- **Paste at Pointer Pitch** (Ctrl+Shift+V) also moves the pitches: the
  lowest of the earliest notes lands on the pointer's row and the others
  keep their intervals to it, stopping at the ends of the keyboard.
- At the pointer, a note already there with the same pitch, start and
  length is not pasted over, so pasting twice in one place stacks nothing.
  Such a note takes the lyric of the pasted one in place of its own, if
  the pasted one has a lyric: copy one voice's notes and paste them onto
  the same notes of another to give it the words.
- Otherwise, Paste puts things at the **playhead**, the earliest of them
  right on it, and moves the playhead to their end, so pasting again
  carries on from there. While the song plays, the playhead is left alone.
- Clips go to the selected track and, when they came from several tracks,
  to the tracks below it in the same order. They need audio tracks there.
- Notes of one instrument go to the current instrument, whichever they
  came from. Notes of several instruments go back each to its own; an
  instrument that was faded or hidden shows again. In another project
  each goes to an instrument of the same name. If one of the instruments
  is gone, nothing is pasted, and Kadence names it.
- A copied **time range** keeps its length, with the room before its
  first note and after its last. Pasted, it is the selected time range
  again, so Ctrl+V several times lays the stretch end to end. The notes
  that already started there are not part of it.
- Automation points go to the lane you last clicked or selected a point
  in, and replace what the stretch they cover held. On a control of another
  kind they keep their heights, not their values. A value that the
  lane's control does not take (a level above the fader's top, a value
  between the steps of a stepped control) goes to the nearest it does,
  when pasted and when repeated with Duplicate.
- Notes do not paste into the Arrange page, nor clips into the Edit page:
  Kadence says so and changes nothing.
- A copy can be pasted into another Kadence window. Copying something
  else in another program empties it.
- A pasted audio clip plays the same file as the clip it was copied from.
  The recordings of a project that was never saved go away when it is
  saved (the saved project has them then) or closed without saving. So a
  clip copied from such a project and pasted into another project or
  window brings a copy of its file along. If the project it was copied
  from was closed without saving first, or saved by another window,
  nothing is pasted, and Kadence says that the file is gone.

### Tempo and time signature

Scroll or drag the tempo in the transport bar to change it, or **Tap** along
to a beat. The time signature is set next to it.

## Editing notes

The **Edit** page shows the notes of every instrument along the whole
song, one over the other, each in its track's colour. Edit and Arrange stay
at the same place in the song, each with its own zoom.

A note that has a **lyric** shows it: its spelling, then what the choir
sings of it between slashes, as in "Glo /glɔ/". The words are inside the
note where it is long enough, and beside a short note on a free row under
or over it; notes that start together with the same words show them once.
Faded instruments show theirs fainter. Zoomed far out, words that have no
room are left out. The **Lyrics** button in the toolbar puts them away.
On a track that plays the Choir, a star before the slashes, as in
"Glo \*/glɔq/", marks a lyric the Choir cannot sing whole: a letter it
does not know, or more sounds than one syllable holds. It leaves those
out and sings the rest. Beside a note, such words are in the colour of errors as well (red in Breeze).

To write lyrics, select the note the words begin at and press **Enter**
(or choose **Edit Lyrics** from the notes' menu). Two fields open at the
note: the spelling, which is only shown, and what is sung, in the
International Phonetic Alphabet; **Tab** goes from one to the other.
Kadence does not work one out from the other. While you are in the
second field, the sounds the Choir can sing are laid out along the
bottom of the page, and the note you are at stays in view above them:
the vowels first, from those made at the front of the mouth through the
middle to the back, then the consonants. Click or tap one to put it
where the cursor is, so no special keyboard is needed. The last of the
vowels' buttons, "ː", is not a sound: after the second vowel of a
diphthong it makes that vowel the held one, and anywhere else it
changes nothing. **Space** keeps the
syllable and goes to the next note of that instrument, and a **hyphen**
does the same and marks that the word goes on: it is kept at the end of
the spelling ("Glo-"), so a syllable without a spelling has no such
mark. For a space or a hyphen inside the text, hold **Ctrl**. A note you
only pass over keeps its words; clearing both fields takes them away.
Words written while the song plays are sung when their note comes,
unless the Choir is already singing that note.
Notes that start together are one stop: the fields show the highest
note's words, and when you change them, what they then hold is written
on all of the stop's notes. (Left as they were shown, nothing is
written, so notes under the highest keep words of their own.)
**Backspace** in empty fields goes back a note (press it again for each
note: held down, it stops when the field is empty). **Enter** or
**Escape** ends, and so does a click anywhere else or going past the
last note; each of them keeps what the fields hold. A text longer than
a note can hold (256 bytes, which is 256 plain letters) is cut when it
is kept. Everything typed from beginning to end is one step for Undo.
The words show while you type them even when the Lyrics button has put
them away.

For a whole verse at once, select the notes (or a stretch of time in the
ruler) and choose **Lyrics from Text…** from the notes' menu. Type or
paste the text and press **Write on Notes** (or **Ctrl+Enter**): each
syllable goes on one note as its spelling, in the order of time, and
notes that start together share one. Words are parted by spaces and line
breaks, the syllables of a word by hyphens that you put in ("Glo-ri-a");
Kadence does not hyphenate, and text without spaces, as in Chinese or
Japanese, is one syllable until it is parted. Hyphens that came with
pasted text count too, also the soft ones that do not show. An underscore, alone or
between hyphens ("Glo-_-ri-a"), is a note that holds the syllable before
it and gets no spelling, also with a comma or full stop on it. A dash
or a mark that stands alone takes no note. Under the text the dialog counts the syllables and the notes for
them, and says what becomes of a difference: notes the text does not
reach stay as they are, and syllables past the last note are left out.
What is sung on a note (its IPA) is not changed. With notes of several
instruments selected, each instrument's notes get the text from its
beginning, and the count is of the instrument with the most notes. All
of it is one step for Undo, and the text stays in the dialog, so it can
be mended and written again. If the Lyrics button has put the words
away, they are written all the same; press it to see them.

The **Tracks** list at the left has a header for each instrument track and
each audio track, the same one as on the Arrange page: the arrow that
shows the track's rows (volume, pan, instrument, effects and sends), the
eye, record arm with its input, mute and solo. An audio track has no notes
and so no eye; clicking it selects it and leaves the current instrument,
which still takes the notes you add, as it is. Its automation is drawn on
the Arrange page. Buses are on the Arrange page only.
**Tracks** in the
toolbar puts the list away and brings it back, for more room on a small
screen. The button at the top of the list **collapses** it to a narrow
strip instead, which keeps each track's switches in reach: a button
with the start of the track's name (its tooltip has all of it) that
makes an instrument the current one or selects an audio track, then the
eye, record, mute and solo. With the
pointer on a note, the strip frames that note's instrument. The names, a
track's menu, its rows and the Master are the list's: the same button
opens it again. Kadence remembers which of the two you left. The list is
there in a project without an instrument too, for the Master's rows, and
going to a device's settings from the Mix page opens it.
In the list:

- Click a row to make its instrument the **current** one: it takes the
  notes you add and the takes you record, its notes are drawn on top, and
  its automation shows, a row under the notes for each automated control
  (all but those whose eye, on the control's own row, keeps them out). It
  is the selected track (or, with an audio track selected, the instrument
  that was current before), so
  selecting an instrument track on the Arrange page, or double-clicking its row there
  to go straight to that bar, does the same.
- The eye button **fades** an instrument's notes: they stay in sight,
  faint and behind the others, but clicks, selections and commands pass
  them by. Each click on the eye goes on to
  the next of shown, faded and **in focus** (below). Right-click a faded note and choose
  **Show Notes of …** to bring its instrument back.
- Right-click a row (or hold a finger on it) for **Hide Notes**, which
  takes the notes out of the picture, and **Focus**. While any instruments are in focus, the others
  show faded, without changing how they are set, and they come back as
  they were when the focus ends. The eye button shows the instrument's own
  state (open: shown, closed: faded, crossed: hidden) and a target while it
  is in focus; another instrument's focus never changes it.
- The current instrument is drawn in full for as long as it is the current
  one. Its eye button still works: the icon changes at once, and the notes
  fade when you move to another instrument. Fading and
  hiding change what you see and edit, never what plays: that is what mute
  is for.
- With the pointer on a note, the line under the list names its instrument.

Audio clips show behind the notes, so you can see where the song's audio
is while you write: each at its time, in its track's colour (grey when
muted) and, where it is wide enough, with its name and its file's. How
high a clip sits says nothing about pitch: the clips of the first track
that has any lie just above middle C, each further track's a little lower,
and after nine tracks they start over at the top. Here they are only
shown: they are edited on the Arrange page, and moving, duplicating or
deleting a stretch of time in this editor leaves them where they are.

How the instruments show is remembered with the project. It is not an
edit: it cannot be undone and does not ask to be saved.

Below the tracks is the **Master**, which every sound goes through.
Its arrow shows its rows: its volume and its effects, with the same
controls as a track's rows. It has no pan and no sends, and its rows scroll
when they would take more than half of the list. A row of the master can
arm automation for writing and remove it, as a track's can; the master's
automation plays but is not drawn anywhere yet. The master is listed here
only, with the list; the Mix
page has its strip in any project.

Everything below acts on the shown instruments, on several at once when
notes of several are selected:

- Double-click empty space to add a note to the current instrument;
  double-click a note to delete it. Keep the button down after the
  double-click to hear the new note (with **Preview Notes** on), and drag
  past its end before letting go to set its length.
- Escape while dragging takes the drag back.
- Drag in the ruler to select a **time range**: a stretch of the song with
  every note of the shown instruments that starts in it, whatever its key.
  Drag the range in the ruler to move those notes, **Duplicate** (Ctrl+D)
  to repeat them right after the range, as often as you like, and Delete to
  remove them. A range that is moved, repeated or pasted onto notes
  leaves those alone: they are not selected, stay when it moves on, and
  no command on the range touches them. A click in the ruler moves the
  playhead and ends the range; so do selecting notes another way, showing
  or hiding an instrument, and Undo. Escape while dragging a new range
  brings the earlier selection back. **Loop** (Ctrl+L) repeats the range,
  and **Select Loop Range** (Ctrl+Shift+L) selects the looped stretch.
- Click a note to select it (Shift adds to the selection), drag to move,
  drag an edge to resize. Hold Alt to move without snapping.
- **Cut**, **Copy** and **Paste** (Ctrl+X, Ctrl+C, Ctrl+V) work on the
  selected notes of the shown instruments or on a time range; see
  [Cut, copy and paste](#cut-copy-and-paste).
- Drag in empty space to select several notes; Ctrl+A selects them all.
- Drag in the velocity lane at the bottom to draw velocities: of the
  selected notes or, with none selected, of the current instrument's.
- **Reverse** mirrors the selected notes in time, all instruments
  together; **Legato** lengthens each note to the next one of its own
  instrument.
- **Quantize** (Q) moves note starts to the grid; **Quantize Starts and
  Ends** (Shift+Q) also snaps their ends; **Quantize 50%** moves them half
  way. **Humanize**, **Legato** and **Fix Overlaps** are in the same menu.
- Up and Down transpose by a semitone, Shift+Up and Shift+Down by an
  octave.
- **Mute Notes** (M) silences the selected notes without deleting them;
  they are drawn grey. The same key lets them play again.
- Drag with the middle mouse button to scroll in any direction. With Ctrl,
  the drag zooms about where it began: right zooms time in, up zooms the
  keys in.
- On a touch screen, a finger on the empty grid scrolls and two fingers
  zoom, along the line between them: side by side zooms time, one above the
  other the keys, diagonally both; a finger on a note moves it, and holding still opens the menu.
  From the keyboard, Menu or Shift+F10 opens it.
- **Flats** on the toolbar, also in the General settings, names the black
  keys as flats (B♭) instead of sharps (A♯).

## Mixing

You can mix entirely in the Arrange page, where each track unfolds into its
controls (see below). The **Mix** page shows the same controls as a mixing
desk, for an overview: a channel strip for every track, then the buses and
the master, with level meters.

- The fader sets the volume (double-click for 0 dB) and the knob the pan
  (double-click to centre).
- **Add Effect** adds a built-in effect (EQ, compressor, delay, reverb,
  utility) or a plugin. Click an effect to go to its rows under its track,
  where you set its parameters, bypass it or move it (see
  [Controls and automation](#controls-and-automation-in-the-arrange-page)):
  on the Edit page for an instrument track or the master, on the Arrange
  page for the others. A plugin's heading there also opens its own window
  and starts it again after a crash.
- **Add Send** sends the track to a bus. **Pre** sends before the fader
  instead of after it.
- The output button at the bottom chooses where the track goes: the master
  or a bus.
- Drag the right edge of a strip to make the strips wider or narrower, and
  the line under the effects and sends to give them more or less room.
  Double-click either to go back to the default size.
- The metronome has a strip of its own, with its level, on/off and the
  count-in.

### Controls and automation in the Arrange page

Every track carries its mixer controls with it. Click the arrow at the left
of a track header (or right-click it and choose **Show Controls**) to unfold
them under the track:

- **Volume** and **Pan**, each a row with its slider.
- **Instrument** (on instrument tracks), **Effects** and **Sends**. These
  are groups: click one to open it. Effects lists each effect, and an effect
  (or the instrument) opens to its parameters; Sends lists the level of each
  send. A plugin lists all its parameters once it has loaded; past the
  first 32 the rest fold under **More Parameters**.

Each control has a row in the timeline beside it. Click there to start
automating the control: the click adds the first point. (A plugin's
parameter that the plugin lets no host automate has its control only: a
click in its row does nothing.) Drag points to move
them, double-click one to delete it, and right-click a point to choose the
shape of the curve that leaves it. The **−** button on a row removes its
automation. A parameter that takes only some values (a switch, a list, a
whole number) keeps each point's value until the next point, then jumps.

While a plugin is not loaded (it is missing, or the audio engine is not
running), Kadence does not know the ranges of its parameters. Their
automation still plays back once the plugin loads, but until then it is
shown greyed out with a lock beside the control, and cannot be edited.

Closing a group puts away the controls that have no automation and keeps the
automated ones in view. Closing the track's arrow hides all of its rows.

The rows also change what the track has, as its channel strip on the Mix
page does:

- The **+** on **Effects** adds an effect (a built-in one, or a plugin from
  the browser) at the end of the chain; the **+** on **Sends** adds a send
  to a bus.
- The **Instrument** heading and each effect's heading have a switch that
  bypasses the device and, for a plugin with a window of its own, a button
  that shows the window. An icon appears while the plugin is not playing or
  may drop out: hover it to see why, and click it for what can be done
  (**Reload Plugin** after a crash). A plugin that is still loading shows a
  spinner. An effect's heading also removes the effect; the **Instrument**
  heading has the instrument button, which picks another instrument.
- Drag an effect by the handle at the start of its heading onto another
  effect's heading to take that one's place in the chain; a frame shows
  where it would land. Let go anywhere else and nothing moves. **Move
  Effect Up** and **Move Effect Down** in the heading's menu (right-click,
  or hold a finger on it) do the same one place at a time.
- The **Effects** heading says how many of its effects are on, and
  **Sends** how many sends there are.
- A device's rows list every parameter it has. One that the plugin does
  not let a host automate has its control, but no automation.
  A plugin's parameter that was never set from Kadence shows what the
  plugin itself is set to, from its own window or a preset, and follows
  it there. Once you set it from its row or automate it, Kadence's value
  is the one that shows and plays.
- A parameter that is one of a list of options has a combo box on its row,
  an on/off parameter a switch, and one that takes whole numbers a box to
  type or step them; a slider whose parameter has only a few values stops
  at each of them. Each change is one undo step. While the row's
  automation plays, the automation decides and the control only shows it.
- A sampler's first row is **Sample**. Its box lists the samples the
  sampler has, by file name (it says **No Sample** until there is one),
  and the one chosen is the one new notes play. The **Add Sample…** button
  beside it adds a file to the list (a sampler lists up to 64) and
  switches to it. Right-click the row (or hold a finger on it) for
  **Replace Sample…**, which loads a file in place of the sample the row
  shows, and **Remove Sample**, which takes that one off the list. With
  more than one sample, the choice can be automated like any option, so a
  track can switch samples as it plays; a note that sounds keeps its
  sample. While automation plays, the row shows the sample the automation
  chose, and that is the one Replace and Remove are about. After a
  removal, automation keeps choosing the samples it chose; where it chose
  the removed one, it plays the next on the list. The row has no **Reset
  to Default**: no sample is the default one. A warning sign on the row
  means the file of the sample it shows cannot be found.
- A control that has no automation and is not at its default has a button
  at the end of its row that puts it back (**Reset to Default**); on a row
  with automation the same place removes the automation.
- On an instrument's track, a row with automation also has an eye. The
  note editor gives each automated control of the current instrument a row
  under the notes; the eye takes this one's row away there (**Hide Under
  Notes**) and brings it back. The automation plays either way, and the
  Arrange page keeps drawing it beside its row. The choice is kept with the
  project and is not an undo step: a control whose automation you remove
  and bring back with Undo is still kept out.
- Right-click a send's row to remove it or to take it **Pre-Fader**.
- Right-click the track header and choose **Output** to send the track to
  the master or to a bus.

To record moves instead of drawing them, set a row to **Write** and move its
slider while the song plays, or turn on **Write Automation** on the Mix page
and move the controls there.

## Exporting

**Export Song…** (Ctrl+Shift+E) renders the song to a file:

- **Range**: the whole song, the loop, or a range of bars.
- **Format**: WAV (16-bit, 24-bit, 32-bit float) or FLAC (16-bit, 24-bit),
  with dither when reducing to 16 bits.
- **Tail**: extra time after the end so reverb and held notes can ring out.

## Getting help

Report problems and ideas at <https://github.com/Octodillo/Kadence/issues>.
Include the Kadence version (**About Kadence** in the main menu) and how you
installed it.

When something goes wrong without a message on screen, Kadence writes what
it knows to its standard error, which a Plasma session keeps in the journal
(`journalctl --user -e`). Warnings and errors are written by default; start
Kadence with `KADENCE_LOG=debug` for more, or `KADENCE_LOG=off` for none.
Lines start with `kadence:`, or `kadence-plugin-host:` when they come from
the separate process a plugin runs in.
