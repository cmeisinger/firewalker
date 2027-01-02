# What the server sends

This belongs to [the API](api.md), which says how to open `/live` and how commands are answered. Here is every message
from the server, with all its fields. Each message is whole: it replaces the last one of its `type`.

| `type` | What it has | When it comes, besides right after connecting |
|---|---|---|
| [`favorites`](#favorites) | The slots with a star | A star was given or taken away, or a preset was moved |
| [`notes`](#notes) | The notes about presets | A note was changed, or its preset moved or deleted |
| [`kept_blocks`](#kept_blocks) | Blocks that somebody kept with their knobs | One was kept or forgotten |
| [`setlists`](#setlists) | The set lists with their songs | Something in them changed, or a preset was moved |
| [`presets`](#presets) | The names of all slots | One of them changed |
| [`state`](#state) | The pedal and the preset that is playing | Anything in it changed, in the app or on the pedal |
| [`tracks`](#tracks) | The list of tracks | A track was added, changed or deleted |
| [`player`](#player) | What is playing | It began, stopped or went elsewhere, and about every second while it plays |
| [`ideas`](#ideas) | The list of ideas | One was recorded, renamed or deleted |
| [`recorder`](#recorder) | Whether an idea is being recorded | It began or ended, and every second in between |
| `tick` | Nothing | Every second |
| `accepted`, `error` | The [answer to a command](api.md#commands-and-their-answers) | After a command |

If much happens at once, the server can leave out what was replaced already. The last message of each `type` always
comes.

## The pedal

### `presets`

    { "type": "presets", "presets": [
        { "index": 0, "label": "01A", "name": "Full Rig", "unused": false },
        { "index": 4, "label": "02A", "name": "New Preset", "unused": true }, … ] }

All 128 slots, in their order:

| Field | Kind | What it is |
|---|---|---|
| `index` | Slot | The slot |
| `label` | Text | What the pedal calls the slot, unless its setting "Preset numbering" has it show the `index` instead. It is always like "01A" |
| `name` | Text | The name of the preset. A blank slot is called "New Preset", but so is a preset that nobody gave a name |
| `unused` | True or false | The slot is blank, as far as the server knows |

Without a pedal, the names are those from before, or the list is empty if there has been none yet.

### `state`

This is the longest one. Here it is with one of its blocks, and that with one of its knobs:

    { "type": "state",
      "device": "HX Stomp XL", "firmware": "3.80", "simulated": false, "read_only": false,
      "problem": null, "released": false, "unsaved": null,
      "epoch": 2, "preset": 0, "edited": false, "comparing": false, "can_undo": false, "can_redo": false,
      "version": null, "tries": [], "trying": null,
      "tempo": 120.0, "snapshot": 0, "snapshots": ["SNAPSHOT 1", "SNAPSHOT 2", "SNAPSHOT 3", "SNAPSHOT 4"],
      "blocks": [{ "id": 1, "part_of": null, "lane": 0, "position": 0,
        "name": "Minotaur", "based_on": "Klon Centaur", "model": "HD2_DistMinotaur", "number": 272,
        "picture": "klon-centaur.jpg", "drawing": "drive.png", "category": "drive", "enabled": true,
        "params": [{ "id": 0, "name": "Gain", "value": 0.42, "min": 0.0, "max": 1.0, "step": 0.01,
          "unit": "", "options": [], "text": "4.2" }, …] }, …],
      "spots": [{ "id": 7, "lane": 0, "position": 12 }], "fork": null,
      "assignments": [], "footswitches": [], "settings": {}, "responses": [],
      "backups": { "running": null, "restoring": null, "latest": null, "checked": null, "stopped": null,
        "problem": null, "restored": null, "version": 0, "dropped": 0 } }

The pedal:

| Field | Kind | What it is |
|---|---|---|
| `device` | Text | What the pedal is called |
| `firmware` | Text or `null` | The version of its firmware. `null` if it did not say |
| `simulated` | True or false | It is a pretend pedal, from `--simulate` |
| `read_only` | True or false | The server was started with `--view-only`, so it changes nothing on the pedal |
| `problem` | Text or `null` | What is wrong, for people. `null` if the pedal is there and its preset can be shown. Otherwise the rest of the `state` can be empty or old |
| `released` | True or false | Somebody disconnected the pedal with `set_connected`, so the server does not look for it |
| `unsaved` | See below, or `null` | Changes from before the pedal was last off. `bring_back` answers what to do with them |
| `settings` | See below | The pedal's own settings, as they were last read |
| `responses` | List | Its impulse responses, as they were last read: the `slot` of each, from 0, and its `name` |
| `backups` | [See below](#backups), or `null` | How backing up and restoring go. `null` if there is nothing to back up, as with `--simulate` |

`unsaved` has the `index` of the slot, the `name` of the preset, and the time at which the changes were `taken`.
`settings` has the `id` of each setting in [`/settings`](api-addresses.md#the-pedal-itself), as a text, and the place of
its choice there. It is empty if the pedal does not say:

    "unsaved": { "index": 3, "name": "Snapshots", "taken": 1798834102 }
    "settings": { "27": 0, "95": 0, "96": 1, "129": 0, "130": 8, "131": 9 }
    "responses": [{ "slot": 0, "name": "Big Room 4x12" }, { "slot": 2, "name": "Tight 2x12 Ribbon" }]

The preset that is playing:

| Field | Kind | What it is |
|---|---|---|
| `epoch` | Whole number | See [The epoch](api.md#the-epoch) |
| `preset` | Slot | The slot that it was loaded from |
| `edited` | True or false | It has changes that are not saved. It stays `true` while `comparing` |
| `comparing` | True or false | The saved version is playing for now, and the changes are kept aside. Changing, saving and undoing are refused until `compare` brings them back |
| `can_undo`, `can_redo` | True or false | Whether there is something for `undo` and `redo` |
| `version` | Text or `null` | The `id` of the earlier version that is playing, as it is in `/versions/{index}`. `null` if it is none, or was changed since |
| `tries` | List of whole numbers | The numbers of the tries that were kept |
| `trying` | Whole number or `null` | The one of them that is playing. `null` if it is none, or was changed since |
| `tempo` | Number | In beats per minute |
| `snapshot` | Whole number | The snapshot that is on, from 0 |
| `snapshots` | List of texts | The names of all |
| `blocks` | [List](#blocks-and-knobs) | The amps and effects |
| `spots` | List | The free places for a block. Each has an `id` for `add_block` and `move_block`, and a `lane` and `position` as a block has |
| `fork` | See below, or `null` | Where the two paths part and meet. `null` if there is one path |
| `assignments` | [List](#assignments-and-footswitches) | What switches blocks and moves knobs |
| `footswitches` | [List](#assignments-and-footswitches) | How the footswitches that do something behave |

`fork` has `split` and `join`, both as a `position`. The second path runs beside the main one from `split` on, and up
to the one before `join`:

    "fork": { "split": 0, "join": 4 }

### Blocks and knobs

They come in the same order as the sound goes through them, first those on the main path.

| Field of a block | Kind | What it is |
|---|---|---|
| `id` | Whole number | Its number in commands. It can be another one once the `epoch` went up |
| `part_of` | Whole number or `null` | The `id` of the amp that this cab shares a block with. Such a cab is switched, changed, moved and removed with its amp, not by itself. Its knobs can be turned |
| `lane` | 0 or 1 | 0 is the main path, and 1 the second one |
| `position` | Whole number | Its place in the path. There can be gaps |
| `name` | Text | What the pedal calls it |
| `based_on` | Text or `null` | The real amp or pedal that it imitates. `null` if there is none, or nobody knows |
| `model` | Text or `null` | The `id` in `/models/{id}`. `null` if it is not known |
| `number` | Whole number or `null` | The pedal's own number for the `model`, as in the `choices` of `/models`. Some models have one number for mono and one for stereo. `null` if it is not known. Servers up to 1.4.0 do not send it |
| `picture`, `drawing` | Text or `null` | Names for [`/pictures/{name}`](api-addresses.md#pictures): the best one there is, which can be a photo, and Line 6's own |
| `category` | Text | "dynamics", "drive", "amp", "preamp", "cab", "eq", "modulation", "delay", "reverb", "wah", "pitch", "filter", "ir" (an impulse response), "volume", "send", "looper" or "other" |
| `enabled` | True or false | Whether it is on, in the snapshot that is playing |
| `params` | List | Its knobs |

| Field of a knob | Kind | What it is |
|---|---|---|
| `id` | Whole number | Its number in commands, only unique in its block |
| `name` | Text | What the pedal calls it |
| `value` | Number | Where it is |
| `min`, `max` | Number | How far it goes. A value outside of these is refused |
| `step` | Number | By how much a good control changes it at a time. Values in between are taken too |
| `unit` | Text | "Hz", or empty |
| `options` | List of texts | If it is not empty, the knob is a choice, and the value is the place in this list, from 0 on |
| `text` | Text or `null` | The value as the pedal writes it, such as "4.2" for 0.42. With `null`, show the value and the `unit` |

### Assignments and footswitches

Each of the `assignments` is something that switches a block or moves a knob:

    "assignments": [
      { "block": 1, "param": null, "controller": { "kind": "footswitch", "number": 1 }, "travel": null },
      { "block": 0, "param": 0, "controller": { "kind": "pedal", "number": 1 },
        "travel": { "min": 0.0, "max": 1.0, "min_text": "0.0", "max_text": "10.0" } }]

| Field | Kind | What it is |
|---|---|---|
| `block` | Whole number | The `id` of the block |
| `param` | Whole number or `null` | The `id` of the knob. `null` if it switches the block on and off |
| `controller` | Object | What does it. `kind` is "pedal", "footswitch", "midi" or "snapshots", and all but the last have a `number`, as in [the command](api.md#the-preset-that-is-playing) `assign_control` |
| `travel` | Object or `null` | From where to where it moves the knob. `min` and `max` are values of the knob, and `min_text` and `max_text` are how the pedal writes them, or `null`. `min` can be the higher one. `travel` is `null` for a switch and for snapshots |

`footswitches` has those that do something in this preset:

    "footswitches": [{ "number": 3, "name": "Lead", "momentary": true, "color": 2 }]

| Field | Kind | What it is |
|---|---|---|
| `number` | 1 to 8 | Which one it is |
| `name` | Text or `null` | Its own name, of 1 to 16 plain letters, numbers and signs. `null` if it is called what it does |
| `momentary` | True or false | It only works while it is held down |
| `color` | 0 to 11 | The color of its ring: 0 the same as the block, 1 white, 2 red, 3 dark orange, 4 light orange, 5 yellow, 6 green, 7 turquoise, 8 blue, 9 violet, 10 pink, 11 off |

### `backups`

This is a part of the `state`. [When it has ended](api.md#when-it-has-ended) says how to wait for something with it.

| Field | Kind | What it is |
|---|---|---|
| `running` | 0 to 100, or `null` | How far a backup is, in percent. `null` if none is being made. Those that the server makes by itself are not shown |
| `restoring` | 0 to 100, or `null` | The same for restoring, importing, moving, copying and putting on impulse responses |
| `latest` | Time or `null` | When the last finished backup was made |
| `checked` | Time or `null` | When the server last looked by itself and found nothing new |
| `version` | Whole number | Goes up when something that somebody asked for has ended, well or not, when there is another backup, and when old backups or versions were deleted. So ask for `/backups` and `/versions/{index}` again then. Saving a preset adds an earlier version without this, so ask after that too. It begins again when the server restarts |
| `problem` | Text or `null` | What went wrong the last time, for people. `null` again once the next one begins |
| `restored` | Text or `null` | How the last restore, import, move or copy went, for people, if it went well |
| `stopped` | Text or `null` | Why there was no automatic backup for days |
| `dropped` | Whole number | How often changes that were not saved were let go of and kept among the earlier versions |

## What the server keeps

These are the same for everybody who uses the server. [The commands](api.md#what-the-server-keeps) for them say how long
names can be, and how many there can be.

### `favorites`

    { "type": "favorites", "presets": [4, 12] }

`presets` has the slots with a star, from low to high.

### `notes`

    { "type": "notes", "notes": { "4": "For the second song" } }

`notes` has the slots that have a note, as text, and the note of each.

### `kept_blocks`

    { "type": "kept_blocks", "blocks": [
        { "name": "My drive", "gear": "Red Squeeze", "category": "dynamics", "cab": null,
          "knobs": [{ "id": 0, "name": "Sensitivity", "value": 0.5, "on_cab": false }] }] }

| Field | Kind | What it is |
|---|---|---|
| `name` | Text | What somebody called it. No other one has the same |
| `gear` | Text | The `name` of the amp or effect, as in `/models` |
| `category` | Text | Its `category`, as a block has it. `/models` calls that `kind` |
| `cab` | Text or `null` | The `model` of the cab that shares the block. An app sends it as `paired` to `add_block` |
| `knobs` | List | Where the knobs are. Each has the `id`, `name` and `value` of the knob, and `on_cab`, which is `true` if the knob is on the cab |

To put it in a preset, look in `/models` for the one with this `name` and `kind`, take the numbers out of its `choices`,
and send them with the `knobs`. A knob that is no longer there is left out.

### `setlists`

    { "type": "setlists", "setlists": [
        { "id": 1798834037992, "name": "Friday", "songs": [{ "id": 1798834038144, "name": "", "preset": 2 }] }] }

| Field | Kind | What it is |
|---|---|---|
| `id` | Whole number | The number of the set list or the song, for commands. It can be longer than 32 bits hold |
| `name` | Text | What it is called. That of a song can be empty: then show the name of the preset |
| `songs` | List | The songs in the order they are played |
| `preset` | Slot | The slot that the song is played with |

## Tracks, ideas and what plays

### `tracks`

    { "type": "tracks", "may_play": true, "stereo": false, "tracks": [
        { "id": "62b1bfc1536b48ec", "name": "Slow blues.wav", "seconds": 12.0, "bytes": 1152044,
          "volume": 30, "tempo": 100, "loop": [2.0, 6.0], "preset": 4, "trainer": { "from": 70, "step": 5 } }] }

| Field | Kind | What it is |
|---|---|---|
| `may_play` | True or false | `false` if the server was started with `--view-only`, and plays nothing |
| `stereo` | True or false | Left and right stay apart. Otherwise both sides get everything |
| `tracks` | List | All tracks, each with the fields below |
| `id` | Text | The track, for commands |
| `name` | Text | What it is called |
| `seconds` | Number | How long it is at its own tempo |
| `bytes` | Whole number | How large the file is |
| `volume` | 0 to 100 | How loud it plays |
| `tempo` | 50 to 120 | How fast it plays, in percent |
| `loop` | Two numbers or `null` | The part that is repeated, from one second to another |
| `preset` | Slot, or missing | The slot that it is played with |
| `trainer` | Object, or missing | The loop begins at the tempo `from`, and gets faster by `step` each time, until it is at `tempo` |

### `player`

    { "type": "player", "id": "62b1bfc1536b48ec", "playing": true, "at": 0.68, "tempo": 100.0, "problem": null }

| Field | Kind | What it is |
|---|---|---|
| `id` | Text or `null` | The track or the idea that is on. With `null` there is none, and `at` and `tempo` mean nothing |
| `playing` | True or false | It plays. Otherwise it is paused |
| `at` | Number | Where it is, in seconds of the track at its own tempo |
| `tempo` | Number or `null` | How fast it plays right now, in percent. With a trainer, that changes |
| `problem` | Text or `null` | Why it does not play, for people |

To show the place between two messages, count on from `at`. At a `tempo` of 50, it goes on by half a second each second.

### `ideas`

    { "type": "ideas", "ideas": [
        { "id": "368e4964b511d89a", "made": 1798834031, "preset": "01A Glass Morning", "name": null,
          "seconds": 1.82 }] }

| Field | Kind | What it is |
|---|---|---|
| `id` | Text | The idea, for commands and for [its two files](api-addresses.md#tracks-and-ideas) |
| `made` | Time | When it was begun |
| `preset` | Text | The slot and name of the preset in words, as `record_idea` had it |
| `name` | Text or `null` | What somebody called it. With `null`, show `preset` and `made` |
| `seconds` | Number | How long it is |

One that is still being recorded is not in the list.

### `recorder`

    { "type": "recorder", "is_on": true, "seconds": 1, "is_kept": null, "problem": null }

| Field | Kind | What it is |
|---|---|---|
| `is_on` | True or false | An idea is being recorded, or is about to be |
| `seconds` | Whole number or `null` | How long it is so far. `null` if nothing is heard yet, or nothing is recorded |
| `is_kept` | True, false or `null` | Whether the last recording is an idea now. `null` while one goes on, if there was none since the server started, or if it ended with a `problem` |
| `problem` | Text or `null` | Why the last one did not work, or ended by itself, for people. What was played until then can be in `ideas` all the same |
