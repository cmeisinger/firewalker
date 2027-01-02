# The API

This is for somebody who writes an app that talks to Firewalker's server directly, without the web page. You need not
know the server's own code. There are four parts:

| Part | What is in it |
|---|---|
| This page | How to connect, [the usual tasks](#the-usual-tasks) step by step, every [command](#all-commands), and a list of all [addresses](#all-addresses) |
| [Messages](api-messages.md) | What the server sends over the live connection, field by field |
| [Addresses](api-addresses.md) | What each address takes and answers |
| [Offline edits](api-offline.md) | Changing presets without the server, and sending the changes to the pedal later |

To try things out, use the [server to test with](developing.md#testing-another-program-with-it). It needs no pedal.
Most examples here come from it, or from a server started with `--simulate`. "…" stands for what is left out.

These words mean the same everywhere:

- A **slot** is the place of a preset on the pedal, as a whole number from 0 to 127. 0 is 01A, 1 is 01B, 4 is 02A.
- A **time** is a whole number of seconds since 1970, by the server's clock.
- A **number** can have a fraction, unless it is called a whole number.
- **The preset that is playing** is the one that is loaded on the pedal, whether somebody plays or not.

## Whose data it is

The names, ranges, drawings and the way values are written come from the HX Edit files of whoever runs the server. They
belong to Line 6, and HX Edit's license applies to them. An app can fetch them from that server. Never build them into
the app, and never put them in a repository or a report.

An app that shows photos has to show who took them and their licenses. Both are in
[`/photos`](api-addresses.md#pictures).

## Whether the app fits the server

`GET /api` needs no passcode, and also answers while Line 6's files are still missing:

    { "version": 4, "oldest": 1 }

- `version` goes up with everything that is added to the API.
- `oldest` is the oldest version that still works as it did. It only goes up if something changes or goes away.

An app that was made for version N fits if N is not below `oldest` and not above `version`. If it is below `oldest`, the
app has to be updated, and if it is above `version`, the server. Servers up to 1.3.0 answer with 404.

An app has to ignore fields and kinds of messages that it does not know, as they can be added at any time. The server is
stricter: it refuses nearly every command with a field that it does not know.

**Names and texts are plain text,** never HTML. Anybody who may use the server can choose many of them, so show them
letter by letter, also if they look like code.

### With HTTPS

Some servers also have a name with HTTPS. Whoever asks for that name at `http://` is sent on. The IP address and the
`.local` name are not, and stay without HTTPS. The status is 307, so a `POST` arrives there too, but everything in it
has then gone through the network in the open first. If HTTPS was set up with version 1.3.0 or older, the status is 302,
and what a `POST` sends can get lost. So begin with `GET /api`. If that leads to `https://` with the same
name, use and remember that address for everything, `/live` too. Do not go back to `http://` without asking, and do not
follow to another name.

## Who may ask

- The server answers by its IP address, a name without dots such as `localhost`, its `.local` name, or the name it was
  given with `--name`. By any other name, the answer is 403.
- A program that is not a browser leaves `Origin` out. If it sends one, its address and port have to be the same as in
  `Host`. Otherwise `/live`, `/tuner`, `/passcode` and whatever changes something answer with 403.
- Some addresses keep the pedal or the backups busy. They need a header called `x-firewalker`, with any value, or else
  answer with 403: all that begin with `/setlist`, `/presets/`, `/saved`, `/versions/`, `/tries/`, `/own-presets` and
  `/offline-edits`. So do `/remote/ideas` and `/remote/ideas/{id}`. An app can send the header with every request.

### The passcode

On a Raspberry Pi set up with `pi/install.sh`, there is none unless somebody takes `--no-passcode` out of the options.
A server started by hand so that phones can reach it has one, unless it was started with that option. With a passcode,
everything but the page with its own files, `/api`, `/build` and `/passcode` answers with 401 until the app is let in.
Programs on the same computer need no passcode. `POST /passcode`, with the code as its whole body, answers with:

| Answer | What it means |
|---|---|
| 204 | The code is right, or none is needed. If one is, `Set-Cookie` has the key. Send that cookie with every request, also the one that opens `/live` or `/tuner`. It lasts a year |
| 400 | The body was longer than 64 bytes, or took more than 10 seconds to arrive |
| 401 | The code is wrong. This answer is slow on purpose |
| 403 | The `Origin` is that of another page |
| 429 | Another guess from the same address is still waiting for its answer. Try again after that |

## The live connection

`/live` is a WebSocket. Each message is one JSON object with a `type`. The server begins with all it knows, in this
order: `favorites`, `notes`, `kept_blocks`, `setlists`, `presets`, `state`, `tracks`, `player`, `ideas` and `recorder`.
Later it sends each of them again, whole, whenever something in it changes. [Messages](api-messages.md) describes them.
The server to test with has no tracks and ideas, and leaves out the last four.

- **`tick` comes every second.** It says nothing but that the server is there.
- **After 2 seconds without any message, the connection is late.** What is sent then can be carried out much later,
  when nobody expects it any more. So the web page changes nothing until it hears from the server again. It only looks
  things up, pauses a track or stops a recording.
- **After 10 seconds, it is lost.** The web page then closes it and connects again at once. If that fails, it waits half
  a second before the next try, then twice as long each time, up to 5 seconds.
- **While the phone is locked, silence does not count.** When the web page is back in sight, it connects again at once
  if the connection is closed, or if the last message is more than 10 seconds old. Otherwise it counts from then on.

A message to the server can have up to 32 KB. A longer one ends the connection.

## Commands and their answers

A command is a message with its `type` and its fields:

    { "type": "select_preset", "index": 4, "request": 7 }

`request` is optional, and goes with every command. It is a whole number, from 0 to 9007199254740991, that the app
chooses. Each command that has one gets one answer with the same number, unless the connection is lost first. Only the
connection that it came from gets that answer:

    { "type": "accepted", "request": 7 }
    { "type": "error", "message": "This preset has unsaved changes, so it was not switched.", "request": 7 }

Without `request`, only errors are answered. Servers up to 1.3.0 do not know it, and refuse nearly every command that
has it. So ask for `/api` first. If `request` is anything but such a number, or the message is not JSON, the error has
no number either.

- **`message` is for people.** Show it as it is, as plain text. Its words can change, so an app should not look for
  them.
- **"That request was not understood." points to a mistake in the app.** The command does not exist, a field is missing,
  unknown or of the wrong kind, or a number is far out of bounds.
- **`accepted` does not always mean finished.** Backing up, restoring, importing, moving or copying a preset, and
  putting impulse responses on the pedal only begin then. See [When it has ended](#when-it-has-ended).
- **Answers can come in another order than the commands.** So look at the number, and do not take the next answer
  for the one to the last command.
- **The new `state` can come before or after the answer.** What the pedal really has is in the `state`.
- **A number does not make it safe to send a command twice.** If the connection is lost before the answer, nobody knows
  whether the command was carried out. Connect again and look at the new `state`, instead of sending it again.
- **Some commands that are out of date are left out.** If the next one waiting turns the same knob, the older one is
  `accepted`, but the pedal never gets it. The same goes for the tempo, for how far a pedal or switch moves a knob, and
  for `select_preset`.

### The epoch

Many commands have an `epoch`, a whole number that is in the `state`. A command with any other one than that is
refused, so that it cannot change something else than what somebody saw. It goes up:

- when a preset is loaded, by the app or on the pedal
- when blocks are added, changed for others, moved or removed, and when the paths change
- when another version plays: after `undo`, `redo`, `compare`, `hear_version` and `hear_try`
- after `rename_snapshot` and `copy_snapshot`

It can go up by more than one. Turning a knob or switching a block leaves it as it is. Blocks can have other numbers
after it went up, so take those from the new `state` too. The epoch begins again when the server restarts, so never keep
one for a new connection.

### Changes that are not saved

Some commands can lose changes that were not saved. They have `discard`, and are refused without it if that would
happen. Ask the person first, and only then send the command again with `"discard": true`. The server then keeps those
changes among the earlier versions of their preset, and `dropped` in `backups` goes up. If that cannot be done, they are
lost, and `dropped` stays as it is.

`discard` is only about changes that were not saved. **The server does not ask before it replaces or deletes what is
saved in a slot.** So let the person confirm that in the app.

### When it has ended

`back_up`, `restore`, `import`, `install_responses`, `move_preset` and `copy_preset` go on after their `accepted`.
`backups` in the `state` says how far they are. They can be quick, and then `running` and `restoring` may never show a
number. So do not wait for one:

1. Remember `version` in `backups` right before you send the command.
2. Wait for the answer. An `error` means that nothing has begun.
3. Wait for a `state` in which that `version` is higher, and `running` and `restoring` are both `null`. For all but
   `back_up`, `restored` or `problem` also has to be set, as both are emptied when it begins. `version` alone is not
   enough: it also goes up when an old backup is deleted, for example.
4. If `problem` in `backups` is not `null`, show it. Otherwise it went well. `restored` then says so in words, but for a
   backup, where it is `null`.

With `--simulate`, `backups` is `null`. Moving, copying and `install_responses` have ended there with the `accepted`,
and the others are refused.

If the server restarts meanwhile, `version` begins again. Then do not wait any longer, and look at the slots. If a move
was cut off, some of them can have something else already. What they had before is in the newest backup in `/backups`
whose `replaced` is `true`, if it was not in that list before the move. So ask for the list before you send a move.
`restore` with the `id` of that backup puts it back. If there is no new one, nothing was written. If something was cut
off while it was written, `problem` in `backups` says so after the restart. Servers up to 1.4.0 do not say it. **Do not
just take the newest backup:** the server soon makes one by itself after a restart, of what is in the slots then.

## The usual tasks

### Start and sign in

1. `GET /api`. If nothing answers, there is no server. If the app [does not fit](#whether-the-app-fits-the-server), say
   which of the two needs an update.
2. `GET /uptime`, or another address that needs the passcode. If the answer is 401, ask for the passcode, send it to
   `POST /passcode`, and keep the cookie.
3. Open `/live`, with the cookie, and wait for the `state`.
4. If `problem` is `null`, the pedal is there. Otherwise show `problem`. If `released` is `true`, somebody has
   disconnected the pedal, and `set_connected` brings it back. In all other cases the server goes on looking by itself.
5. If `unsaved` is not `null`, there are changes from before the pedal was last off. Ask whether to bring them back,
   and send the answer with `bring_back`.
6. `GET /models` has all amps and effects. It seldom changes, so keep it on the phone, and ask again with its
   [`ETag`](api-addresses.md#what-they-have-in-common).

### Show and load a preset

1. Show the names in `presets`. `preset` in the `state` is the slot that is playing.
2. Send `{ "type": "select_preset", "index": 1, "request": 1 }`.
3. If the answer is an `error` and `edited` in the `state` is `true`, there are changes that are not saved. Ask, and
   send it again with `"discard": true`, or send `save` first. Show any other error.
4. Show what is in the `state`, and draw it anew each time the `epoch` is another one. The new `preset` can come before
   its blocks, and the `epoch` goes up again with those.

### Turn a knob

1. Take the `epoch`, the `id` of the block and the `id` of the knob from the `state`.
2. While the finger moves, send at most one value every 40 ms, and then the one it was left at:

        { "type": "set_param", "epoch": 4, "block": 1, "param": 0, "value": 0.75, "request": 2 }

3. The new `state` has the value, and in `text` how the pedal writes it. Do not let an older one pull the knob back
   while the finger is still on it.
4. `edited` is `true` then. `save` writes the preset to its slot, and `undo` takes the change back.

**Do not send values faster than that.** If a real pedal gets too much, it can lock up until its power is pulled, and
what was not saved is lost. So never try to find out how much that is.

### Move a preset

1. `GET /backups`, and remember the `id` of each.
2. Let the person confirm the move, and remember `version` in `backups`.
3. Send the command, with the name that the person saw:

        { "type": "move_preset", "from": 0, "to": 2, "name": "Full Rig", "request": 3 }

4. Wait as in [When it has ended](#when-it-has-ended). `restored` is then "Full Rig is in 01C now."
5. `presets` has the new order. Stars, notes, songs and tracks go along, and come in their own messages.

### Send an offline edit

1. While the app is connected, keep the answers of `/own-presets`, `/models`, `/new-blocks` and `/settings`. Without the
   server, change a copy of one entry of `stored` in `/own-presets`.
2. Back at the server, ask `GET /offline-edits` whether it takes edits.
3. Send the edit to `POST /offline-edits`, with the `fingerprint` that its slot had and an `id` that the app chooses.
4. Look at the `answer`. `done`: forget the edit. `ask`: show `words`, let the person decide, and send it again with the
   decision. `wait`: show `words`, and send the same again later. `refused` and `failed`: show `words`, and keep the
   edit until the person gives it up.
5. If no answer comes, send the same again, with the same `id`. Here that is safe.

[Offline edits](api-offline.md) has all of it, with each question.

### Connect again

1. Close the old connection, and open `/live` again as [described above](#the-live-connection).
2. If that is refused with 401, the cookie is no longer good. Ask for the passcode.
3. Forget the `epoch`, the numbers of the blocks, and every `request` that is still open. The server sends all it knows
   again. Show that.
4. Do not send the commands again that had no answer. Look at the `state`, and let the person decide.

## All commands

In the second column, what is in brackets says what a field takes, and what counts if it is left out. A field that
does not say so has to be there. Every command can also have a `request`.

If `read_only` in the `state` is `true`, all that would change the pedal is refused, and so is loading a preset or
choosing a snapshot. Without a pedal, the error says that it is not connected.

### The pedal and its presets

| Command | Fields | What it does |
|---|---|---|
| `set_connected` | `connected` (true or false) | `false` lets go of the pedal, so that HX Edit can have it. `true` connects anew. That is `accepted` before the pedal is found, so wait until `problem` is `null`. Refused while something is backed up or restored |
| `bring_back` | `wanted` (true or false) | Says what to do with the changes in `unsaved`. `true` loads their preset and plays the changes, which are still not saved then. It is refused if what is playing has changes that are not saved. If the slot has something else by now, it is refused too, and the changes go to the earlier versions. `false` leaves them among the earlier versions of their preset |
| `select_preset` | `index` (slot), `discard` (true or false, or left out for false) | Loads a preset. `undo` and the tries of the one before are gone then |
| `set_favorite` | `index` (slot), `starred` (true or false) | Gives it a star, or takes it away. The list is in `favorites` |
| `set_note` | `index` (slot), `note` (text), `was` (text, or left out) | Keeps a note about it, of up to 200 characters. An empty one goes away. They are in `notes`. `was` is the note that this one is to replace, as in `notes`, or `""` if there was none. If the slot has another one by now, the command is refused, unless that is the same as the new one. Without `was`, any note is replaced. Servers up to 1.4.0 do not know `was`, and refuse the command with it |
| `move_preset` | `from` (slot), `to` (slot), `swap` (true or false, or left out for false), `name` (text), `discard` (true or false, or left out for false) | Puts it in another slot. With `swap`, the two change places. Without it, all those between them move by one slot. Stars, notes, songs and tracks go along. It goes on [after the answer](#when-it-has-ended) |
| `copy_preset` | `from` (slot), `to` (slot), `name` (text) | Puts a copy of what is saved in a blank slot. It goes on [after the answer](#when-it-has-ended) |
| `delete_preset` | `index` (slot), `name` (text), `discard` (true or false, or left out for false) | Empties the slot. Its note is deleted too, and tracks are no longer for it. Refused if it is empty already, or while a backup is being made |
| `rename` | `epoch` (whole number), `name` (text) | Gives the preset that is playing another name. The name is saved at once, but not what was changed in the sound. Refused if nothing was ever saved in its slot, or while a backup is being made |
| `save` | `epoch` (whole number) | Saves what is playing over what its slot has. Refused while a backup is being made |
| `save_as` | `epoch` (whole number), `to` (slot), `name` (text) | Saves what is playing in a blank slot under this name, and plays that one. What the old slot has saved stays as it is. Refused while a backup is being made |

- **`name` is a check** in `move_preset`, `copy_preset` and `delete_preset`: it is the name that the person saw. If the
  slot has another one by now, the command is refused. In `rename` and `save_as` it is the new name.
- **A new name has 1 to 16 plain letters, numbers and signs,** without accents. Spaces around it are left out. `save_as`
  does not take "New Preset", as blank slots are called that.
- **From `move_preset` on, all of them change what is saved on the pedal, and `undo` does not take that back.** What is
  replaced or deleted is copied to the backups first, and if that fails, nothing is written. `--simulate` has no
  backups.
- **A slot that is in use is refused** by `copy_preset` and `save_as`. A name alone does not show that a slot is blank.

### Making and restoring backups

| Command | Fields | What it does |
|---|---|---|
| `back_up` | `full` (true or false, or left out for false) | Makes a backup of all presets. With `full`, also of settings, impulse responses and favorite blocks. Refused while another one is being made or something is restored. It goes on [after the answer](#when-it-has-ended) |
| `restore` | `backup` (text), `parts` (list, or left out for only the presets), `index` (slot, or null or left out for all), `discard` (true or false, or left out for false) | Puts back what a backup has, over what the pedal has now. `backup` is its `id` in `/backups`, or the `id` of an earlier version in `/versions/{index}`, with its slot as the `index`. What it replaces is copied to a backup first. It goes on [after the answer](#when-it-has-ended) |

`parts` can have "presets", "settings", "responses" (impulse responses) and "favorites" (the pedal's own favorite
blocks, not the stars of the app). `restore` is refused if the backup is gone or damaged, or has nothing of what was
asked for.

### The preset that is playing

These have an `epoch`, and change what is playing, not what is saved. `undo` takes back up to 50 changes, also those
made on the pedal itself. Values of one knob that come within a second of each other are one change. Choosing a
snapshot, and keeping or forgetting a try, are not changes that it takes back. While `comparing` is `true` in the
`state`, changing, saving and undoing are refused.

"Block" and "knob" in brackets stand for their `id` in the `state`, which is a whole number.

| Command | Fields | What it does |
|---|---|---|
| `select_snapshot` | `epoch` (whole number), `index` (whole number, from 0) | Plays another snapshot |
| `set_enabled` | `epoch` (whole number), `block` (block), `enabled` (true or false) | Switches a block on or off. Refused for a cab that shares its block with an amp |
| `set_param` | `epoch` (whole number), `block` (block), `param` (knob), `value` (number) | Turns a knob. The value has to be from its `min` to its `max`. If the knob has `options`, the value is the place in that list, from 0 on, without a fraction |
| `set_tempo` | `epoch` (whole number), `bpm` (number from 40 to 240) | Sets the tempo, in beats per minute |
| `add_block` | `epoch` (whole number), `spot` (whole number), `model` (whole number), `cab` (whole number, or null or left out for none), `before` (block, or null or left out for none), `knobs` (list, or left out for none), `paired` (text, or null or left out for none) | Puts a block in a free spot. `spot` is an `id` in `spots`. `model` and `cab` are those of one of the `choices` in `/models`. `before` is a block to put it in front of. `knobs` and `paired` are the `knobs` and the `cab` of a block that was [kept](api-messages.md#kept_blocks). Refused if the pedal has no processing power left for it |
| `change_block` | `epoch` (whole number), `block` (block), `model` (whole number), `cab` (whole number, or null or left out for none), `keep` (true or false, or left out for false), `step` (true or false, or left out for false), `knobs` (list, or left out for none), `paired` (text, or null or left out for none) | Puts another one in its place. With `keep`, knobs that both have stay as they are, except for one called Master. With `step`, it is one of several that are tried one after another, and `undo` takes back all of them. The rest is as in `add_block` |
| `put_in` | `epoch` (whole number), `parts` (list of 1 to 3) | Puts in several at once, as one change. Each part has a `model`, and can have a `cab`, and a `block` to replace or one to go `before`. What the pedal refuses is left out, and it is `accepted` if at least one went in. So look at the `state` |
| `remove_block` | `epoch` (whole number), `block` (block) | Takes a block out, with a cab that shares it |
| `move_block` | `epoch` (whole number), `block` (block), `to` (block or spot) | Puts a block where another one or a free spot is, by its `id`. On one path, those between them make room. From one path to the other, the two change places |
| `set_paths` | `epoch` (whole number), `paths` (see below) | Divides the blocks over two paths, or puts all on one |
| `assign_switch` | `epoch` (whole number), `block` (block), `number` (1 to 8, or null for none) | Has a footswitch switch a block, instead of the one that does |
| `assign_midi` | `epoch` (whole number), `block` (block), `cc` (1 to 127, or null for none) | The same for a MIDI control. A block can have both |
| `assign_control` | `epoch` (whole number), `block` (block), `param` (knob), `controller` (see below, or null for none) | Has something move a knob, all the way from its `min` to its `max` at first |
| `set_travel` | `epoch` (whole number), `block` (block), `param` (knob), `end` (min or max), `value` (number) | Says how far it is moved. `value` is as in `set_param`. Refused if nothing moves the knob, or only snapshots do |
| `set_footswitch` | `epoch` (whole number), `footswitch` (see below) | Says how a footswitch behaves. Refused if it does nothing in this preset |
| `rename_snapshot` | `epoch` (whole number), `index` (whole number, from 0), `name` (text) | Gives a snapshot another name, of 1 to 10 plain letters, numbers and signs |
| `copy_snapshot` | `epoch` (whole number), `from` (whole number, from 0), `to` (whole number, from 0) | Makes the snapshot `to` sound like `from`. It keeps its own name. It cannot be the one that is playing |
| `undo` | `epoch` (whole number) | Takes back the last change, if `can_undo` is `true` |
| `redo` | `epoch` (whole number) | Makes it again, if `can_redo` is `true` |
| `compare` | `epoch` (whole number), `saved` (true or false) | `true` plays the saved version, and `false` the one with changes again. Refused if there are no changes |
| `hear_version` | `epoch` (whole number), `backup` (text) | Plays an earlier version of this preset, by its `id` in `/versions/{index}`. Changes that are not saved are kept among those first |
| `keep_try` | `epoch` (whole number) | Keeps what is playing as a try. There can be six, and a seventh is refused, as is one that is the same as another. They last until another preset is loaded. One that is not saved is also kept among the earlier versions |
| `hear_try` | `epoch` (whole number), `number` (whole number in the list of tries) | Plays one of them. Changes that are not saved are kept first, as with `hear_version` |
| `drop_try` | `epoch` (whole number), `number` (whole number in the list of tries) | Forgets one of them |

`paths` has three fields, and needs all of them. `second` lists the blocks on the second path, and an empty list makes
it one path. `split` and `join` say how many of the other blocks come before the paths part and meet. This puts block 0
on a second path, beside the first of the others:

    { "type": "set_paths", "epoch": 1, "paths": { "second": [0], "split": 0, "join": 1 } }

`controller` is one of these:

| What | In JSON |
|---|---|
| An expression pedal, 1 or 2 | `{ "kind": "pedal", "number": 1 }` |
| A footswitch, 1 to 8 | `{ "kind": "footswitch", "number": 3 }` |
| A MIDI control, 1 to 127 | `{ "kind": "midi", "number": 20 }` |
| Snapshots, each with a value of its own | `{ "kind": "snapshots" }` |

`footswitch` has the fields of [`footswitches`](api-messages.md#assignments-and-footswitches) in the `state`. Send all
of them, also those that stay the same:

    { "type": "set_footswitch", "epoch": 1,
      "footswitch": { "number": 3, "name": "Lead", "momentary": true, "color": 2 } }

**Always send the fields that can be `null`.** If one is left out, the server takes that for `null`. So `assign_switch`
without `number` takes the footswitch away.

### The pedal itself

What `set_setting`, `rename_response` and `delete_response` change is on the pedal at once, and `undo` does not take it
back. An impulse response is the recorded sound of a speaker cabinet. The pedal has 128 places for them. The `slot` of
one counts from 0, while the pedal's screen counts from 1.

| Command | Fields | What it does |
|---|---|---|
| `read_settings` | | Reads the pedal's own settings again. They come in the `state` |
| `set_setting` | `setting` (whole number), `value` (whole number, from 0) | Changes one of those in `/settings`, by its `id`. `value` is the place of the choice. Any other setting is refused |
| `read_responses` | | Reads again which impulse responses there are. They come in the `state` |
| `rename_response` | `slot` (0 to 127), `was` (text), `name` (text) | Gives one another name, of 1 to 35 plain letters, numbers and signs, if it is still called what it `was` |
| `delete_response` | `slot` (0 to 127), `name` (text) | Deletes one, if it still has this name. It is copied to the backups first |
| `press_panel` | `action` (next_preset or next_snapshot) | Only with `--simulate`, as if somebody used the pedal by hand |

### Files for the pedal

A file is sent to [an address](api-addresses.md#files) first, and the answer has its `id`. Nothing is written to the
pedal before the command that follows. **That command replaces what the slots have, without asking.** It is copied to
the backups first. The server only remembers the last 4 files with presets, and the last 256 impulse responses. If one
is gone, the command is refused, and the file has to be sent again. Both go on [after the answer](#when-it-has-ended).

| Command | Fields | What it does |
|---|---|---|
| `import` | `file` (whole number), `preset` (whole number, or null or left out), `slot` (slot, or null or left out), `discard` (true or false, or left out for false) | Writes presets of a file that was sent to `/files`. `file` is the `id`. With `preset`, the place of one in the file, counted from 0, and `slot`, it writes only that one. Without both, all presets of a setlist go to their places, and slots that are empty in the file are emptied. A file with a single preset is refused without them, and so is a command with only one of the two |
| `install_responses` | `files` (list) | Writes impulse responses that were sent to `/responses`. Each of the `files` has a `file`, which is the `id`, a `slot` from 0 to 127 and a `name`. Two cannot go in the same slot |

### What the server keeps

These are not on the pedal. Each list comes again in [a message of its own](api-messages.md#what-the-server-keeps),
whenever it changes. What is deleted here cannot be brought back with `undo`.

| Command | Fields | What it does |
|---|---|---|
| `keep_block` | `block` (see below) | Keeps a block with its knobs. There can be 200 |
| `forget_block` | `name` (text) | Forgets it |
| `add_setlist` | `name` (text) | Adds a set list. Its name has 1 to 40 characters, and no other one has it. There can be 50. The server chooses the `id` |
| `rename_setlist` | `id` (whole number), `name` (text) | Gives it another name |
| `delete_setlist` | `id` (whole number) | Deletes it |
| `add_song` | `setlist` (whole number), `name` (text), `preset` (slot) | Adds a song at the end. There can be 100. Its name has up to 40 characters. With an empty one, it is called what the preset is called |
| `change_song` | `setlist` (whole number), `song` (whole number), `name` (text), `preset` (slot) | Changes a song. Send both `name` and `preset`, also if one stays the same |
| `move_song` | `setlist` (whole number), `song` (whole number), `to` (whole number, from 0) | Puts it in another place. A number that is too high puts it at the end |
| `remove_song` | `setlist` (whole number), `song` (whole number) | Takes it out |

`block` is as in the list of [kept blocks](api-messages.md#kept_blocks). Its `name` has 1 to 40 characters, and no other
one has it. It can have up to 100 knobs, and 8 KB as JSON:

    { "type": "keep_block", "block": {
        "name": "My drive", "gear": "Red Squeeze", "category": "dynamics", "cab": null,
        "knobs": [{ "id": 0, "name": "Sensitivity", "value": 0.5, "on_cab": false }] } }

### Tracks and ideas

A track is a song to play along with. An idea is something that somebody played and recorded. Both are on the server.
The list of tracks is in `tracks`, and what is playing is in `player`. The list of ideas is in `ideas`, and whether one
is being recorded is in `recorder`. What is deleted here is gone from the server, and `undo` does not bring it back.
[The copy of an idea in S3](api-addresses.md#the-ideas-in-s3) stays.

For `play_track`, `play_idea`, `record_idea` and `stop_recording`, `accepted` only means that the server heard it.
Whether it plays is in `playing` and `problem` of the `player`. Whether it records is in `is_on` of the `recorder`. Once
that is `false` again, `is_kept` says whether there is an idea, and `problem` why it ended otherwise.

| Command | Fields | What it does |
|---|---|---|
| `play_track` | `id` (text) | Goes on where the track was, or begins. Refused while an idea is being recorded, and if `may_play` in `tracks` is `false` |
| `pause_track` | | Pauses a track or an idea |
| `seek_track` | `id` (text), `at` (number, in seconds) | Goes to this place, if the track is the one in `player`. Otherwise nothing happens |
| `set_track_volume` | `id` (text), `volume` (whole number from 0 to 100) | How loud it plays. A new track has 30 |
| `set_track_tempo` | `id` (text), `tempo` (whole number from 50 to 120) | How fast it plays, in percent |
| `loop_track` | `id` (text), `part` (list of two numbers, or null) | Repeats from one second to another, as `[12.5, 20.0]`, or no longer with `null`. That has to be at least half a second |
| `train_track` | `id` (text), `trainer` (see below, or null) | Has the loop get faster each time, or no longer with `null` |
| `set_track_preset` | `id` (text), `preset` (slot, or null) | The slot that it is played with. The server does not load it |
| `set_track_stereo` | `stereo` (true or false) | Keeps left and right apart, for all tracks. Otherwise both sides get everything |
| `rename_track` | `id` (text), `name` (text) | Gives it another name. What is longer than 100 characters is cut |
| `delete_track` | `id` (text) | Deletes it, and stops it if it is playing |
| `record_idea` | `preset` (text) | Begins to record, and pauses what is playing. It ends by itself after 15 minutes. `preset` is the slot and name of the preset in words, such as `01A Glass Morning`, which the idea is called by until it gets a name. If a recording is going on already, nothing happens |
| `stop_recording` | | Ends that, and keeps the idea |
| `play_idea` | `id` (text) | Plays it through the pedal. It is in `player` then, like a track |
| `rename_idea` | `id` (text), `name` (text) | Gives it another name. What is longer than 100 characters is cut |
| `delete_idea` | `id` (text) | Deletes it. Refused while it is being recorded |

`trainer` has the tempo to begin `from`, 50 to 120 percent, and the `step` by which it gets faster each time, 1 to 20:

    { "type": "train_track", "id": "62b1bfc1536b48ec", "trainer": { "from": 70, "step": 5 } }

## All addresses

[Addresses](api-addresses.md) describes them, and begins with what they have in common.

| Address | What it is for |
|---|---|
| `GET /api`, `GET /build`, `GET /uptime` | [Which server it is](api-addresses.md#which-server-it-is) |
| `POST /passcode` | [The passcode](#the-passcode) |
| `GET /live` | [The live connection](#the-live-connection) |
| `GET /tuner` | [The tuner](api-addresses.md#the-tuner), a WebSocket of its own |
| `GET /models`, `GET /models/{id}`, `GET /models/{id}/presets` | [Amps and effects](api-addresses.md#amps-and-effects), and which presets have them |
| `GET /pictures/{name}`, `GET /photos` | [Their pictures](api-addresses.md#pictures), and who took the photos |
| `GET /placeholder` | [Something to show](api-addresses.md#the-placeholder) while nothing is known yet |
| `GET /new-blocks` | [What each block is like when it is new](api-offline.md#adding-blocks), for an app that adds some without the server |
| `GET /own-presets` | [All presets of the newest backup](api-offline.md#the-presets-of-the-newest-backup) |
| `GET /offline-edits`, `POST /offline-edits` | [Sending an edit to the pedal](api-offline.md#sending-an-edit-to-the-pedal) |
| `POST /offline-edits/values` | [Values as people read them](api-offline.md#values-as-people-read-them) |
| `GET /saved`, `GET /versions/{index}`, `GET /versions/{index}/{backup}`, `GET /tries/{number}` | [Saved and earlier versions](api-addresses.md#saved-and-earlier-versions) of a preset |
| `GET /backups`, `GET /backups/{id}` | [Backups](api-addresses.md#backups), and what is in them |
| `GET /most-backups`, `POST /most-backups`, `GET /most-backups/{most}` | [How many backups are kept](api-addresses.md#how-many-backups-are-kept) |
| `GET /most-versions`, `POST /most-versions`, `GET /most-versions/{most}` | [How many earlier versions are kept](api-addresses.md#how-many-earlier-versions-are-kept) |
| `GET /presets/{index}`, `GET /setlist`, `POST /files`, `POST /responses` | [Files](api-addresses.md#files): presets out and in, and impulse responses |
| `GET /settings`, `GET /firmware` | [The pedal itself](api-addresses.md#the-pedal-itself): its settings, and the newest firmware |
| `POST /tracks`, `POST /tracks/{id}/{at}`, `GET /ideas/{id}/{which}` | [Tracks and ideas](api-addresses.md#tracks-and-ideas) as files |
| `GET /remote`, `POST /remote`, `POST /remote/keys`, `POST /remote/copy`, `POST /remote/restore` | [The copy in S3](api-addresses.md#the-copy-in-s3) |
| `GET /remote/ideas`, `GET /remote/ideas/known`, `GET /remote/ideas/{id}`, `POST /remote/ideas/restore`, `POST /remote/ideas/delete` | [The ideas in S3](api-addresses.md#the-ideas-in-s3) |
| `GET /update`, `POST /update` | [Updates of the server](api-addresses.md#updates) |
| `GET /wifi`, `POST /wifi` | [The Wi-Fi of the Raspberry Pi](api-addresses.md#wi-fi) |
| `GET /usage/{span}`, `GET /resources` | [Processor and memory](api-addresses.md#processor-and-memory) |
| `GET /damaged`, `POST /damaged` | [Damaged files](api-addresses.md#damaged-files) of the server |

While Line 6's files are missing, the server only has the page that asks for them. Everything here but `/api`, `/build`
and `/passcode` answers with 404 then.
