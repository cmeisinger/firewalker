# Offline edits

This belongs to [the API](api.md). An app can keep a copy of all presets, let somebody change them without the server,
and send the changes to the pedal later. This is how:

1. While the app is connected, keep the answers of [`/own-presets`](#the-presets-of-the-newest-backup),
   [`/new-blocks`](#adding-blocks), `/models` and `/settings`. Each has an `ETag`.
2. Without the server, change a copy of a preset. Keep what it was before, and its [fingerprint](#fingerprints).
3. Back at the server, [send the edit](#sending-an-edit-to-the-pedal).

`/own-presets` and all that begin with `/offline-edits` need the header `x-firewalker`, with any value.

## The presets of the newest backup

`GET /own-presets` answers with `null` if there is no backup of all presets yet, and always with `--simulate`.
Otherwise:

    { "taken": 1798833979,
      "presets": [{ "index": 0, "label": "01A", "name": "Full Rig", "unused": false }, …],
      "stored": [{ "name": "Full Rig", "tempo": 120.0, "blocks": […], "fork": null,
        "snapshots": [{ "name": "SNAPSHOT 1", "enabled": [true, true, …] }, …], "snapshot": 0,
        "assignments": [], "footswitches": […], "is_damaged": false }, …],
      "fingerprints": ["05c5…", …] }

| Field | Kind | What it is |
|---|---|---|
| `taken` | Time | When the backup was made |
| `presets` | List | The 128 slots, as in [`presets`](api-messages.md#presets) |
| `stored` | List | What each of them has saved |
| `fingerprints` | List | The [fingerprint](#fingerprints) of each, or `null` |

Each of `stored` has these. Most are as in the [`state`](api-messages.md#state):

| Field | Kind | What it is |
|---|---|---|
| `name`, `tempo` | Text, number | The name of the preset, and its beats per minute |
| `blocks`, `fork`, `assignments` | As in the `state` | The blocks with their knobs, the second path, and what switches and moves them |
| `snapshots` | List | Each has its `name`, and in `enabled` whether each block is on, in the order of `blocks` |
| `snapshot` | Whole number | The snapshot that it is saved with, from 0 |
| `footswitches` | List | As in the `state`, but always all 8 |
| `is_damaged` | True or false | It could not be read. It looks empty here, but the pedal may still have its sound. So do not let it be changed or copied |

`enabled` of a block itself is that in the snapshot it is saved with. Once something was changed, go by that of the
snapshots.

## Fingerprints

A fingerprint is a short text made from the name and the exact bytes of a preset. An app can keep it to tell later
whether the slot still has the version that an edit began from. An update of Firewalker does not change it.

- A blank slot has one too. It is `null` if nobody knows what the slot had: its file is missing or cannot be opened, or
  the backup does not have that slot. If the file is there but makes no sense, the preset `is_damaged` but has one.
- Two slots with the same name and the same preset have the same one.
- Servers up to 1.3.0 have no such list.

## Sending an edit to the pedal

This is off until somebody [switches it on](manual.md#sending-offline-changes) at the server, with
`--try-offline-edits`. `GET /offline-edits` says whether it is:

    { "takes": true, "blocks": false }

`takes` says whether the server takes edits at all, and `blocks` whether it also takes those with [other
blocks](#presets-with-other-blocks). That needs `--try-offline-blocks` as well. Servers up to 1.4.0 do not send
`blocks`, which means the same as `false`. Those up to 1.3.0 do not know the address. The server to test with always
takes both.

`POST /offline-edits` takes one edit and puts it in its slot. It needs `Content-Type: application/json`, and can have up
to 1 MB:

    { "id": "a1", "slot": 12, "what": "change", "fingerprint": "1f0c…", "stored": {…} }

| Field | Kind | What it is |
|---|---|---|
| `id` | Text | A name that the app gives this version of the edit, of 1 to 100 bytes. Sending the same version again needs the same one, and a later version a new one, even if it has the same contents. The server remembers the last 500 edits that are done, also after a restart, and answers `done` again without writing |
| `slot` | Slot | Where it goes |
| `what` | "change" or "delete" | Only "delete" can empty a slot, and it needs no `stored` |
| `fingerprint` | Text, or `null` or left out | That of the slot when the edit began |
| `stored` | Object | The whole preset as it should be, in the form of `stored` above |
| `base` | Object, or left out | The preset as it was when the edit began, in the same form. Needed for a "change" if `fingerprint` is `null` or left out, unless there is a `copied_from`. The slot must still have it then. Otherwise it helps to find a preset that was moved, and says [which ids your blocks have](#presets-with-other-blocks) |
| `copied_from` | Text, or left out | Only for a copy of another preset: the fingerprint that the original had in the backup. `fingerprint` stays that of the slot where the copy goes |
| `replace` | Text, or left out | The `fingerprint` in `now`, once somebody agreed to replace what is there. If the slot has changed again, the server asks again |
| `even_playing` | True or false, or left out for false | Somebody agreed that the preset that is playing is loaded again |
| `only_if_blank` | True or false, or left out for false | To keep both versions. `slot` is then a blank slot, and `fingerprint` stays that of the edit |
| `even_building` | True or false, or left out for false | Somebody agreed that the pedal [builds the preset](#presets-with-other-blocks), which can be heard |
| `only_check` | True or false, or left out for false | Nothing is built or written. The answer is `ready` if nothing speaks against the edit, and otherwise what it would be without `only_check`. Any `id` will do |

### The answer

It has status 200, and comes once the slot was written and read again:

    { "answer": "done", "fingerprint": "05c5…", "at": 1798834110, "words": "01B has your changes now." }

`answer` says what became of the edit, and `words` say it for people:

| `answer` | What it means |
|---|---|
| `done` | The slot has it. `fingerprint` is that of what it got, and `at` is the time of that. Only after this may an app forget the edit |
| `ask` | Nothing was written, as somebody has to decide. [`why` and `now`](#what-the-server-asks) say more |
| `ready` | Only with `only_check`: it can be sent, as far as the server can tell |
| `wait` | Not now. The pedal is away, the preset that is playing has unsaved changes, or a backup, a track or a recording is going on, for example. If the connection to the pedal was lost halfway, the slot may have the edit already. Send the same again later to find out |
| `refused` | Nothing was written, and sending the same again does not help |
| `failed` | It was written, but the pedal had something else when it was read back. `words` says whether the old version is back in the slot. It is in the backups in any case |

If no answer comes, send the same again, with the same `id`. With another status, the server did not take the request:

| Status | Why |
|---|---|
| 400 | There is no such slot, the `id` is empty or too long, or the body is not JSON |
| 401 | The [passcode](api.md#the-passcode) is missing |
| 403 | The header `x-firewalker` is missing |
| 413 | It is larger than 1 MB |
| 415 | `Content-Type` is not `application/json` |
| 422 | A field is missing or of the wrong kind |

### What the server asks

    { "answer": "ask", "why": "unknown", "words": "01B on the pedal may have changed since your phone copied it.",
      "now": { "name": "Bypassed", "fingerprint": "d88f…", "is_blank": false, "moved_to": null } }

| `why` | What it means | What to send once somebody decided |
|---|---|---|
| `changed` | The slot does not have what the edit began from | The same with `replace`, or with `only_if_blank` and another `slot` |
| `unknown` | The edit has no `fingerprint`, so nobody knows whether the slot has changed | The same with `replace`, and with `base` if it is a "change" |
| `taken` | The slot was to be blank, and is not | The same with another `slot` |
| `playing` | The preset is playing, and would be loaded again | The same with `even_playing` |
| `building` | The preset has other blocks, so the pedal has to build it | The same with `even_building` |

One question can follow another. Then keep the decisions from before in what is sent.

`now` has the `name` and `fingerprint` of what is in the slot, and whether it `is_blank`. With `changed`, `moved_to` is
the one other slot that has what the edit began from. It is `null` if there is none, or more than one. The server only
looks at slots with the name in `stored` or in `base`, so send `base` along if the preset was renamed offline.

### What can be sent

The server can send knobs, switches, the tempo, and the names of the preset and its snapshots. It can also send a copy
of another preset with such changes, if `copied_from` says which one it was made from and a backup still has that one.
Without `copied_from`, only the name of the copy may differ, and the original has to be in the newest backup. If an app
is not sure whether an edit is a copy, it should not send it, as the server cannot always tell. The server refuses:

- new presets, and blocks that were added, changed for others, moved or removed, unless it takes
  [presets with other blocks](#presets-with-other-blocks)
- changed footswitches and assignments, and knobs that snapshots change
- switches in a snapshot that never played, as nobody can tell what it has, unless the pedal builds the preset
- an edit without `copied_from` that may be a copy: to an app it looks the same as another preset in the newest backup,
  and has the same blocks as what it began from. Two such presets can still differ in what an app does not see, such as
  the knobs of each snapshot. If they do not differ, the edit is sent

Without other blocks, the server does not build a preset out of `stored`. It takes the bytes that the edit began from,
out of the slot or a backup, and changes only what differs, so everything that an app cannot see stays as it was. For a
copy, it takes those of the original. If neither the slot nor a backup has them any more, it refuses the edit. Before it
writes, it describes the result, and refuses it unless that is the same as `stored`. Names of gear, pictures and values
as text, which can be `null`, do not count.

What is replaced is always copied first, into a backup of its own, called "before sending". Unless the slot was empty,
the old preset also joins the earlier versions of that slot, which [have a number of their
own](api-addresses.md#how-many-earlier-versions-are-kept).

Somebody may use the pedal just then. If they do so right before the edit is written, the answer is `wait`. If they turn
a knob of this preset or load the slot while it is being written, the slot gets the edit, but the pedal goes on playing
the older version with what was turned. `edited` in the `state` is `true` then.

### Presets with other blocks

With `"blocks": true`, the server also takes new presets, and those with blocks that were added, changed for others,
moved or removed. The pedal builds them: the server loads a blank slot, puts the blocks there one after another, and
loads again what played before, with its snapshot. Nothing is stored in the blank slot. Only then does the server write
the result to the slot of the edit, by the same rules as any other. This was tried on one real HX Stomp XL, with made-up
edits from a test, not yet from an app.

- It takes some seconds, and can be heard. So ask somebody first, once for all that are sent, and send `even_building`.
  Without it, the answer is `ask` with `building`. Wait up to 90 seconds for an answer.
- If something that plays is not saved or no slot is blank, the answer is `wait` before anything is touched. It is also
  `wait` if somebody loads another preset or does something else on the pedal meanwhile, or if building takes longer
  than 40 seconds.
- If the connection to the pedal is lost halfway, the server loads what played before once the pedal is back. It only
  does so if the blank slot still has nothing or exactly what was being built. If somebody has loaded another preset
  or has done anything to this one, saved or not, the pedal stays there. It also stays if the connection was lost just
  while a block was put there, as nobody can tell what came after. What is half built is not saved then. Once another
  preset is loaded, send the same again, with the same `id`, and it starts from the beginning.
- Once the pedal has begun to build, `epoch` in the `state` goes up, even if nothing is sent in the end. What could be
  undone in the preset that plays is gone then, and so are its tries.
- Only the pedal knows whether it has enough processing power. If not, the answer is `refused`, and its `words` name the
  block. `only_check` cannot tell that.
- Send the `number` of each block, as `/new-blocks` and `/own-presets` have it. Some models come in mono and in stereo,
  and without the number, the server refuses to add one of those.
- Blocks are found by their `id`. One with the same `id` and model as in the preset that the edit began from was only
  moved, and keeps all that an app cannot see. For a copy, that is the original. One with the same `id` and another
  model keeps the footswitch that turns it on and off, if that is still in `assignments`.
- A new block needs an `id` that the preset did not have, and not that of a block that you removed. Otherwise the server
  takes the new one for the old one. Take a number from 100 to 255: those of the pedal's own blocks are lower, and
  those of its cabs begin at 257. For the cab of a new amp, take the `id` of the amp plus 1000.
- The pedal numbers blocks by their places. So once there is a newer backup, `/own-presets` can have other ids for
  blocks that you added or moved. To change the preset again before that, keep your own ids: send the `fingerprint`
  from the answer `done`, and as `base` the `stored` that you sent last. If that has the same blocks in the same
  places as the preset that the edit began from, the server goes by its ids. Otherwise it goes by the pedal's. With
  `copied_from`, the ids are always those of the original.
- `lane` and `position` say where a block is, as in the `state`. The `position` is an even number from 0 to 14, and no
  two blocks can have the same, not even on two paths. The cab of an amp has `part_of`, and the next number as its
  `position`. There can be 8 blocks, where an amp with its cab counts as one.
- `split` and `join` of the `fork` are even numbers up to 16. The `position` of a block on the second path is at least
  `split` and less than `join`.
- What the pedal gives a new block by itself, such as a pedal for a wah, can be in `assignments` or be left out. Nothing
  else can be assigned to a new block, and what was assigned to a block that stays the same has to stay. Otherwise the
  answer is `refused` before anything can be heard.
- A block can be on or off in any snapshot, also in those that never played. If one of those differs from the snapshot
  that the preset is saved with, the pedal plays it once while it builds.

## Values as people read them

`POST /offline-edits/values` tells how the pedal writes a value, such as 7.5 for a knob that is kept as 0.75. That is
the `text` of a knob, which an app may not know for a value that was changed offline. Send a list with the `model` of
the block, the `id` of the knob and the value, for each knob:

    [["HD2_DistMinotaur", 0, 0.75], ["none", 0, 1]]

The answer is a list of texts in the same order, with `null` where nobody knows it:

    ["7.5", null]

It writes nothing, and also works where no edits are taken. Headers and statuses are as with `POST /offline-edits`.
Servers up to 1.3.0 do not know the address. An app can also work the text out by itself, with the
[ways](#how-values-are-written) below.

## Adding blocks

`GET /new-blocks` has what an app needs to add blocks without the server, or change them for others. Not every server
can [send such presets](#presets-with-other-blocks). It is about 60 KB compressed with all of Line 6's models.
Without them the answer is 404, as it is from servers up to 1.3.0. Then, or if `format` is another number than 1, do not
offer it. [Whose data it is](api.md#whose-data-it-is) goes for this copy, too.

    { "format": 1,
      "blocks": { "272": { "block": {…}, "is_on": false, "assignments": […], "ways": [0, null, 3] }, … },
      "ways": [{ "factor": 10.0, "plus": 0.0, "pieces": [{ "pattern": "%.1f" }] }, …] }

| Field | What it is |
|---|---|
| `blocks` | Each block by its number, which is the `model` or the `cab` of the `choices` in `/models` |
| `block` | The block as in `/own-presets`, with every knob where it starts. Its `id`, `part_of`, `lane`, `position` and `enabled` mean nothing yet |
| `is_on`, `assignments` | What a real XL gives some new blocks by itself. The UK Wah 846, for example, starts switched off, with a footswitch and a pedal. Only a few models were tried, so others may get something too. `block` is 0 in those assignments |
| `ways` of a block | For each of its knobs, in the same order, its place in the list `ways` at the end, counted from 0. `null` if the knob has `options`, or if nobody knows how it is written |
| `ways` at the end | [How the pedal writes values](#how-values-are-written) |

The `id` of a block that was added offline is only unique within its preset. `lane` and `position` say where it is.
Nobody knows offline whether the pedal has enough processing power for all blocks, so an app should say so.

### How values are written

A way is one of two things:

- `first` and `words`: a word for each whole number. The first word is for the number `first`.
- `factor`, `plus` and `pieces`: a number. Multiply the value by `factor` and add `plus`. Take the first of the
  `pieces` that the result is in: it is at least `from` and less than `below`, where a piece has them. Multiply the
  result by the `factor` of the piece, if it has one, and write it as the `pattern` of the piece says. Patterns are
  like those of `printf`, such as `%.1f`, `%+d` or `%03d`. Without a pattern, or if the result is in none of the
  pieces, write it with up to two decimals.

A way is only for a knob with the same `min` and `max` as in `block`, as the placeholder presets have knobs of their
own. The server calculates with 32-bit numbers. A program that uses others can get another last digit.
