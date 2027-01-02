# Working on it

[README.md](../README.md) says what the app does and how to install it. [How it fits together](#how-it-fits-together)
lists what each file is for. [CONTRIBUTING.md](../CONTRIBUTING.md) says what cannot go in. How code is written is in
[style-code.md](style-code.md), how the app looks and talks in [style-app.md](style-app.md), and what is known about
the pedal in [pedal.md](pedal.md).

[api.md](api.md) is for an app that talks to the server directly, without the web page.

[building.md](building.md) says what you need, and how to build and start it with a pretend pedal. Neither a pedal nor
HX Edit is needed for any of this. If you have a `line6-data/` of your own, `--simulate` uses that one. Tests never need
it.

## Before a pull request

All of these have to pass, and GitHub runs them too. They do not depend on each other, so run them side by side after
the build:

    cargo fmt --check
    cargo clippy --locked --all-targets -- -D warnings
    cargo build --locked
    cargo test --locked
    node tests/app/run.mjs
    python -m unittest discover tests

And after a change to `Cargo.lock`, which adds the licenses of new libraries:

    cargo fetch --locked
    python tools/third-party-licenses.py

- Everything has a test. A part of `web/app/` that no test uses fails the tests.
- The app's script is in `web/app/`, with a file for each page. `build.rs` puts them together in the order of
  `order.txt`, so the browser gets one `app.js`. They share all names, and what runs right away can only use what comes
  before it.
- On Windows a running server locks `target/debug/firewalker.exe`. Build elsewhere with `CARGO_TARGET_DIR`, and point
  `FIREWALKER` at that program for the app's tests.
- `PARTS=4 node tests/app/run.mjs` uses fewer browsers at once, if the computer is busy.

## Tests

| Command | What it tests |
|---|---|
| `cargo test --lib` | Commands, backups, files, favorites, impulse responses, the passcode, S3, unsaved changes, tracks, ideas, the tuner, updates, Wi-Fi, and the processor and memory |
| `cargo test --test live` | The server as phones use it: live updates, sign-in, limits, and refusing other sites |
| `cargo test --test usb` | The USB side, against a pretend XL that answers with the pedal's own messages |
| `cargo test --test offline` | Sending offline edits to a pretend XL, and everything that is asked, refused or put back |
| `cargo test --test models` | Names, pictures and control descriptions of the practice set, or of all models with your own files |
| `cargo test --test setup` | The page that asks for Line 6's files, and what it refuses |
| `cargo test --test program` | Starting and stopping the program |
| `cargo test --test remote` | Copying to S3 and restoring from it, against a pretend one |
| `cargo test --example pretend_xl` | The [server for testing other programs](#testing-another-program-with-it): its presets go out as files and come in again, and each of its scenes does what it says |
| `node tests/app/run.mjs` | The app, used in several copies of Chrome or Edge at once, on screens from the smallest iPhone to a big iPad |
| `python -m unittest discover tests` | The scripts for Line 6's files, for updates and for Wi-Fi, the links in the documents, that [api.md](api.md) has every command and address, the [style of the code](style-code.md), and that no secret gets into git |

None of them needs a pedal or Line 6's files. They use `sample-data/`.

`cargo test` runs all of the first eight. The app's tests need `cargo build` first and Node 22
or later, and fail if any part of `web/app/` is never used. GitHub runs everything, along
with `cargo fmt --check` and `cargo clippy`, on every pull request and every merge to `main`.
None of it touches a real pedal, even if one is plugged in.

One more test is for a real pedal:

    cargo test --test pedal -- --ignored --nocapture

It reads every preset, without loading or changing any, and compares them with the latest
backup. A preset saved since then shows up as different. Stop the server first.

## Testing another program with it

`--simulate` cannot export or import presets. For a program that needs that, such as an app of your own, there is a
server with the pretend XL of the USB tests:

    cargo run --locked --example pretend_xl

It is at http://127.0.0.1:8089, and only this computer can reach it. Add `-- 9000` for another port, and a second number
for that of its [controls](#its-controls). It never looks for a real pedal, and is not in the packages for the Raspberry
Pi. Stop it with Ctrl+C: it then forgets everything, its backups too.

Its amps and effects are from `sample-data/`. It has sample presets in 01A to 01D, 03B and 03C. The one in 03B is called
"New Preset" although it has blocks, as when somebody never named their sound. In the one in 03C, the first knob of the
first block has another value in each of the first three snapshots. All other slots are blank.

To export, to read earlier versions, tries or the presets of the newest backup, or to send offline edits, a program has
to send a header `X-Firewalker` with its request, such as `X-Firewalker: 1`. Without it, the server answers 403, as it
does with a real pedal.

To the app it is a real pedal. Only the page for remote storage says that it is a pretend one. The tuner, tracks, ideas,
Wi-Fi, updates, copies to S3, the look for new firmware, and the page for processor and memory do not work with it. If a
preset moves to another slot, its star, note and songs stay behind. The server only shows that a program gets along with
it: it makes no sound, and takes values that a real pedal may not.

`/own-presets` has the presets of the newest backup, and is `null` until there is one. Send `{"type":"back_up"}` over
`/live` to make it.

### Its controls

A test can make things go wrong on purpose. The server prints a second address for that, which still answers when the
phones are cut off. It is on any free port unless you say which. `POST /` there plays a scene, such as
`{"do": "change", "slot": 0}`. The request needs `Content-Type: application/json`. The answer is 204 once it is done, or
409 with the reason if it cannot be. A request that is wrong itself, such as an unknown scene, gets another 4xx.

| `do` | What happens |
|---|---|
| `change` | The stored preset of a `slot` has a knob somewhere else, each time in another place. The pedal only announces it if that preset is playing without changes, as if somebody had turned the knob and saved |
| `rename`, `clear` | The preset in `slot` gets another `name`, or the slot becomes blank. The pedal does not announce it |
| `swap` | The presets in `slot` and `with` change places. If one of them is playing, `playing` goes along with it. The pedal does not announce it |
| `fill` | No slot is blank any more |
| `edit` | Somebody turns a knob of what is playing, and does not save it |
| `unplug`, `plug` | The cable is pulled, or is back |
| `cut` | All connections of phones are closed, and new ones are closed at once |
| `mute` | What phones send still arrives, but nothing comes back, not even that a connection has ended |
| `reconnect` | Ends `cut` and `mute`. Connections that missed something meanwhile are closed |
| `restart` | The server stops and starts again. The pedal and the backups stay, and so does a `cut` or `mute` |
| `reset` | All is as it was at the start, without backups |

Four more wait for the next whole preset that the server sends to a slot, as when one is imported or restored, or saved
to another slot. A plain save, a rename or clearing a slot does not count. They happen right after the preset is stored,
before the pedal has confirmed it, and once. Another one takes the place of one that still waits.

| `do` | What happens |
|---|---|
| `unplug_while_writing` | As `unplug` |
| `cut_after_writing` | As `cut`. No answer gets out any more |
| `restart_after_writing` | As `restart`. No answer gets out any more |
| `rewrite` | The pedal stores the preset with one knob in another place than it was sent. A preset without knobs stays as it is |

`GET /` there tells what the pedal really has, whatever the server knows of it: the `name` and
[fingerprint](api-offline.md#fingerprints) of each of its `slots`, and which one is `playing`. It also says which scene
is `waiting`, whether the pedal `is_plugged_in`, whether the server `is_running`, and whether the `way` for the phones
is `open`, `mute` or `cut`. Once `waiting` is `null`, the scene has happened.

After `plug`, `restart` and `reset` the server takes a moment to find the pedal: wait until `GET /presets/0` is answered
with 200. If 01A is blank by then, ask for a slot that is not, as a blank one is answered with 409.

## An app that keeps offline edits

In a browser, changes made in Offline are forgotten when somebody leaves it. An app that shows the page in a window of
its own can keep them. Before the page loads, the app defines:

    window.firewalkerApp = { offline: { edits, keep } };

- `edits` is what `keep` got last, or `null`. The page reads it once, when it loads.
- `keep(edits)` gets all edits each time, as plain data that can be written as JSON. They replace the ones before.
  The app may store the fields in another order. It may return a promise. If that is rejected, the page says so, and
  passes all of them again with the next change.

Every page that sees `offline` can read the edits, and replace them through `keep`. So define it only in a page from the
address that somebody chose, and not in frames. Keep the last few versions that `keep` got as well, in case something
goes wrong.

The page calls `keep` after each change, but at most every half second while a knob is being turned, and again as soon
as the finger lifts. The last value also comes if the page is hidden or closed before that. This is version 1 of the
format:

    { "format": 1, "slots": { "12": {
        "taken": 1766923200, "fingerprint": "1f0c…", "base": {…}, "stored": {…}, "playing": {…}, "snapshot": 0 } } }

| Part | What it is |
|---|---|
| `slots` | Only the slots that are not as in the backup that their edit began from, by their number from 0 to 127, and those that were sent since the last backup |
| `taken`, `base` | The backup that the edit began from, in seconds since 1970, and the preset as `/own-presets` had it. A newer backup does not change them |
| `fingerprint` | The [fingerprint](api-offline.md#fingerprints) of the slot in that backup. It can be `null` or missing |
| `stored` | The preset as it is saved offline, in the same form. The same as `base` if nothing was saved yet. Where a value was changed offline, `text`, `min_text` or `max_text` is `null` if the page does not know how the pedal writes it |
| `playing`, `snapshot` | The preset with changes that are not saved yet, and the snapshot that is on. At most one slot has them |
| `copied_from` | The [fingerprint](api-offline.md#fingerprints) of the preset that this is a copy of, or `null` if it is no copy. Missing if nobody knows: older versions of the page did not note it, or the original had no fingerprint |
| `id` | The name that this version of the edit is sent with. It is there from the first try until the edit has arrived or `stored` changes |
| `sent` | Only there once the pedal has what is in `stored`. It has the `fingerprint` of what the slot got, the time `at` which that was, and `before`, the time of the newest backup then, or `null`. Both times are by the server's clock, in seconds since 1970 |

Once an edit was sent, its `taken` is the time in `at`, and its `fingerprint` and `base` are those of what the slot got.
A later change begins from that. The edit stays until there is a newer backup, as Offline shows presets from the backup.
Only edits without `sent`, and those with `playing`, have something that is not on the pedal yet.

If `format` is another number, the page says so, shows the presets without the edits, and never calls `keep`. Without a
backup it shows placeholder presets, and keeps nothing either.

### Sending them, and adding blocks

[Offline edits](api-offline.md) says what the server takes and answers: [fingerprints](api-offline.md#fingerprints),
[sending an edit](api-offline.md#sending-an-edit-to-the-pedal) and [new blocks](api-offline.md#adding-blocks). In such
an app, the page does all of it:

- The start page offers to send the edits. To list what was turned, it asks for
  [values as people read them](api-offline.md#values-as-people-read-them).
- An edit made with a server up to 1.3.0 has no `fingerprint`. The page adds it once it can, as long as the newest
  backup is still the one that the edit began from, and calls `keep` again.
- Blocks can be added offline, and changed for others. For that the page asks for `/new-blocks` when it loads. An app
  that is to work without the server has to keep a copy of it, as it does of the page's other addresses. That copy is
  Line 6's data: [an app can fetch it, but never have it built in](api.md#whose-data-it-is).
- Nobody knows offline whether the pedal has enough processing power for all blocks. The page says so once there is more
  than one, and again before saving if there are others than before.

### What cannot be done offline

As in a browser, a second path, backups, tracks, ideas, set lists and the tuner need the pedal. While edits are kept, so
do these:

- Moving presets to other slots, and changing favorites and notes
- Turning or assigning a knob that snapshots change, or having snapshots change another one, as the page only knows one
  value of each knob
- Copying a snapshot, if snapshots change any knob in that preset
- Changing or copying a preset that could not be read in the backup (`is_damaged`): it looks empty here, but the pedal
  may still have its sound

## Trying everything on the real pedal

A longer set uses the app's own server with the real pedal. It never runs with the other tests, and only after the
pedal's owner has said yes to that run. Leave the pedal and the app alone meanwhile. First see what it would do:

    node tests/real/run.mjs http://the-server

That only reads. It shows the plan, and a code that is good for 15 minutes and only for that plan. Then:

    node tests/real/run.mjs http://the-server --go CODE

It needs two blank slots and nothing unsaved. It makes a full backup, tries blocks, knobs, snapshots,
assignments, undo, copying, importing and earlier versions in those two slots, measures how long the pedal takes,
puts the slots back, and compares all 128. `--only look` picks groups. `--also models,settings,irs` adds every amp
and effect once, the device settings, and an impulse response of its own. With Ctrl+C it puts everything back
first. If it loses the pedal, it writes nothing more and says which backup and slots to look at.

Every slot that is put back is copied first, so a run makes dozens of backups. If the server only keeps some of its
backups, older ones would go for that. So the tests stop right away then, except with `--only look`. To run them all the
same, stop that server, copy the program and `line6-data` to an empty folder, and start the program there. Copy them,
and do not link to them: through a link, the program would use the folder of the other server. In its own folder, it
begins without any backups, favorites or remote storage, and leaves those of the other one alone. Delete the folder
afterwards, but only once all 128 slots are as they were, as the backups of that run are in it.

The tests cannot give a passcode. Started without `--listen`, the program asks for none, and the tests then have to run
on the same computer.

`--only offline` sends offline edits to the two slots, as an app does. It looks whether only what was changed is
different, also in a snapshot that did not play, and whether the server asks and refuses when it should. Start the
server with `--try-offline-edits` for this. It makes some more backups of all presets, and one of each slot that an edit
replaces. Turning a knob on the pedal while an edit is being written is not part of it.

If the server also has `--try-offline-blocks`, the pedal builds presets in this group too: a new one, and some with
blocks that were added, changed for others, moved or removed. One has more amps than the pedal has processing power for,
and has to be refused. This needs a third blank slot, where the pedal builds them and nothing is stored. Without that
option, the group only checks that a preset with other blocks is refused.

To only measure how long the pedal takes, add `--only speed`, to the plan and to the run. It switches, turns, moves
and undoes one thing at a time, and shows the middle and the longest time of each. It also taps quickly, 150 ms apart,
and checks that the last tap wins. The times go from sending to the first answer that shows it, so they have the
network and the server in them.

`--only hand` is for a real phone. It says step by step what to do on it: tap, drag, type, turn it, lock it, and
switch off its Wi-Fi. It watches on the pedal whether that worked, and asks about what only eyes and ears can tell.
Answer `y`, `n` or `s` (skip) at the computer, so start it in a window of your own: with no keyboard, every step is
skipped. Use the https address, as the screen only stays on there. It takes about 25 minutes.

`--only alike --keep real.json` is to see whether the pretend pedals of the tests are like the real one. It does a
fixed list of about 400 things in the two blank slots, and writes down in `real.json` what the pedal says to each: the
sound, the words of a refusal, what comes first and how long it takes. Only what the list built itself is written
down, and no preset of yours, no name, serial number or address. Look at the file all the same before you give it to
anybody. An existing file is never written over. Then this compares it, without a pedal:

    FIREWALKER_REAL=/path/to/real.json cargo test --test rehearsal alike -- --ignored --nocapture

That does the same list with `--simulate` and with the pretend XL in `tests/fake`, and says in words where each of
them is different from the real one. It lists what may differ and why, and what it did not compare. Anything else makes
it fail. Without a file it compares the two pretend ones with each other, and fails if they differ in a way that is not
listed in `KNOWN` in `tests/real/compare.mjs`. To compare files that are there already:

    node tests/real/compare.mjs real.json another.json

`cargo test --test rehearsal -- --ignored` tries this set on the pretend XL. It takes a few minutes, and GitHub does it
every time.

## Before a change to what people see

- Look at it at 320, 393, 820 and 1180 wide, in a dark palette and in a light one. `node tools/screenshots.mjs` takes
  the pictures of the README and the manual again, writes who took the photos in them to `docs/photo-credits.md`, and
  shows how to take other pictures. Take them with the sample set, never with Line 6's drawings.
- Try it with the longest names, with an empty list, and while only viewing.
- Use it by touch and by keyboard alone. Everything that can be tapped is at least 44 px high.
- Read the words aloud. If they sound like a computer, write them again.
- Whatever loses something asks first, and says what is lost.

## Names of gear

`real-names.json` says what each model is based on, one to a line. Change a name there, never in `line6-data/`. Use the
plain name of the maker and the model, and leave it empty when in doubt.

## Releases

A release is a tag such as `v1.0.0` on a commit of `main` whose checks have passed, with a few plain words on what is
new and four files from that run: `firewalker-pi-64bit.tar.gz`, `firewalker-pi-32bit.tar.gz`, `SHA256SUMS-64bit` and
`SHA256SUMS-32bit`. An update from the app looks for them by these names, so all four have to be there when it is
published.

Numbers follow [semantic versioning](https://semver.org): the first goes up when something that people have stops
working as it did (kept files, the settings of the server, its addresses), the second for something new, the third for
repairs. The version in `Cargo.toml` and `Cargo.lock` goes up before the release, and `CHANGELOG.md` gets every change
since the last one.

Before each: nothing of Line 6's is in the repository or in the file for the Pi, every photo has its license written
down, and `THIRD-PARTY-LICENSES` is up to date.

## Technologies

| Part | Made with |
|---|---|
| Server | [Rust](https://www.rust-lang.org), with [axum](https://github.com/tokio-rs/axum) and [Tokio](https://tokio.rs) |
| USB | `hx-usb`, `hx-proto` and `hx-catalog` from [tonepush](https://github.com/crmne/tonepush) |
| App | HTML, CSS and JavaScript, with no framework and no build step |
| Between them | JSON over a WebSocket |
| Tests | `cargo test`, Node's test runner driving Chrome or Edge, and Python's `unittest` |
| Checks on every pull request | GitHub Actions |

## How it fits together

| File | Job |
|---|---|
| `src/main.rs` | Starts the server, with the options that it was given |
| `src/device.rs` | What the app needs from a pedal: the `Device` trait and its data |
| `src/xl.rs` | What is so on an HX Stomp XL and may be otherwise on another HX pedal |
| `src/sim.rs` | A pretend HX Stomp XL |
| `src/pedal/` | The real pedal, over USB: `link.rs` has every request it is sent |
| `build.rs` | Puts the app's script together from `web/app/`, and the version and commit it was built from on the start page |
| `src/backup.rs` | Copies of what is on the pedal, as files, and reading them back |
| `src/files.rs` | Presets and setlists as HX Edit's files: writing and reading them |
| `src/exchange.rs` | Sends those files to the phone, and takes them from it |
| `src/releases.rs` | Looks for a newer version of the app, and asks `pi/update.py` to install it or to check the files |
| `src/my_gear.rs` | Your own names, notes and photos |
| `src/firmware.rs` | Looks up the newest firmware on Line 6's website, with the program `curl` |
| `src/responses.rs` | Turns a sound file into what the pedal keeps as an impulse response |
| `src/settings.rs` | The pedal's own settings that the app shows, with their numbers and choices |
| `src/remote/` | Copies what the server keeps to S3, brings it back or only tries that, lists and deletes the ideas there, keeps the key |
| `src/s3.rs` | Puts files in S3, lists, fetches and removes them, with the program `curl` |
| `src/favorites.rs` | Starred presets, kept in `favorites.json` |
| `src/notes.rs` | Notes about presets, kept in `notes.json` |
| `src/kept_blocks.rs` | Amps and effects that somebody kept with their knobs, in `blocks.json` |
| `src/setlists.rs` | Set lists: songs in order, each with the slot of its preset, in `setlists.json` |
| `src/tracks/` | Backing tracks: takes in songs, keeps them, and plays them through the pedal at any tempo |
| `src/ideas/` | Ideas: records the finished sound and the guitar alone, keeps both as WAV files, and sends them to the phone |
| `src/tuner.rs`, `src/pitch.rs`, `src/strobe.rs`, `src/mute.rs` | The tuner: listens to the string, finds its note, compares the two for the strobe, and mutes the pedal |
| `src/card.rs` | The pedal as a sound card, and whether the tuner, a track or a recording has it |
| `src/calm.rs` | Slows a Raspberry Pi 3 down while a track plays or an idea is recorded, so that less of the sound is lost |
| `src/wifi.rs` | Shows which Wi-Fi the Raspberry Pi is on, and asks `pi/wifi.sh` for another |
| `src/keeping.rs` | Writes small files so that a power cut does not leave half of one, and puts aside those that can no longer be read |
| `src/log.rs` | What the server prints, and how much of it |
| `src/passcode.rs` | The passcode that lets phones in |
| `src/undo.rs` | Remembers the changes to the preset that is playing, to undo and redo them |
| `src/assignments.rs` | What footswitches, expression pedals, MIDI and snapshots do in a preset |
| `src/edits.rs` | Works out whether the loaded preset has unsaved changes |
| `src/unsaved.rs` | The file with unsaved changes, for after the pedal was switched off |
| `src/line6.rs` | Takes in Line 6's files from the browser of the computer with HX Edit, while there are none |
| `src/fingerprint.rs` | A short text for the version of a preset, to tell later whether its slot has changed |
| `src/offline_edits.rs` | Takes offline edits from an app, and answers what became of each |
| `src/new_blocks.rs` | What each block is like when it has just been added, for apps that add them offline |
| `src/ways.rs` | How values are written, as rules that the page can follow without the server |
| `src/models.rs` | Real names, controls, units and pictures, read from `line6-data/` |
| `src/engine.rs` | Owns the pedal on one thread, queues commands, publishes the latest state |
| `src/web.rs` | Serves `web/` and the live WebSocket at `/live` |
| `src/usage/` | Measures the processor and the memory once a minute, keeps the last day, week and month in `usage.dat`, which never grows, and tells everything else about the computer |
| `src/connections.rs` | Limits what any one device can take up of the server |
| `src/ready.rs` | Answers that stay the same, made ready once for all phones |
| `docs/` | How to [build it](building.md) and work on it, how the [code](style-code.md) is written, how the [app](style-app.md) looks and talks, and what is known about the [pedal](pedal.md) |
| `sample-data/` | A small practice set of amps and effects, for `--simulate` and the tests |
| `backing-tracks/` | Three drum tracks to play along with |
| `photos/` | Photos of gear by others, each with its own license |
| `drawings/` | This project's own drawings of gear without a photo |
| `tools/` | Scripts for Line 6's files, those drawings, the practice set, the drum tracks, the licenses of the libraries, the checksums of the package, and screenshots |
| `examples/` | The [server for testing other programs](#testing-another-program-with-it) |
| `tests/` | The tests. [Tests](#tests) says what each is for |
| `pi/` | What installs it on a Raspberry Pi |
| `web/` | The phone app: plain HTML, CSS and JavaScript, built into the server. `web/app/` has a file for each page, and `setup.html` asks for Line 6's files |

Choices made with the real pedal in mind:

- One thread owns the pedal, because it serves one session at a time.
- A moving knob sends many values. Ones already out of date are skipped, so the
  pedal is not flooded.
- Every edit names the preset load it was made for. If the preset has changed
  since, the edit is refused.
- Values out of range are refused, not adjusted.
- Switching presets with unsaved changes is refused unless the person agreed.
- A save only goes to the slot the preset came from. It is read back and compared
  with what was playing.
- A block that was added or removed is read back, and so are the others. The pedal
  can say yes to a request and do nothing.
- The pedal has no request to move a block. The whole preset is sent back with the block
  in its new place, along with its footswitches and snapshots, and read again to check.
- It has none to move a preset either. Every slot from the old place to the new one is written again, the same
  way as a restore: all are copied to `backups/` first, and each is read back.
- A rename lasts at once, but leaves unsaved edits unsaved. It is only for the preset
  that is playing.
- Tempo is set through the pedal's own setting, not by writing the preset back.
- It never sends more at once than the pedal says it can take. Overrunning an HX Stomp's limit locks it up
  until its power is pulled. The pedal states the limit in every reply: a real XL
  on firmware 3.80 said 512 bytes, as an HX Stomp does. Going over it on purpose has not
  been tried.

The `hx-usb` crate (MIT) is not on crates.io, so `Cargo.toml` names a fixed commit.
