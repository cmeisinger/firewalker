# The Firewalker manual

How to play with, change and look after the sounds of your HX Stomp XL with Firewalker. It starts where the
installation ends: [the README](../README.md#from-nothing-to-a-working-pedal) says how to install it on
a Raspberry Pi.

Not made, endorsed or supported by Line 6 or Yamaha Guitar Group. Use it at your own risk, and make a full backup with
HX Edit before you begin.

**In a hurry?** Read [the first ten minutes](#the-first-ten-minutes), and look up the rest under [How do
I…?](#how-do-i).

## Contents

1. [What is what](#what-is-what)
2. [The first ten minutes](#the-first-ten-minutes)
3. [Finding your way](#finding-your-way)
4. [Live: playing](#live-playing)
5. [Live: changing a sound](#live-changing-a-sound)
6. [Live: saving, undoing and going back](#live-saving-undoing-and-going-back)
7. [Three looks for the Live page](#three-looks-for-the-live-page)
8. [Presets](#presets)
9. [Gear](#gear)
10. [Tracks](#tracks)
11. [Ideas](#ideas)
12. [Set lists](#set-lists)
13. [Tuner](#tuner)
14. [Settings](#settings)
15. [Playing away from home](#playing-away-from-home)
16. [Without the pedal: Offline](#without-the-pedal-offline)
17. [Using HX Edit as well](#using-hx-edit-as-well)
18. [How do I…?](#how-do-i)
19. [When something does not work](#when-something-does-not-work)
20. [Good to know](#good-to-know)

## What is what

| Word | What it means here |
|---|---|
| **Pedal** | Your HX Stomp XL |
| **Server** | The program that speaks with the pedal over USB. It runs on the computer that the pedal is plugged into, such as a Raspberry Pi |
| **App** | What you see in the browser of your phone, tablet or computer. Several can be open at once, and all follow the same pedal |
| **Preset** | A whole sound: its blocks, their knobs, its snapshots and its tempo |
| **Slot** | One of the 128 places for a preset, from 01A to 32D |
| **Block** | One amp, cab or effect in a preset. A preset has room for 8. An amp with its own cab counts as one |
| **Snapshot** | One of four variations of the same preset, such as Verse and Solo. Changing between them is quicker than between presets |
| **IR** | An impulse response: a sound file that makes the pedal sound like a certain speaker and microphone |
| **New Preset** | What the pedal calls a slot that nobody uses |

**Unsaved changes.** As on the pedal itself, what you turn is heard at once, but is only kept when you save it. Until
then the app shows **Edited** beside the slot. If you load another preset, the app asks first what to do with it.

## The first ten minutes

1. **Plug the pedal** into the Raspberry Pi, and switch it on.
2. **Open the app** in a browser: `http://firewalker.local` if your Raspberry Pi has that name. If it asks for a
   passcode, the server keeps it in the file `passcode.txt`. If it says that [one thing is missing](#line-6s-files), do
   that first.
3. **Wait for the pedal.** The start page says when it is connected. Tap **Continue**.
4. **Make a backup first.** Tap the three lines at the bottom right to open the menu. Then tap **Settings**,
   **Backups** and **Full system backup**. Leave the pedal alone until it is done.
5. **Play.** On **Live**, the arrows beside the name go to the next preset and back. S1 to S4 are its snapshots.
6. **Turn a knob.** Tap an amp in the list to open its card, and drag one of its bars. You hear it at once.
7. **Take it back** with the round arrow at the bottom, or keep it with **Save…**.

**On a phone, make it an app.** In Safari, tap Share, then **Add to Home Screen**. In Chrome on Android, it is **Add
to Home screen** in the menu. It then opens with an icon, and without the browser's bars.

<img src="screenshots/start.jpg" alt="The start page, with the state of the USB connection" width="230">

## Finding your way

<img src="manual/menu.jpg" alt="The menu, open above the bar" width="230">

The bar at the bottom goes to **Live**, **Presets**, **Tuner** and **Ideas** with one tap, or to
[the pages you choose](#lower-bar). The flame on its left goes to the start page. The three lines on its right open the
**menu**, which has all of these pages:

| Page | What it is for |
|---|---|
| **Live** | The preset that is playing: play it, change it, save it |
| **Presets** | All presets: find, star, move and delete them |
| **Tracks** | Songs to play along with |
| **Tuner** | A tuner for guitar and bass |
| **Ideas** | Record what you play, and listen to it again |
| **Set lists** | Songs in the order you play them, each with its preset |
| **Gear** | All amps, effects and microphones, what they are, and which of your presets have them |
| **Settings** | Backups, copies on S3, files, the pedal's own settings, looks, Wi-Fi and updates |

Where this manual sends you to a page that is not in the bar, such as **Settings**, open the menu first.

**The start page** says what the USB connection is doing, which version and build of the app this is, and on a Raspberry
Pi how long it has been on. **Disconnect** lets go of the pedal, so that HX Edit can use it, and **Reconnect** takes it
back.

If the pedal or the server is gone for more than a moment, the app goes back to the start page. If it is there again
within a minute, the app returns to where you were by itself.

After an update, the app loads itself again as soon as nothing is open or being moved, and goes back to the page it was
on.

**With a mouse** you can drag without waiting. **With a keyboard**, Tab goes from one thing to the next, the arrow
keys turn a knob, Page Up and Page Down turn it faster, Home and End go to its ends, and Escape closes a question or
drops what you are dragging where it was.

## Live: playing

<img src="screenshots/sound.jpg" alt="A preset with its snapshots and blocks" width="230">

On a wide screen, such as a computer or an iPad on its side, the blocks are on the right. The tempo, and the buttons
that this manual calls "at the end of the page", are then on the left, under the snapshots.

<img src="screenshots/ipad.jpg" alt="The same preset on an iPad on its side" width="780">

- **Another preset:** tap the arrows beside the name. Quick taps all count. Tap the name itself for the list of all
  presets.
- **Another snapshot:** tap **S1** to **S4**. If a snapshot has a name of its own, it is shown below the number.
- **A block on or off:** tap it in the row, or tap the button on its card, which says **On** or **Off**. A block that
  is off is grayed out, and that button is red.
- **Tempo:** drag its bar, from 40 to 240 beats a minute. In the [Stage look](#three-looks-for-the-live-page) you can
  tap it.
- **A note** that you keep with a preset, such as "neck pickup, tune down to D", shows below the name. Tap it to
  change it. To write the first one, tap **Add a note…** at the end of the page.

What you do on the pedal itself shows in the app right away.

**If you have changed something** and go to another preset, the app asks first: save your changes and then load it, load
it without saving, or stay. The buttons say which slot comes next. Without saving, your changes are kept under
[Earlier versions](#earlier-versions). **Show what changed** lists the differences from the saved version, such as
"Gain 5.0 → 6.2". The app cannot ask if you change presets on the pedal itself: your changes are then lost, as they are
without the app.

## Live: changing a sound

### Knobs

<img src="screenshots/knobs.jpg" alt="The card of an amp with its knobs" width="230">

Tap a block in the list below the row to open its card. Drag a bar to turn that knob. The knob starts from where it
is, so you do not have to hit the exact spot. Other things have buttons or a menu, such as the kind of a delay's note.

On an amp's card there is also:

- **5 more knobs**, with what few people turn, such as Sag, Hum, Ripple and Bias. How many there are depends on the amp.
- **About this amp**, with what the real one is, what it is like, and what each knob does.

### The microphone in front of a cab

The card of most cabs shows the speaker from the front, with the mic where it stands. Drag it: near the middle is
brighter, near the rim is darker. It is the same as the knob next to it. The older cabs do not have this.

### Trying other amps

<img src="manual/choose-amp.jpg" alt="The list to choose another amp from" width="230">

The arrows at the top of an amp's card, **‹** and **›**, play one amp after another. Each comes back as you left it,
and one **Undo** takes all of them back. If the pedal has no power left for an amp, the app says so, and the next tap
goes on to the one after it.

**Choose an amp…** between the arrows opens the whole list, with a search. Below it:

- **Guitar** or **Bass** shows amps of one kind.
- **Keep my knob settings** leaves knobs that both amps have, such as Drive and Bass, where you set them. Master is
  never kept, as it can get loud.
- **With cab** takes the amp with the cab that belongs to it, and **Amp only** without.

To change an effect for another of its kind, open its card and tap **Change to another**. The new one starts with its
own settings.

### Keeping a block for other presets

**Keep for other presets…** near the end of a card keeps that amp or effect with all its knobs, under a name of your
choice. You then find it under **Kept blocks**, at the top of the list when you add or change a block. Tap **Use**, or
the kind you want, such as **Mono** or **Stereo**, to put it in with its knobs as they were. Undo takes that back. An
amp brings its cab along. What a footswitch or pedal did with the block does not come along, and neither do its settings
in other snapshots.

When you change a block, only kept blocks of its kind are listed. **Delete** beside one removes it from the list, on
every phone. Presets that use it stay as they are.

Kept blocks are on the server. They are not the pedal's own favorite blocks, which the app only backs up and restores.

### Surprise me

**Turn the volume down a little first,** as another amp can be louder.

**Surprise me** at the end of the page puts a random amp, drive and reverb in the preset that is playing, each with its
own settings. They replace the first amp, drive and reverb there, and everything else stays. If the preset has none of
a kind, one is added. A bass amp is replaced by another bass amp. A message says what you hear, and one **Undo** brings
your sound back. Nothing is saved. If the pedal has no power left for all three, the app puts in what fits.

### Adding, moving and removing blocks

- **Add:** tap a **+** in the row, choose a type or search by name, then tap **Add**, or the kind you want, such as
  **Mono** or **With cab**. The one at the beginning of the row adds something before all others. Some effects can be
  mono or stereo: stereo keeps left and right apart, and mono makes one signal of both, which changes nothing before
  an amp.
- **Move:** press a block for a moment until it lifts, and drag it, in the row or in the list. Or open its card, tap
  **Move**, and tap where it should go.
- **Remove:** open its card, and tap **Remove** at its end. Its settings go too, and everything that a footswitch or
  pedal did with it. Undo brings it back.

A preset has room for 8 blocks. The app says so when all are in use. The pedal can also run out of processing power
before that, mostly with several amps or large reverbs. It then refuses the block, and nothing changes.

### Two signal paths

<img src="manual/paths.jpg" alt="Choosing which blocks go on the second path" width="230">

The sound can split, go through two paths side by side, and join again, such as for two amps at once. Tap **Split
paths…** at the end of the Live page, and tap each block that should go on the second path. **Splits** and **Joins**
say after which block that is. The line below says in words what will be side by side. Tap **Done**.

To go back to one path, tap **Change paths…** and put every block on path 1.

### Footswitches, expression pedals, MIDI and snapshots

<img src="manual/assign.jpg" alt="What switches a block, and what a footswitch does" width="230">

Open a block's card and tap **Footswitches and pedals**.

- **On and off:** choose a footswitch, a MIDI number, or both, that switches the block.
- **Footswitches:** the name on its little screen, the color of its light, and what a press does. **Switches** is one
  press for on and the next for off. **Works while held** is only as long as your foot is on it. This goes for
  everything that this footswitch does in the preset.
- **Controls:** for each knob, choose what moves it: an expression pedal, a footswitch, MIDI or snapshots. **From**
  and **To** say how far. With **Snapshots**, each snapshot remembers its own position of that knob.

These belong to the preset, so save it to keep them.

### Snapshots

A snapshot remembers which blocks are on, and the knobs that you gave to **Snapshots** as above. So to make a solo
sound: choose S3, switch on a drive block, and save.

<img src="manual/snapshot.jpg" alt="Renaming a snapshot, and copying it over another" width="230">

**Rename snapshot…** at the end of the Live page gives the one that is playing a name of up to 10 letters. There you
can also copy it over another one, which keeps its name but then sounds the same. That is a good start for a
variation. Save the preset to keep both.

## Live: saving, undoing and going back

As soon as something is changed, a bar appears at the bottom: **Undo**, **A/B**, **Save…** and **Redo**.

### Undo and A/B

- **Undo** and **Redo**, the round arrows, go through the last 50 changes to this preset, also those made on the pedal
  itself. Loading another preset starts anew.
- **A/B** plays the saved version, in the same snapshot. Tap **Back to your changes** to have yours again. While you
  hear the saved version, nothing can be changed or saved.

### Several tries

Use this to compare several sounds of one preset. Tap **Keep this as a try** at the end of the page. A row called
**Tries** then appears under the snapshots. Change something, and tap **+** there to keep that as well, up to six in
all. Tap a number to hear that try. **Undo** goes back to what you heard before.

**…** at the end of the row lists the tries. Below each is what would change from what is playing now, and **×** deletes
it. **Save…** saves what is playing. When you load another preset, the row disappears. Tries that were never saved are
then still under [Earlier versions](#earlier-versions).

### Save

<img src="manual/save.jpg" alt="The question before saving, with a list of what was changed" width="230">

**Save…** lists what is different, such as "Drive 5.0 → 7.0", and what it can tell about the other snapshots. Then it
has two ways:

- **Save to 01A** replaces the preset in its slot. The old version is copied to the server first.
- **Save as new…** asks for a name and a slot that nobody uses. The old preset stays as it was, and the new one plays.

If you only want to know what you have changed, tap **Save…**, look, and tap **Cancel**.

If you change everything back to how it was saved, there is nothing to save. After a moment **Save…** disappears, and
the app does not ask when you go to another preset. If you are in another snapshot than before, it can stay until you
go back to that one.

### Earlier versions

<img src="manual/version.jpg" alt="An earlier version of a preset, to hear or to put back" width="230">

**Earlier versions…** at the end of the Live page lists how the preset in this slot once was. Tap one:

- **Hear it** plays it now and saves nothing. Undo goes back.
- **Put back** saves it in the slot. What was there is copied first. **Undo** then plays your sound from before again.
  To keep that one, save it.

Below each version is what would change in the slot if you put it back. Tap the version to see more.

The server keeps a version when you save in the app, when you make a backup, and when you let go of unsaved changes in
the app, such as with **Load 01B without saving**. Those changes are marked **Never saved**. The server cannot know what
you save on the pedal itself, and does not keep changes that you leave behind there. The list goes by the slot, so after
moving presets it can also have versions of another one. Its name is shown with each.

The server keeps the newest 10 for each slot. To choose another number, or all, go to **Settings > Backups > Earlier
versions of each preset**.

- When there are more, the oldest are deleted for good, but the newest one that you had saved always stays. The same
  sound twice counts once.
- Versions in your backups do not count, so the list can be longer.
- If a preset already has more when you update Firewalker, or after **Restore from S3**, nothing is deleted until you
  choose. The Backups page and the list of versions ask you.
- What was copied to S3 stays there.

### Changes from before the pedal was switched off

If you switch the pedal off with unsaved changes, the Live page offers them the next time. **Bring back** loads that
preset with your changes, so that you can save them. If that slot was changed meanwhile, they are under Earlier
versions right away. **Leave them** keeps them under Earlier versions. This works for changes that were made more than
a few seconds before the pedal went off.

### At the end of the page

| Button | What it does |
|---|---|
| **Rename** | A new name of up to 16 letters. It is stored at once. Other changes still have to be saved |
| **Delete…** | Empties the slot, after a question. A copy is kept on the server |
| **Copy to…** | Puts a copy of the preset, as it was last saved, in a slot that nobody uses |
| **Earlier versions…** | As above |
| **Rename snapshot…** | Renames a snapshot or copies it over another |
| **Split paths…** | Two signal paths side by side |
| **Keep this as a try** | Keeps this sound to compare it with others. See [Several tries](#several-tries) |
| **Surprise me** | A random amp, drive and reverb. See [Surprise me](#surprise-me) |
| **Add a note…** | A note of up to 200 letters. It is kept on the server, not on the pedal, and moves with the preset |

## Three looks for the Live page

Choose one under **Settings**, then **Look**. Each phone or tablet remembers its own.

<p>
<img src="screenshots/sound.jpg" alt="Cards" width="230">
<img src="manual/board.jpg" alt="Pedalboard" width="230">
<img src="manual/stage.jpg" alt="Stage" width="230">
</p>

- **Cards** has a row of blocks, and a list with a card for each. It is the best one for building sounds, and what
  this manual describes.
- **Pedalboard** shows your blocks as pedals. Tap one for its knobs below the board, or its footswitch to switch it on
  and off. Drag pedals to move them.
- **Stage** is for playing: large snapshots, **Previous** and **Next** with the names of those presets, your
  favorites, and a tempo to tap. Tap **Tap** in time, at least twice. **Edit sound** shows the cards, and **Back to
  stage** returns.

## Presets

<img src="screenshots/presets.jpg" alt="The list of presets, with stars for favorites" width="230">

- **Load:** tap a preset. The app goes to the Live page with it.
- **Find:** type a part of the name, or a slot such as 12B.
- **Favorites:** tap the star. **Favorites** at the top shows only those, and the Stage look has a button for each.
- **Move:** press a preset for a moment until it lifts, and drag it to another slot. Or tap **Move…**, the preset, and
  then the slot. The app asks what to do with the ones in the way: **Make room** moves all in between by one slot, and
  **Swap** only changes the two. For the slot right beside it, there is just **Move**. Stars and notes go along, and
  so do the songs in your [set lists](#set-lists). On a real pedal it takes a moment, and the app says how far it is.
  Leave the pedal alone meanwhile.
- **Delete:** tap **Delete…**, then the preset. A copy is kept on the server. Tap **Done** to stop.
- **Unused slots** are hidden. **Show … New Presets** at the end of the list shows them.

## Gear

<p>
<img src="screenshots/gear.jpg" alt="The list of amps and effects" width="230">
<img src="screenshots/details.jpg" alt="What the real gear is like, and what there is to set" width="230">
</p>

Everything the pedal has, by type, subtype or name. Tap one for:

- **what it is based on**, and what the real one is like,
- **In your presets:** which of them have it, as they are saved. Tap one to load it,
- **Available options:** every knob with what it does, and where it starts.

**Real gear** and **Line 6 names** change how things are called in the whole app: "Klon Centaur", or "Minotaur" as on
the pedal. With Line 6's names there are Line 6's drawings instead of the photos and drawings of the real gear, and no
descriptions. If the pedal's screen says something other than the app, this is why. With the real names, the pedal's own
name is in small print below.

Microphones are listed too. To use one, open a cab on the Live page, and choose it under **Mic**.

**Something is called wrong, or you have a better photo?** [Names, notes and pictures](gear.md) says how to use yours.

[Who took the photos of gear](photo-credits.md) that you see in this manual, and their licenses.

## Tracks

<img src="screenshots/tracks.jpg" alt="A backing track that repeats a part, and the list of tracks" width="230">

Songs play through the pedal, and come out of your amp or headphones together with your guitar. **This needs a
Raspberry Pi**, as the server plays them.

**Add songs** with **Add tracks**, from the phone or computer that you hold. MP3, M4A, FLAC, WAV, AIFF and Ogg work,
up to 15 minutes and 200 MB each, and 5 GB in all. Songs from streaming apps are locked, so they cannot be added.
Three drum tracks to start with are in [backing-tracks](../backing-tracks/).

**Play** by tapping a track, and tap it again to pause. While one is on, there is:

- **Position:** drag it to go elsewhere in the song. **From the start** begins again, or at the start of the loop.
- **Loop from here** and **Loop to here:** tap the first where the part begins and the second where it ends. It
  repeats until you tap **Remove loop**.
- **Track volume:** each track has its own, and begins low. Set the pedal and amp for your guitar first, then this.
- **Tempo:** from 50 to 120%. The notes stay as high as they are, so a fast solo can be learned slowly.
- **Speed trainer:** shows once a track has a loop. Switch it on, and the loop begins slower, then gets faster each time
  around until it is at the **Tempo** above. **Begins at** is the tempo of the first time, and **Each time** is how much
  is added. **From the start** goes back to the slow beginning, and so does changing the loop or one of these two.

A track goes on when you change presets, look at other pages or lock the phone. The Live page has a button to pause it.
The **…** beside a track is for changing its name, choosing a preset for it, and deleting it.

**A preset for a track:** choose the one that you play it with. Starting the track on the Tracks page then loads that
preset first. If you have unsaved changes, the app asks as always, and if you stay, the track does not start. If the
preset is already playing, it is not loaded again, so your changes stay. The button on the Live page only starts and
pauses the track. If you move or rename the preset in the app, the track stays with it. If you delete it there, the
track plays with whatever preset is on.

**Tracks in stereo** under Settings is for headphones or two speakers. Leave it off with one amp or speaker, or you
may miss half of the song.

**It crackles a little?** A Raspberry Pi 3 can still lose a bit of the sound now and then. While a track plays, the app
makes the Pi run slower and do less, which helps a lot. Nothing is wrong with your pedal or the song. What you do on the
pedal can also take up to a quarter of a second longer to show in the app while a track plays or an idea is recorded.

## Ideas

Record what you play before you forget it. **This needs a Raspberry Pi**, as the server records.

**Record:** tap **Record** near the top of the Live page or the Ideas page, and play once it says **Stop** with the
time. Tap it again to stop, on either page and on any phone. Meanwhile you can change presets, snapshots and knobs, or
lock the phone.

Each idea is kept in two versions: **the sound** as it came out of the pedal, and **the guitar only**, before any amp or
effect.

**Listen:** open **Ideas** and tap one. You hear the sound through the pedal, as loud as it was recorded.
Tap it again to pause, and drag **Position** to go elsewhere. An idea is called by the day and time you began, until you
give it a name. Below that is the preset that was on then, with "edited" if it had changes that were not saved. Tap
**…** beside it to:

- give it a **Name**
- **Download the sound** or **Download the guitar only** as a WAV file, such as for a recording program on your computer
- **Delete…** it, which cannot be undone. If it is on S3 as well, the app asks whether to delete it there too. With
  **Only from the server**, the copy on S3 stays. **From the server and S3** deletes both

**On S3:** while [Remote storage](#remote-storage) is on, each idea is copied there by itself, with both versions, its
name and its preset. That waits while something plays or is recorded. Once an idea is there, the Ideas page says "on S3"
beside it. **Ideas on S3** at the end of that page lists what is there, also what the server no longer has. Tap one to
delete it there, which leaves the one on the server alone. If the server no longer has it, you can also tap **Copy back
to the server**. Once it has come, it is under Ideas again, where you can play or download it. That also waits while
something plays or is recorded.

**Good to know:**

- No backup has your ideas. Without Remote storage they are only on the server, so download the ones you want to keep.
- **Restore from S3** brings back all ideas that the server does not have, also those that you deleted only from it.
- One idea can last 15 minutes. There can be 1000, and all together can take 5 GB, which is about 4 hours. A minute
  takes about 20 MB. Ideas that come back from S3 count too.
- When the server's storage is nearly full, it stops recording, so that there is room left for backups.
- A track or idea that is playing pauses when you start to record, and nothing else can play until you stop.
- The tuner cannot listen during a recording. If you open its page then, nothing stops until you tap **Stop and tune**.
  Unplugging the pedal ends the recording, too. What you played until then is kept. After a power cut, the last moments
  may be missing.
- A Raspberry Pi 3 loses a tiny bit of the sound now and then. The app fills most of these gaps in a recording, but
  some clicks can still be left.

## Set lists

<img src="manual/set-list.jpg" alt="A set list with four songs, each with its preset" width="230">

A set list has songs in the order you play them, each with its preset. Use one for an evening with friends, or for what
you practice each day. Set lists are kept on the server, not on the pedal, so every phone has the same ones.

- **Make one:** tap **New set list…** and give it a name.
- **Add songs:** tap **Add songs…**, choose a preset, and tap **Add**. If the song has another name than the preset,
  type that first. You can go on adding songs until you tap **Done**. A preset can be in a list more than once.
- **Change the order:** press a song for a moment until it lifts, and drag it. Or tap **…** beside it, choose its
  **Place in the list**, and tap **Save**.
- **Change or remove a song:** tap **…** beside it. There you can give it another name or preset, or tap **Remove…**. If
  that song is on, the set goes on with the next one.
- **Play:** tap a song. The app loads its preset and goes to the Live page. There, a row above the snapshots says which
  song is on and which comes next. Its arrows go to the song before and to the next one. If you step to another preset
  meanwhile, such as with a foot, the row says in which slot the song is: "3 of 8 is on 01C: Velvet".
- **Stop:** tap the name of the song on the Live page, and then **Stop playing this set list**.
- **Rename or delete a list:** open it, and tap **Rename…** or **Delete…** at the end. Its presets stay as they are.

If the next song has the same preset, the app does not load it again, so your changes stay. Before it loads another
preset, it asks about unsaved changes as always. The arrows beside the preset's name still go from slot to slot, and the
set list keeps its place meanwhile. In the Stage look, the arrows of the set list replace **Previous** and **Next**.
Each phone remembers for itself which song is on.

If you move or rename a preset in the app, its songs stay with it. If you delete it, its songs stay in the list, but
their slot is then empty. Tap **…** beside each to choose another preset.

What HX Edit calls a setlist is something else: all 128 presets of the pedal, in the order of their slots. To save that
as a file, see [Files](#files).

## Tuner

<img src="manual/tuner.jpg" alt="The tuner, with a string in tune" width="230">

Open the page and play one string. The big letter is the nearest note, and the words below say whether it is too low,
too high or in tune. The tuner hears your guitar before any amp or effect, so it does not matter which preset is on. It
goes down to the low A of a bass that is tuned down. For another tuning, such as E flat, tune to the letters: E♭, A♭,
D♭, G♭, B♭, E♭.

Choose below how the tuner looks. Each phone or tablet remembers its own view:

| View | How to read it |
|---|---|
| **Needle** | Left of the middle is too low, right of it is too high. Between the two marks, the string is in tune |
| **Strobe** | The stripes drift to the left if the string is too low, and to the right if it is too high. The slower they drift, the closer you are. When they change color, the string is in tune |
| **Like the pedal** | Boxes and arrows, as on the pedal's own tuner. The left arrow is lit if the string is too low, the right one if it is too high, and both if it is in tune. The large boxes show roughly how far off it is: red, then yellow, then green near the middle. From there on, the small boxes above them show it more exactly |

**More about the strobe:** it compares the vibration of your string with the exact note, as a real strobe tuner does.
The top row shows the string's own tone, and the rows below it the tones one and two octaves higher. In those, two and
four times as many stripes go by, so they show smaller differences. Begin with the top row, and use the others for the
last bit. The stripes change color as soon as the string is in tune for most ears. The slower they drift after that, the
more exact it is. Rows that are too fast to follow blur, and all of them fade as the string rings out.

**Mute while tuning** silences the pedal by opening its own tuner. Damp the strings first, or it can crackle. The sound
comes back when you leave the page, and the app remembers what you chose. The next time, the page mutes the pedal again,
a second after you open it. So if you open it by mistake, go back within that second, and your sound stays. If the
pedal's tuner is still open after you left the page, close it on the pedal.

Like the tracks, the tuner needs a Raspberry Pi. A track pauses a second after you open the tuner, as both need the same
way to the pedal. Tap it to go on afterwards.

## Settings

<img src="screenshots/system.jpg" alt="The Settings page" width="230">

### Backups

<img src="manual/backups.jpg" alt="The list of backups" width="230">

Backups are kept on the server.

- **Back up presets** copies all 128 slots.
- **Full system backup** adds the pedal's global settings, IRs and favorite blocks. This is the one to make before a
  firmware update.
- **By itself**, the server makes a full one each day, soon after the pedal is switched on and while nobody touches
  it. It keeps it only if something is new, and for about a month.
- **"Replaced or deleted"** in the list is what the app copied before it overwrote or deleted something.
- **Keep at most** is how many there may be. With a number, the oldest ones are deleted for new ones, on S3 too if you
  copy there. If more than half of them come from sending offline changes, the oldest of those go first. The newest full
  one always stays, but others that you made yourself go like the rest. If some have to go at once, the app asks first.
  Later ones go without a question, also if there were fewer than your number when you chose it. **Earlier versions** of
  a preset that were only in a deleted backup are gone with it.
- **Earlier versions of each preset** has [a number of its own](#earlier-versions).

**To put something back,** tap a backup. Then tap one preset in it, or restore a part or all of it. The app says what
will be replaced, copies that first, and checks each thing after writing it. So what a restore replaced can be put back,
from the copy that it made. If that was the preset you were playing, **Undo** plays it again too. IRs and favorite
blocks that it put into free slots stay. If the server stops meanwhile, such as in a power cut, this page says so
afterwards. [Backups, S3 and files](backups.md#restoring) says what to do then. **Leave the pedal alone until it is
done.**

If there has been no backup for days, or copying to S3 has failed for a day, the Live page says so. These backups are
not HX Edit's kind: each program can only restore its own.

### Remote storage

Copies what the server keeps to a bucket of your own at Amazon S3, by itself and in the background: backups, stars,
notes, kept blocks, set lists, tracks, [ideas](#ideas), and how the Pi is set up. Passwords and keys are not copied.
Nothing is deleted there by itself, except old backups if you chose how many to keep. [Backups, S3 and
files](backups.md#remote-storage) says how to make the bucket and its key.

1. Type the key under **Key**, and tap **Save key**. Its secret is never shown again.
2. Fill in the **Bucket ARN** and the **Region**, choose **On**, and tap **Save**.
3. The line at the top says how it goes. **Copy now** does not wait for the next time. The page also names files of the
   Pi's setup that were left out, as there seems to be a password or a key in them.

**Restore from S3** brings back what is missing on this server, such as on a new Raspberry Pi, but not how the Pi was
set up. It replaces nothing here, and changes nothing on the pedal. For that, open one of the backups afterwards. From a
real bucket this was only tried out with `--try-restore`, which changes nothing and leaves out tracks and ideas.
[Backups, S3 and files](backups.md#remote-storage) says how to do that yourself.

### Files

<img src="manual/files.jpg" alt="Exporting and importing presets" width="230">

- **Export this preset** or **Export the whole setlist** saves a file on the phone or computer you hold, such as to
  give a sound to a friend. It has what is saved on the pedal, without unsaved changes.
- **Choose a file** imports presets (`.hlx`) and setlists (`.hls`), from this app or from HX Edit. You see what is in
  it before anything changes. For a single preset you choose the slot. **Import all** of a setlist replaces every slot
  from the first one on, and empties those that are empty in the file. What is replaced is copied to the server first.

A file from this app comes back exactly as it was. From one by HX Edit, the app takes the blocks, their settings and
the tempo, but **not** snapshots, footswitches and other assignments. IRs are never in a file: a preset only says
which slot it uses.

### Device settings

<img src="manual/device-settings.jpg" alt="The pedal's own settings" width="230">

These belong to the pedal, not to a preset. A change counts at once, for every preset.

| Setting | What it does |
|---|---|
| **EXP/FS Tip** and **Ring** | Whether an expression pedal (EXP 1, EXP 2) or a footswitch (FS4, FS5) is on that part of the jack |
| **Tap Function** | Tap/Tuner, or all blocks off |
| **FS7** and **FS8 Function** | Tap/Tuner, a stomp switch, the next or previous bank, preset or snapshot, all blocks off, or EXP 1 and 2 changing places |

Under **Presets and IRs** you choose whether presets are numbered 01A to 32D or 000 to 127, and what to use of a
stereo IR: its left side, its right side or a mix of both, as the pedal keeps only one. That last choice is remembered
on each phone, and only counts when you add an IR.

### Impulse responses

The pedal has 128 slots for them. **Add IRs** takes `.wav` files, proposes a name and a free slot for each, and puts
them on the pedal when you tap **Install**. Tap one in the list to rename, replace or delete it.

Presets find an IR by its **number**, not by its name. So if you replace or delete one, every preset that uses that
number changes. The old one is copied to the server first.

### Look

- **Cards**, **Pedalboard** or **Stage** for [the Live page](#three-looks-for-the-live-page).
- **Colors:** fifteen palettes, three of them striped.
- **Transitions:** whether pages and cards glide. They also stay still if your phone is set to reduce motion.
- **Keep the screen on** while the Live page, the tracks or the tuner are open. Browsers only allow this at an address
  that starts with `https`.

All of this is remembered on each phone by itself.

<img src="manual/look.jpg" alt="The Look page" width="230">
<img src="screenshots/colors.jpg" alt="The color palettes" width="230">

### Lower bar

Choose which pages of the menu are also in the bar at the bottom: up to four, or none. At first, they are **Live**,
**Presets**, **Tuner** and **Ideas**. With four on, switch one off before you choose another. They are always in the
order of the menu, which keeps all of its pages. Each phone or tablet remembers its own.

On a small phone on its side, these pages make way for **Undo**, **A/B** and **Save** on the Live page, once you have
changed something. They come back when you load another preset, and are in the menu until then.

### Wi-Fi

Only on a Raspberry Pi that has its own Wi-Fi. See [Playing away from home](#playing-away-from-home).

### Firmware

Says which version the pedal has, and looks on Line 6's website for a newer one. The app cannot install it: an update
that goes wrong can leave the pedal unable to start, so HX Edit does that. The page lists the steps. If HX Edit itself
was updated on the way, [copy its files again](#line-6s-files) afterward.

### Updates

On a Raspberry Pi, the app can update itself. Settings says so when there is a newer version: opening Settings asks
GitHub for the newest release, at most once an hour. **Check for updates** asks again, at most every 5 minutes.
Installing an update and **Check the files** ask GitHub too. It then sees your internet address, as with any website. We
send nothing else about you. **Install** shows what the update does and asks first. The app is then gone for a minute or
two and comes back by itself. Your presets, settings, backups, tracks and ideas stay. Save what you changed on the
pedal before.

- Only the newest published release can be installed this way, and never an older one than you have.
- The download is compared with the checksum that GitHub gives for it. This trusts the project's account on GitHub.
- If the new version does not start, the one before comes back, and this page says so.
- If the Pi was switched off in the middle, it finishes the update when it starts again.

On other computers this page only leads to the release on GitHub.

**Check the files** compares every file of the app with the SHA-256 checksum it came with, and the list of checksums
with the one published on GitHub. If something is damaged, a button on this page installs the same version again, or a
newer one if there is one. The check does not look at your settings, Line 6's files, `my-gear` or the rest of the
system. It finds accidents, such as a bad memory card. It cannot rule out that somebody took over the Pi, as this page
could then be wrong too. More certain is the same check on the Pi itself:

    sudo python3 -I /usr/local/lib/firewalker/update.py verify

If the app no longer starts, this installs the same version again from the copy that the Pi keeps, without the internet:

    sudo sh /usr/local/lib/firewalker/package/install.sh

### Processor and memory

<img src="manual/usage.jpg" alt="How much of the processor and the memory was in use" width="230">

How hard the Raspberry Pi has to work, for the last hour, day, week or month. There is a line for the app and one for
the whole computer, with the value now and the highest one. Each line has a scale of its own, so look at the number at
its top.

- **Processor:** the average of each minute, for a week that of each 10 minutes, and for a month that of each hour.
  100% means that all cores were busy. A Raspberry Pi has four, so one busy core is 25%. A Raspberry Pi 3 runs
  slower while a track plays or an idea is recorded, so the same work then takes a larger part of it.
- **Memory:** what is in use, measured once a minute. If the line of the app only ever goes up, over many hours, please
  tell us.
- The app includes the programs that it starts, such as the one that plays the tracks. If you started the app by hand
  and not as the service that the package installs, they are not counted, and the page says so.

For a week or a month there is also a thin line, with the highest minute in each step, so that a short peak still
shows. A gap in a line means that the app was not running then.

All of it is kept in a file on the server, `usage.dat`, so it goes on after a restart. The file takes about 140 kB and
never grows, because what is new takes the place of what is oldest. To spare the memory card, only the new values are
written, every 15 minutes and when the app is stopped. After a power cut up to 15 minutes are missing.

A Raspberry Pi has no clock that goes on while it is off. It asks the network for the time. Without a network it does
not know how long it was off, so the gap can be too short, or some of the time before it may be missing.

**Everything about the computer** adds what else the server knows, as it is now:

- **Temperature**, also as a line. A Raspberry Pi slows down by itself from about 176 °F (80 °C).
- **Processor:** how busy each core is, and how fast they run. A Raspberry Pi 3 is kept to a lower speed while a track
  plays or an idea is recorded. "Too little" at the power supply means that it needs a stronger one, or a better cable.
- **Memory:** what is kept in case it is needed again makes room as soon as something else needs it. Swap is what did
  not fit in the memory.
- **Memory card:** how much room there is, and what is read and written.
- **Network:** what came in and went out. "In all" is since the computer was started.
- How long the computer and the app have been running.

What your computer does not tell is left out. The switch is off at first, and each phone remembers its own.

The server has to run on Linux, and the first values come after a minute. None of this is in the backups or in the
remote storage.

### Photo credits

Who took each photo in the app, and under which license.

## Playing away from home

<img src="manual/wifi.jpg" alt="The Wi-Fi page" width="230">

A Raspberry Pi can have a Wi-Fi of its own for places without one. Set it up once, at home: [On the Raspberry
Pi](raspberry-pi.md#a-wi-fi-of-its-own) says how. You choose its name and password there.

**At the other place**

1. Switch the Pi and the pedal on, and wait about two minutes. When the Pi finds no network that it knows, it starts
   its own.
2. Join that network in your phone's Wi-Fi settings. The phone will say that it has no internet: stay on it.
3. Open the app at `http://10.73.71.1`.

**Back home**, switch the Pi off and on. It looks for your home network first. Or choose it under **Settings**, then
**Wi-Fi**.

**If the Pi should have internet there as well,** the Wi-Fi page lists networks nearby while its own is on. Tap one
and type its password. The app then opens from both networks, and the page says at which address. Everybody on that
network can then use the app, unless it has a passcode. The Pi forgets that network when it leaves it or is switched
off. Networks with a page to sign in on, as in many hotels, do not work.

## Without the pedal: Offline

**Offline** on the start page opens the app with a copy of your own presets, as they are in the newest
[backup](backups.md), so you can look at them while the pedal is off or somewhere else. The start page says which day
the copy is from. Later changes on the pedal are not in it. If there is no backup yet, or you use the pretend pedal, you
see placeholder presets instead, to look around or to learn the app.

Another snapshot switches blocks on and off here too, but its knobs do not move: they stay as they were in the snapshot
that the preset was saved with. Favorites and notes only show for presets that are still in the same slot.

Most things on the Live and Presets pages can be tried, also if the server only lets you look. Adding blocks, a second
path, backups, tracks, ideas, set lists and the tuner need the pedal. Nothing reaches your pedal. In a browser, all
changes are forgotten when you leave Offline. Tap **Start page** above the lower bar to leave. The app has to be open
already if the server is switched off: it cannot load without it. An app that keeps what you change offline can also
add blocks there.

For a whole pretend pedal, see the page that asks for [Line 6's files](#line-6s-files), or put `--simulate` into
`/etc/firewalker.conf` on the Raspberry Pi and start it again.

### Sending offline changes

Some apps keep what you change offline, and can send it to the pedal later. A browser cannot. This is new and was tried
on one real pedal only, so it is off until you switch it on:

1. Make a full backup with HX Edit.
2. On the Raspberry Pi, open the settings with `sudo nano /etc/firewalker.conf`. Put `--try-offline-edits` and a space
   right after `OPTIONS="`, and keep the rest as it is.
3. Start Firewalker again with `sudo systemctl restart firewalker`. An update keeps this setting. Take it out before you
   go back to version 1.3.0 or older, which does not start with it.

Once the pedal is there, the start page of such an app asks about your changes, if any of them can be sent. **Review and
send** shows them, and nothing is sent before you tap **Send** there. If the preset has changed on the pedal since, the
app asks which one you want to keep. What is replaced is copied into a backup first.

- **Leave the pedal alone while it sends.** If you turn a knob of that preset just then, the slot gets your offline
  change, but the pedal goes on playing the older version and shows it as not saved. Do not save that. Tap the preset in
  the list again, and then **Load 01A without saving**, with the name of its slot.
- Some changes cannot be sent, such as those to footswitches or to knobs that snapshots change. The app says so, and
  keeps them. Change them back in Offline to send the rest of that preset.
- New presets, and those with blocks that were added, changed for others, moved or removed, cannot be sent either,
  unless the settings also have `--try-offline-blocks`, as in `OPTIONS="--try-offline-edits --try-offline-blocks …`. The
  pedal then builds each of them in an empty slot, so you need one. Nothing is stored there. It takes some seconds and
  can be heard, so turn your amp down. Save what you are playing first. It is loaded again at the end, but you cannot
  undo its last changes then, and its tries are gone. This was tried on one real HX Stomp XL, with made-up presets, but
  not yet from an app. Take `--try-offline-blocks` out again before you go back to version 1.4.0 or older, which does
  not start with it.

## Using HX Edit as well

Only one program at a time can use the pedal.

1. Go to the start page, and tap **Disconnect**.
2. If the pedal is plugged into a Raspberry Pi, move the cable to the computer with HX Edit.
3. When you are done, close HX Edit, move the cable back, and tap **Reconnect**.

### Line 6's files

A new Firewalker shows **One thing is missing** in place of the app. It needs some files from your own HX Edit, to know
what the amps, effects and knobs are called.

1. Open the same address on the PC or Mac that has HX Edit. A phone or a tablet cannot do this.
2. Read what the page says about the files, and tick **Yes**. They are Line 6's, and for you alone.
3. Tap **Choose folder…** and pick HX Edit's folder. The page says where it is on Windows and on a Mac. If the browser
   asks whether to upload all files, say yes: only the ones that are needed are sent, and only to your Raspberry Pi.
4. Tap **Copy the files**, and leave the page open. After a minute or so the app opens by itself, on every device that
   has the page open.

If the copying is interrupted, begin again: half a copy is never used. **Use the pretend pedal** on the same page is for
looking around without HX Edit. The page is back after the Raspberry Pi was switched off and on.

After an update of HX Edit, copy its files again, or new amps and effects have no name in the app. [On the Raspberry
Pi](raspberry-pi.md#line-6s-files) has the two commands for that.

## How do I…?

| I want to… | This is how |
|---|---|
| make a sound louder | Open the amp's card and turn **Ch Vol**, which does not change how it distorts. **Drive** and **Master** do |
| try an idea without risk | Just turn things. Undo takes them back, and nothing is kept until you save |
| build a sound from nothing | Follow [Three sounds to build](three-sounds.md) |
| compare several ideas | **Keep this as a try** at the end of the Live page, then change something and tap **+** |
| start from a sound I like | **Copy to…** at the end of the Live page, or change it and choose **Save as new…** |
| get an old version back | **Earlier versions…** at the end of the Live page |
| get a deleted preset back | **Settings**, **Backups**, the newest "Replaced or deleted" with its slot, then the preset |
| find every sound with my favorite pedal | **Gear**, tap the pedal, and look under **In your presets** |
| have a louder solo | Choose another snapshot, switch on a boost, and save |
| switch two effects with one footswitch | Give both the same footswitch under **Footswitches and pedals** |
| use an expression pedal as a volume or wah pedal | Open that block's card, **Footswitches and pedals**, and give the knob under **Controls** to EXP 1 |
| practice a hard part | **Tracks:** loop it, and switch on the **Speed trainer** |
| have the right preset for a song | **Tracks:** tap **…** beside the track, and choose one under **Preset** |
| keep an idea before I forget it | **Record** on the Live page or the Ideas page. It is then under **Ideas** |
| play songs in a fixed order | **Set lists:** make one, add the songs, and tap the first |
| give a sound to a friend | **Settings**, **Files**, **Export this preset** |
| sort my presets | Drag them on the **Presets** page, and star the best |
| see what I changed | **Save…**, look at the list, then **Cancel** |

## When something does not work

| What happens | What to do |
|---|---|
| The start page does not find the pedal | Is it on, and is the USB cable in? Is HX Edit closed? Then tap **Reconnect**. If that does not help, switch the pedal off and on |
| The phone does not find the app | Is it in the same network? On a Raspberry Pi, wait a minute after switching it on. If `firewalker.local` does not open, try the Pi's address, which your router lists |
| The app says **One thing is missing** | It needs [Line 6's files](#line-6s-files) from your HX Edit |
| It asks for a passcode | On the Raspberry Pi: `sudo cat /opt/firewalker/passcode.txt` |
| The app says "Viewing only" | The server was started with `--view-only`. Start it without |
| The pedal does not answer any more | Switch it off, wait a few seconds, and switch it on. The app connects by itself |
| "Something went wrong in Firewalker" | Leave the pedal on, as what you changed is still there. A Raspberry Pi starts Firewalker again by itself within about a minute. On another computer, start it yourself. If you were listening to the saved version with **A/B**, the Live page then offers you your changes. If you were listening to an earlier version with **Hear it**, they are under **Earlier versions…**. If something was just being saved, restored or imported, look whether it was done. If it happens again and again, tap **Offline**, then **Settings**, **Updates**, and see whether there is a newer version |
| A block cannot be added | All 8 are in use, or the pedal has no processing power left. Remove one, or take a simpler amp or reverb |
| No sound | Is the tuner open, on the pedal or in the app? Leave the Tuner page, and close the tuner on the pedal |
| "The tuner is open, so …" when you start a track or a recording | Leave the Tuner page, on every phone that has it open |
| Tracks, ideas or the tuner say that the server cannot | They need a Raspberry Pi. An update with `install.sh` adds what is missing there |
| Presets have numbers instead of 01A | **Settings**, **Device settings**, **Presets and IRs**, **Preset numbering** |
| Gear has only a few amps | The pretend pedal is in use. Switch the Raspberry Pi off and on, and copy [Line 6's files](#line-6s-files) |
| "Firewalker could not read …" on the Live page | One of the server's own files was damaged, such as by a power cut. The presets on your pedal are not in it. The notice says what is missing and what to do. If you copy to S3, **Restore from S3** under **Remote storage** brings back favorites, notes, kept blocks, set lists and tracks. Otherwise add them again. Your ideas are still there. The damaged list stays in the server's folder, with `.damaged` in its name |
| "Backups have stopped" on the Live page | Tap it: the page says why. Then tap **Full system backup** |
| The phone goes dark while playing | **Keep the screen on** needs an `https` address. Or change it in the phone's own settings |
| The app looks odd after an update | Load the page again |

On a Raspberry Pi, `journalctl -u firewalker` shows what the server says. If you report a problem, look through that
first and leave out what is private, and do not send Line 6's files along.

## Good to know

- **Your sounds are on the pedal**, not in the app. Without the app, the pedal works as always.
- **Stars, notes, kept blocks and set lists** are on the server, so every phone shows the same. Looks, colors, and
  whether gear goes by its real name are on each phone.
- **Everybody in your network** can use the app on a Raspberry Pi, unless you switch the passcode on. Do not make it
  reachable from the internet.
- **Saving on the pedal itself** works as always, but keeps no earlier version.
- **Not tried on a real pedal yet**, only on the pretend one: changing device settings and preset numbering, adding,
  renaming and deleting IRs, restoring anything but presets, importing a whole setlist, moving a block to the other path
  while a footswitch or pedal is assigned to it, and whether a block keeps its footswitch, and stays off, when it is
  changed for another. The same goes for what is new since version 1.2.2: set lists, several tries, kept blocks,
  **Surprise me**, a preset for a track, the speed trainer, and the tuner's two new views. Ideas were only recorded for
  up to a minute and a half, and copied only to a pretend S3. Make a full backup before you use those.
- **Firmware:** it was tried with 3.80.
