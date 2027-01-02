# What the addresses answer

This belongs to [the API](api.md), which says how to connect and who may ask, and has
[a list of all addresses](api.md#all-addresses).

## What they have in common

- Answers are JSON, unless it says otherwise.
- What is in braces is part of the address. `{index}` is a slot, from 0 to 127. An `id` can have spaces and other signs.
  Write those as in every web address, such as `%20` for a space.
- What is sent as JSON needs `Content-Type: application/json`.
- An answer to `GET` with status 200 has an `ETag`, but for what is made anew each time, such as files. Send it along as
  `If-None-Match` the next time. If nothing has changed, the answer is 304 without a body, and the copy in the app is
  still good. That is worth it for `/models`, `/new-blocks`, `/own-presets` and `/photos`, which are large.
- Large answers come compressed with gzip, if the request has `Accept-Encoding: gzip`.
- One app can have up to 64 connections at the same time. One on which nothing moves for 10 seconds is closed.

Any address can have these. Further down, only other ones are named, and what they mean there:

| Status | What it means | What an app should do |
|---|---|---|
| 200 | Here is the answer | |
| 204 | It was done, and there is nothing to tell | |
| 304 | Nothing has changed since the `ETag` in the request | Use the copy |
| 400 | Something in the address or after the `?` is not one of the possible words or numbers, or the body is not JSON | Repair the app |
| 401 | The passcode is missing | Ask for [the passcode](api.md#the-passcode) |
| 403 | The server was called by a name that it does not know, by another page, or without `x-firewalker` where it is [needed](api.md#who-may-ask) | Repair the app, or start the server with `--name` |
| 404 | There is no such thing, or this server does not have it. Older servers answer with it to what is new | Hide what needs it |
| 413 | What was sent is too large | Say so |
| 415 | `Content-Type` is missing | Repair the app |
| 422 | It was refused | See below |

**With 422, look at the `Content-Type` of the answer.** If it is JSON, it is `{ "problem": "…" }`, in words for people:
show them. If it is plain text, a field is missing or of the wrong kind. That is a mistake in the app, and not for
people. So are the words that come with 400 and 415.

## Which server it is

| Address | Answer |
|---|---|
| `/api` | [Which API it has](api.md#whether-the-app-fits-the-server) |
| `/build` | Plain text, such as `4ab0b21`. It is another one after an update |
| `/uptime` | How long the computer has been on, in seconds, or `null` if it does not say. The server itself can have been started later |

## The tuner

`/tuner` is a WebSocket of its own. While one is open, the server listens to the pedal, and everybody hears the same
string. A track or a recording stops for that. So if `is_on` in [`recorder`](api-messages.md#recorder) is `true`, have
somebody agree before you open it. Your app may not know of a recording yet, such as right after the phone was locked.
So open `/tuner?unless_recording=true`: while the server records, it then refuses with 409, and the recording goes on.
If the server has no tuner, as the one to test with, opening it is answered with 404.

Messages come about 25 times a second while a string sounds, and have no `type`:

    { "hz": 81.46, "mute": "on", "problem": null,
      "strobe": { "note": 40, "ms": 960, "gained": [-0.5, -1.0, -2.0], "bright": [1.0, 1.0, 1.0] } }

| Field | Kind | What it is |
|---|---|---|
| `hz` | Number or `null` | How high the string sounds, in waves per second. `null` if none is played |
| `mute` | Text | "off", "on", "silent" if the pedal was silent already, so that nothing was done, or "failed" if it could not be muted |
| `problem` | Text or `null` | Why nothing can be heard at all, for people |
| `strobe` | Object or `null` | The same string for a strobe, which is more exact. It goes on for a moment after the string has rung out |
| `note` | Whole number | The note that it is compared with, as MIDI counts them. 69 is the A of 440 waves per second |
| `ms` | Whole number | When this was, in thousandths of a second of sound |
| `gained` | Three numbers | How many waves the string has gained on the note since the strobe began, one for each ring: the note itself, and one and two octaves above it. It gets less if the string is too low. So a ring turns by this, and stands still if the string is in tune |
| `bright` | Three numbers | How bright each ring is, from 0 to 1 |

To mute the pedal while tuning, or to hear it again, send one of these:

    { "mute": true }
    { "mute": false }

The pedal is muted for everybody, and heard again as soon as anybody who has the tuner open closes it. The server sends
a ping each second. An app that does not answer it for 4 seconds is taken for gone. Most libraries answer by themselves.

## Amps and effects

`GET /models` has everything that the pedal can have in a block, and microphones:

    [{ "id": "HD2_AmpWhoWatt100", "category": "Amp", "kind": "amp", "subtypes": ["Guitar"],
       "name": "WhoWatt 100", "based_on": "Hiwatt DR103 (bright channel)",
       "picture": "hiwatt-dr103.jpg", "drawing": "amp.png",
       "cab": "Hiwatt 4x12\" (Fane)", "cab_name": "4x12 WhoWatt 100",
       "choices": [{ "label": "With cab", "model": 44, "cab": 809 },
                   { "label": "Amp only", "model": 44, "cab": null }] }, …]

| Field | Kind | What it is |
|---|---|---|
| `id` | Text | The `{id}` in the two addresses below, and the `model` of a block in the `state` |
| `category`, `subtypes` | Text, list of texts | Where it is in HX Edit's list |
| `kind` | Text | The same as `category` of [a block](api-messages.md#blocks-and-knobs). Microphones have "other" |
| `name` | Text | What the pedal calls it |
| `based_on` | Text or `null` | The real one that it imitates |
| `picture`, `drawing` | Text or `null` | Names for [`/pictures/{name}`](#pictures), as in a block |
| `cab`, `cab_name` | Text or `null` | The cab that comes with an amp: the real one, and what the pedal calls it |
| `choices` | List | How it can be put in. The `label` is for people, and `model` and `cab` are the numbers for `add_block`, `change_block` and `put_in`. `cab` is `null` for none. The list is empty for what cannot be a block by itself, such as a microphone |

`GET /models/{id}` tells more about one:

    { "about": { "about": "A bright, chiming British amp with a tone stack of its own. …" },
      "options": [{ "name": "Drive", "note": "How much gain. Low is clean, and higher adds distortion and sustain.",
        "default": "5.0", "range": ["0.0", "10.0"], "choices": [] }, …] }

| Field | Kind | What it is |
|---|---|---|
| `about` | Object or `null` | In it are `about`, some words about it, and sometimes `users`, who is known for it, and `videos`, a list of ids of videos on YouTube |
| `options` | List | Its knobs, as the pedal writes their values |
| `name`, `note` | Text, text or `null` | What the knob is called, and what it does |
| `default` | Text | Where it starts |
| `range` | Two texts or `null` | The lowest and the highest value. `null` if it is a choice |
| `choices` | List of texts | What can be chosen. It is empty if it is no choice |

`GET /models/{id}/presets` tells which presets have it. Both answer with 404 if nothing has this `id`.

    { "slots": [0, 7], "unknown": 3 }

`slots` are those that have it, and `unknown` is the number of slots that the server has not read yet. Ask again
later if that is not 0. While a track plays or an idea is recorded, the server reads only the slot that is playing.

## Pictures

`GET /pictures/{name}` is the file, as JPEG, SVG or PNG. Keep it for a day. 404 means that there is none.

`GET /photos` tells who took the photos among them. **An app that shows photos has to show this too:**

    [{ "file": "arbiter-fuzzface.jpg", "gear": ["Arbiter Fuzz Face"], "title": "Dallas Arbiter Fuzz Face",
       "author": "sploshette", "license": "CC BY 2.0", "license_url": "https://creativecommons.org/licenses/by/2.0",
       "source": "https://commons.wikimedia.org/wiki/File:Dallas_Arbiter_Fuzz_Face.jpg",
       "changes": "resized", "shows": null }, …]

| Field | Kind | What it is |
|---|---|---|
| `file` | Text | The `{name}` of the picture |
| `gear` | List of texts | What it stands for, as in `based_on` |
| `title`, `author`, `source` | Text | What the photo is called, who took it, and the page that it is from |
| `license`, `license_url` | Text, text or `null` | Its license, and where that can be read |
| `changes` | Text | What was done to the photo |
| `shows` | Text or `null` | What is in the photo, if it is not quite the real one |

## The placeholder

`GET /placeholder` has 128 made-up presets, so that an app has something to show before it has seen a pedal. It needs no
pedal and no backup. `presets` is as in [that message](api-messages.md#presets), and `stored` as in
[`/own-presets`](api-offline.md#the-presets-of-the-newest-backup), but without `snapshot` and `is_damaged`. `state` is
as in [that message](api-messages.md#state), without `spots`, `firmware`, `settings` and `responses`. Their knobs are
made up too, so do not send them to a pedal.

## Saved and earlier versions

All of these need the header `x-firewalker`.

| Address | Answer |
|---|---|
| `/saved` | What the slot that is playing has saved. Compare it with the `state` to show what was changed |
| `/versions/{index}` | The list of earlier versions of a slot, the newest first |
| `/versions/{index}/{backup}` | Such a version, and what the slot has saved now. `{backup}` is its `id` in that list |
| `/tries/{number}` | One of the `tries` in the `state`, and what the slot that is playing has saved |

`/saved` has `tempo`, `snapshot`, `snapshots`, `blocks`, `fork`, `assignments` and `footswitches` as the
[`state`](api-messages.md#state) does, and one field more:

    "elsewhere": [{ "snapshot": 1, "switched": [[2, true]], "has_more": false }]

It has the other snapshots that are not as they are saved. `switched` has the `id` of each block that is switched
another way in it, and whether it is on. With `has_more`, something else is different in it, such as a knob.

`/versions/{index}` answers with a list:

    [{ "id": "01A Full Rig 2027-01-01 14.06.23.427.hxpreset", "taken": 1798833983, "name": "Full Rig",
       "unsaved": false }]

| Field | Kind | What it is |
|---|---|---|
| `id` | Text | Its name for `/versions/{index}/{backup}`, `hear_version` and `restore` |
| `taken` | Time | When it was copied |
| `name` | Text | What the preset was called |
| `unsaved` | True or false | It was never saved on the pedal, but kept by the server when somebody let go of changes, or as a try |

The last two addresses answer with `{ "now": {…}, "then": {…} }`. `now` is what is saved, and `then` the version or
the try, each with the fields of `/saved`.

404 comes with a sentence for people, as plain text: there is no such slot, version or try, the pedal is not connected,
or the server has a pretend pedal without backups.

## Backups

`GET /backups` is the list of them, the newest first:

    [{ "id": "2027-01-01 14.06.19 all presets", "taken": 1798833979, "replaced": false, "full": false,
       "automatic": false, "presets": 6, "slots": ["01A", "01B", …], "settings": 0, "responses": [], "favorites": [] }]

| Field | Kind | What it is |
|---|---|---|
| `id` | Text | Its name for `/backups/{id}` and `restore` |
| `taken` | Time | When it was made |
| `replaced` | True or false | It only has what was about to be replaced or deleted |
| `full` | True or false | It also has settings, impulse responses and favorite blocks |
| `automatic` | True or false | The server made it by itself. It goes away after about a month, but the newest one from before that stays |
| `presets` | Whole number | How many presets it has, without blank slots |
| `slots` | List of texts | The slots it covers, by their `label` |
| `settings` | Whole number | How many settings of the pedal it has |
| `responses`, `favorites` | Lists of texts | The names of its impulse responses, and of the pedal's own favorite blocks |

`GET /backups/{id}` tells what is in one, and answers with 404 if it is gone:

    [{ "index": 0, "label": "01A", "name": "Full Rig", "file": "01A Full Rig.hxpreset",
       "has_blocks": true, "has_sound": true }, …]

| Field | Kind | What it is |
|---|---|---|
| `index`, `label`, `name` | Slot, text, text | As in [`presets`](api-messages.md#presets) |
| `file` | Text or `null` | Its file in the folder of the backup. `null` for a slot that nobody has used |
| `has_blocks` | True or false, or missing | It has at least one block. Missing in older backups |
| `has_sound` | True or false | There is something in it to put back |

## How many backups are kept

Automatic backups go after about a month, but the newest one from before that stays. Somebody can also choose how many
backups are kept in all. `GET /most-backups` tells it, and `null` stands for all:

    { "most": 20 }

`POST /most-backups` changes it. It takes the same, with a number from 2 to 1000 or `null`, and answers with 204. **Old
ones over that number are deleted for good,** the oldest first. Only if more than half of the number were made for
sending offline edits, the oldest of those go before the others. So first ask `GET /most-backups/{most}`, show its
answer, and let the person confirm. It tells what would go:

    { "going": 12, "until": "2026-11-03T18:20:05" }

`going` is how many would go, and `until` when the newest one of these was made, by the server's clock and in its own
time zone, or `null` if none would. Always send `most`: if it is left out, that counts as `null`.

`POST` answers with 404 if the server has a pretend pedal. 422 says in words that the number cannot be chosen, or that
the server was started with `--view-only`.

## How many earlier versions are kept

The server keeps a copy of a preset before it saves over it, and of changes that were never saved. Somebody can choose
how many of these are kept for each slot. `GET /most-versions` tells it:

    { "most": 10, "chosen": true }

| Field | Kind | What it is |
|---|---|---|
| `most` | Whole number or `null` | How many are kept for each slot, or `null` for all. Without a choice it is 10 |
| `chosen` | True or false | `false` if some slots have more than `most`, and nobody said yet whether those may go. **Nothing is deleted then.** Ask the person, and offer `most` and to keep all. It is also `false` while old versions come back from S3, and if the server cannot read what was chosen. `true` does not mean that somebody chose: it is also `true` as long as no slot has too many, other than by what the server itself just added. Older copies of a sound that is there again do not count for this |

`POST /most-versions` changes it. It takes `{ "most": 20 }`, with a number from 1 to 1000 or `null`, and answers with
204. **Old ones over that number are then deleted for good,** and some can be the only copy of a sound. So first ask
`GET /most-versions/{most}`, show its answer, and let the person confirm. It tells what would go:

    { "going": 42, "presets": 3, "until": "2026-12-30T18:20:05" }

`going` is how many would go, `presets` of how many slots, and `until` when the newest one of these was kept, by the
server's clock and in its own time zone, or `null` if none would. If `going` is 0, there is nothing to confirm.

They go as soon as nothing is being backed up or restored. Those of the slot that is playing stay until another preset
is loaded, if somebody listened to a version or kept a try. `version` in [`backups`](api-messages.md#backups) goes up
when some went.

`/versions/{index}` can list more than `most`, as it also has the versions in backups. What was copied to S3 stays
there. After a restore from S3, `chosen` can be `false` again. While old versions are coming back, `POST` refuses every
number with 422 and says so. Only `null` is taken then.

`POST` answers with 404 if the server has a pretend pedal, and `GET` then says that all are kept. 422 says in words that
the number cannot be chosen now or at all, or that the server was started with `--view-only`. Without `most`, `POST` is
refused with 422 too. Servers whose [`version`](api.md#whether-the-app-fits-the-server) is below 4 do not have these
addresses.

## Files

Two addresses give presets as files that HX Edit can open, too. Both need the header `x-firewalker`.

| Address | Answer |
|---|---|
| `GET /presets/{index}` | What is saved in this slot, as a preset file (`.hlx`) |
| `GET /setlist` | All 128 slots, as a setlist file (`.hls`). It takes a while, and blanks come first to keep the connection open |

The status is 200, and `Content-Disposition` has a name for the file. 409 comes with a `{ "problem": "…" }` for people:
the slot is blank, there is no such slot, no pedal, or only a pretend one. **`/setlist` can also fail after the answer
began.** Then the file is `{ "problem": "…" }` after the blanks, with status 200. So read the first field before saving
it.

Two addresses take files. Nothing goes to the pedal until [the command that follows](api.md#files-for-the-pedal). The
file is the whole body, and needs no `Content-Type`.

| Address | What it takes | Answer |
|---|---|---|
| `POST /files` | A preset file or a setlist file, of up to 4 MB | What is in it, see below |
| `POST /responses?side=mix` | A sound file (`.wav`) with an impulse response, in mono or stereo, of up to 4 MB. `side` is "left", "right" or "mix", and says what to take of a stereo one. It is always needed | `{ "id": 1, "is_stereo": true }`. `id` is the `file` for `install_responses`, and `is_stereo` says whether the file had two sides |

`/files` answers with this:

    { "id": 1, "name": "Full Rig", "is_setlist": false, "presets": [
        { "name": "Full Rig", "is_empty": false, "is_exact": true, "notes": [],
          "blocks": [{ "name": "Minotaur", "based_on": "Klon Centaur" }, …] }] }

| Field | Kind | What it is |
|---|---|---|
| `id` | Whole number | The `file` for `import` |
| `name` | Text | What the file calls itself |
| `is_setlist` | True or false | It has a whole setlist |
| `presets` | List | What is in it. The place in this list, from 0, is the `preset` for `import` |
| `is_empty` | True or false | It is a blank slot |
| `is_exact` | True or false | It comes in as it was. Otherwise it is built anew from its blocks |
| `blocks` | List | The `name` of each, and the real one that it is `based_on`, or `null` |
| `notes` | List of texts | What cannot be brought in, for people. Show it before importing |

| Status | What it means |
|---|---|
| 409 | Line 6's files are missing. The `problem` says so |
| 413 | It is larger than 4 MB, or did not arrive in full |
| 422 | It is not such a file, is damaged, or is silent. The `problem` says which |
| 429 | Another file is being read. Send it again in a moment |

## The pedal itself

`GET /settings` has the settings of the pedal that an app can change. What they are set to is in `settings` of the
[`state`](api-messages.md#state), and `set_setting` changes them:

    [{ "id": 95, "page": "settings", "name": "EXP/FS Tip",
       "note": "What is on the tip of the EXP/FS jack: an expression pedal or a footswitch.",
       "choices": ["EXP 1", "FS4"] }, …]

| Field | Kind | What it is |
|---|---|---|
| `id` | Whole number | The `setting` for `set_setting` |
| `page` | Text | "settings" or "preferences": where it is on the page of the web app |
| `name`, `note` | Text | What the pedal calls it, and what it does |
| `choices` | List of texts | What can be chosen. The value is the place in this list, from 0 |

`GET /firmware` tells which firmware is the newest for the pedal. The server goes online for it, at most once an hour,
so the answer can take a while:

    { "version": "3.80.0", "released": "2024-11-19" }

`released` is a day, or `null`. If it could not be found out, the answer is `{ "problem": "…" }` with status 200, for
people. What the pedal has is `firmware` in the `state`, such as "3.80". Compare the two number by number, not as texts:
3.80 and 3.80.0 are the same.

## Tracks and ideas

An app sends a track in parts, so that it can go on after a lost connection:

1. `POST /tracks` with the name and the size of the file in bytes, such as
   `{ "name": "Slow blues.wav", "size": 1152044 }`. The answer is `{ "id": "62b1bfc1536b48ec" }`.
2. `POST /tracks/{id}/{at}` with a part of the file as the body, of up to 1 MB (1,048,576 bytes). `{at}` is the place
   where it begins, and 0 for the first one. It needs no `Content-Type`.
3. Look at the answer, and send the next part until `is_done` comes:

| Answer | What to do |
|---|---|
| `{ "at": 1000000 }` | Send what begins at this place. It is not always where the last part ended |
| `{ "is_checking": true }` | The file is all there, and the server looks whether it can be played. Send the same part again |
| `{ "is_done": true }` | The track is in the list |

If a part gets no answer, send it again. A track can have 200 MB and last 15 minutes, and all together can have 5 GB. Up
to four can be on their way at once. What stands still for 2 minutes is forgotten.

| Status | What it means |
|---|---|
| 403 | The `Origin` is that of another page |
| 404 | The server has no tracks |
| 413 | The part is larger than 1 MB, or did not arrive in full. Send it again |
| 422 | The `problem` says why: the file is empty, too large, no sound or was forgotten. Begin again from `POST /tracks`, if at all |
| 503 | The server is busy. Send the part again in a moment |

`GET /ideas/{id}/{which}` is an idea as a sound file (`audio/wav`). `{which}` is one of these:

| `{which}` | What it has |
|---|---|
| `sound` | The finished sound, in stereo with 16 bits |
| `guitar` | The guitar alone, as it went into the pedal, in mono with 24 bits |

Both have 48,000 samples a second. All ideas together can have 5 GB, and there can be 1000. 404 means that the idea is
gone, or that the server has no ideas.

## The copy in S3

The server can copy its backups, stars, notes, kept blocks, set lists, tracks and ideas to a bucket in Amazon's S3, or a
storage like it, and bring them back from there. `GET /remote` tells how that is set up, and how it goes. Every `POST`
to the addresses in the second table answers with the same:

    { "enabled": true, "bucket": "my-pedal", "region": "us-east-1", "folder": "stomp", "has_keys": true,
      "key_id": "…", "endpoint": null, "can_copy": true, "has_setup": true, "left_out": [], "unread": [],
      "copying": false, "waiting": 0, "copied": 214, "last": 1798834110, "problem": null, "stopped": false,
      "may_not_delete": false, "restoring": false, "restored": null, "restore_problem": null }

| Field | Kind | What it is |
|---|---|---|
| `enabled` | True or false | New things are copied |
| `bucket`, `region`, `folder` | Text | Where to. They are empty if nobody has chosen |
| `has_keys` | True or false | The server has a key |
| `key_id` | Text or `null` | The ID of a key that was typed in by an app. `null` for one that the server found by itself |
| `endpoint` | Text or `null` | Where the storage is, if it is not Amazon's |
| `can_copy` | True or false | The server keeps something that can be copied. With a pretend pedal, it does not |
| `has_setup` | True or false | How the Raspberry Pi is set up is copied too |
| `left_out`, `unread` | Lists of texts | Files of that setup which are not copied: those that seem to have a key or a password in them, and those that cannot be read or are too large |
| `copying`, `restoring` | True or false | It is doing that now |
| `waiting`, `copied` | Whole numbers | How many files still have to go, and how many are there. While `restoring`, `waiting` is how many still have to come. If it is not 0, `copying` and `restoring` are `false`, and there is no `problem`, they wait until nothing plays or is recorded |
| `last` | Time or `null` | When something was last copied |
| `problem` | Text or `null` | Why copying does not work, for people |
| `stopped` | True or false | The problem has lasted for a day |
| `may_not_delete` | True or false | Old backups stay there, as the key may not delete |
| `restored` | Whole number or `null` | How many files the last restore brought back |
| `restore_problem` | Text or `null` | Why that did not work, for people |

| Address | What it takes | What it does |
|---|---|---|
| `POST /remote` | `enabled`, `bucket`, `region` and `folder`, all four. `bucket` can also begin with `arn:aws:s3:::` | Saves where to copy to |
| `POST /remote/keys` | `id` and `secret` | Saves a key. With both empty, it takes the key away. No answer ever has the secret |
| `POST /remote/copy` | Nothing | Copies now, without waiting |
| `POST /remote/restore` | Nothing | Brings back what the server does not have. It goes on after the answer, so look at `restoring` |

422 comes with a `problem` for people, such as a bucket that cannot be called that.

### The ideas in S3

These came with version 2 of the API. While copying is on, each idea goes there by itself. Looking, bringing back and
deleting also work while it is off, as long as there are a bucket and a key. If something goes wrong, the answer is 422
with a `problem` for people. It also is if four phones are asking S3 already. Try again in a moment then.

| Address | What it gives |
|---|---|
| `GET /remote/ideas/known` | What the server copied, by its own record. This is quick, as it does not ask S3 |
| `GET /remote/ideas` | What is there now, the newest first. This asks S3, and can take some seconds. It needs the header `x-firewalker` |
| `GET /remote/ideas/{id}` | Whether S3 really has that idea. It needs the header `x-firewalker` too |
| `POST /remote/ideas/restore` | Takes the `id`, and brings that idea back to the server. The answer is 204 before it has come, and also if the server has it already |
| `POST /remote/ideas/delete` | Takes the `id`, and deletes that idea there. The answer is 204, also if it was not there |

`GET /remote/ideas/known` answers with:

    { "can_look": true, "is_copying": true, "whole": ["62b1bfc1536b48ec"], "not_copied": [], "partly": [],
      "coming": [], "problem": null }

`can_look` is `false` without a bucket or a key, and with a pretend pedal. `is_copying` says whether new ideas are
copied by themselves. That takes a few minutes, and waits while something plays or is recorded. `is_copying` is `false`
while copying is off or does not work. `whole` has the ids of the ideas that were copied, and `partly` those of which
only some files have arrived. `not_copied` has those that somebody deleted only from S3. They are not copied again.
`coming` has those that are on their way back to the server, and `problem` says for people why one of them did not come,
until you ask for another.

`GET /remote/ideas` answers with:

    { "ideas": [{ "id": "62b1bfc1536b48ec", "has_sound": true, "has_guitar": true, "bytes": 20832168, "is_here": true,
      "about": { "id": "62b1bfc1536b48ec", "made": 1798834110, "preset": "01A Glass Morning", "name": "Riff",
      "seconds": 62.0 } }] }

`about` is like an entry in the list of `ideas`, or `null` if the file that says so is missing there or damaged. `bytes`
is the size of all its files together. `is_here` says whether the server has the idea, too.

An idea cannot be downloaded straight from S3. Bring it back first, and ask `/remote/ideas/known` until it is no longer
in `coming`. That can take long, as it waits while something plays or is recorded. The idea is then in the list of
`ideas`, and can be downloaded like any other. If it is not, look at `problem`.

`GET /remote/ideas/{id}` answers with:

    { "is_there": true, "is_whole": true }

`is_there` says whether S3 has any of its files, and `is_whole` whether it has all that the server has. While the server
is deleting them there, `is_whole` is `false`. Ask this before you let somebody delete an idea from the server only.
What the server copied can be gone: another server or somebody at Amazon may have deleted it. If copying is on, the
server then copies it again.

`delete_idea` deletes an idea from the server only, and `POST /remote/ideas/delete` only from S3. An idea that was
deleted there and is still on the server is not copied again. To delete both, begin with S3: if that goes wrong, the
idea is still on the server, and you can try again.

## Updates

`GET /update` tells which version the server has, and what came of looking for a newer one:

    { "version": "1.3.0", "build": "48af059", "can_check": true, "can_install": true,
      "newest": { "version": "1.4.0", "notes": "…", "page": "https://…", "is_newer": true },
      "work": null, "check": null }

| Field | Kind | What it is |
|---|---|---|
| `version`, `build` | Text | What runs now |
| `newest` | Object or `null` | The newest release: its `version`, what is new as `notes`, its `page`, and whether it `is_newer`. `null` if nobody knows yet. `GET` also has the server look for it, so ask again after a moment |
| `can_check`, `can_install` | True or false | Whether this server can compare its files, and install an update. Both need a Raspberry Pi with the ready-made package |
| `work` | Object or `null` | The last update. `state` is "working", "done", "failed", or "back" if the version before was put back. It also has the `version`, the time `at`, and sometimes `words` for people |
| `check` | Object or `null` | The last comparison of the installed files with their checksums |

`check` has the time `at` which it was made, the `version`, how many `files` there were, and how the list of checksums
compares with the `published` one: "same", "other", "none" or "unknown". Four lists have names of files: `changed`,
`missing`, `unknown`, which are not from Firewalker, and `rights`, which others than root could change. All are empty if
everything is as it should be.

`POST /update` takes one of these, and answers with 204:

| Body | What it does |
|---|---|
| `{ "to": "look" }` | Looks now for a newer version. It is in `newest` after the answer |
| `{ "to": "check" }` | Compares the files. The result comes in `check` |
| `{ "to": "install", "version": "1.4.0" }` | Installs this version. That takes a minute or two, restarts the server, and ends all connections. Ask for `/update` again once it is back, and look at `work` |

| Status | What it means |
|---|---|
| 403 | The `Origin` is that of another page |
| 404 | The server has no updates |
| 422 | The `problem` says why not: there is no newer version, something is being backed up or restored, or this server cannot do it |

## Wi-Fi

A Raspberry Pi can have a Wi-Fi of its own, for where there is none. `GET /wifi` tells how things are:

    { "now": "own", "home": "Home", "own": "Firewalker", "busy": false, "no_home": false,
      "joined": "Cafe", "address": "192.0.2.17", "failed": null,
      "near": [{ "name": "Cafe", "signal": 55, "lock": "open" }, …] }

| Field | Kind | What it is |
|---|---|---|
| `now` | Text or `null` | "home" or "own". `null` while it changes, or if it is on neither |
| `home` | Text or `null` | What the Wi-Fi at home is called |
| `own` | Text or `null` | What its own is called. With `null`, this server cannot change its Wi-Fi: hide all of this |
| `busy` | True or false | It is doing what it was asked |
| `no_home` | True or false | It was to go home, but could not |
| `joined` | Text or `null` | The network that it joined besides its own, for the internet |
| `address` | Text or `null` | Its IP address in that one |
| `failed` | Text or `null` | The network that it could not join |
| `near` | List | The networks that it can hear, only while it is on its own. `signal` is from 0 to 100, and `lock` is "open", "password", or "other" for one that it cannot join |

`POST /wifi` takes one of these. It answers with 204 before anything has changed:

| Body | What it does |
|---|---|
| `{ "to": "own" }` | Goes to its own Wi-Fi. The phone loses the server until it joins that one too |
| `{ "to": "home" }` | Goes back to the one at home |
| `{ "to": "look" }` | Looks again what is near |
| `{ "to": "join", "name": "Cafe", "password": "…" }` | Joins one that is in `near`, while it stays on its own. Leave out the `password` if it is open. Otherwise it has 8 to 63 plain characters |
| `{ "to": "leave" }` | Leaves that one |

Ask for `/wifi` again until `busy` is `false`, and then look at `failed` and `no_home`. 422 comes with a `problem` for
people.

## Processor and memory

`GET /usage/{span}` is how busy the computer was. `{span}` is `day`, `week` or `month`:

    { "cores": 4, "memory": 3796.0, "with_helpers": true,
      "now": [0, 1.2, 3.5, 24.1, 310.5, 48.3], "samples": [[86340, 0.9, 2.1, 23.8, 305.2, 47.9], …] }

| Field | Kind | What it is |
|---|---|---|
| `cores` | Whole number | How many cores the processor has. 0 if the computer does not say |
| `memory` | Number | How much memory it has, in MB |
| `with_helpers` | True or false | Programs that the server starts are counted as part of the app |
| `now` | Row or `null` | The newest one |
| `samples` | List of rows, or `null` | The oldest first: one for each minute of a day, every 10 minutes of a week, or each hour of a month. `null` if the computer does not say |

A row has six numbers: how many seconds ago it was, the processor in percent for the app and for everything, the
memory in MB for the app and for everything, and the temperature in °C, or `null`. In a week and a month they are
averages, and five more follow: the highest of each, in the same order.

`GET /resources` is how it is right now. It takes half a second. It is `null` if the computer does not say:

    { "cores": [7.5, 0.0, 3.9, 2.0], "clock": { "now": 1500, "limit": 1800, "highest": 1800 }, "lacks_power": false,
      "memory": { "used": 412.4, "spare": 1411.9, "free": 1971.7, "swap_used": 0.2, "swap": 100.0 },
      "room": { "used": 8375324672, "free": 51477176320 },
      "disk": { "in": 0, "out": 0, "all_in": 17893254144, "all_out": 832380436480 },
      "network": { "in": 264, "out": 216, "all_in": 2622188185, "all_out": 368087098 }, "up": 60407, "app_up": 17 }

| Field | Kind | What it is |
|---|---|---|
| `cores` | List of numbers | How busy each core is, in percent |
| `clock` | Object or `null` | How fast the processor runs, in MHz: `now`, the `limit` at the moment, and the `highest` it can |
| `lacks_power` | True, false or `null` | The Raspberry Pi gets too little power |
| `memory` | Object | In MB: what is `used`, what is `free`, and what is `spare`, which is used only as long as nobody else needs it. `swap` is room on the disk for when memory runs out, and `swap_used` how much of that is used |
| `room` | Object or `null` | On the disk with the server's files, in bytes |
| `disk` | Object or `null` | What is read from that disk (`in`) and written to it (`out`), in bytes per second. `all_in` and `all_out` are in bytes since the computer was started |
| `network` | Object or `null` | The same for what comes in and goes out |
| `up`, `app_up` | Whole numbers | How many seconds the computer and the server have been running. `up` can be `null` |

## Damaged files

If a file with something that the server keeps cannot be read, such as the notes, the server puts it aside and begins a
new one. `GET /damaged` has the names of those files, and is empty if all is well:

    ["notes.json"]

Show that to people. Once somebody has seen it, `POST /damaged` empties the list, with no body. The files stay on the
server. It answers with 204. 403 means that it was started with `--view-only`, 404 that it keeps nothing, and 500 that
it did not work.
