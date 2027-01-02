# Backups, S3 and files

What the app copies, where it goes, and how it comes back. [The manual](manual.md#backups) says how to use it.

## Backups

**Settings**, then **Backups**, lists every backup, makes new ones, and puts them back. Each is a new
dated folder in `backups/`:

- **Back up presets** copies all 128, byte for byte as the pedal stores them, then reads
  them all again to check the copies.
- **Full system backup** adds the global settings, the impulse responses (as `.wav` files)
  and the favorite blocks. That is what HX Edit's own backup holds, except for your own
  defaults for new blocks, which the app cannot read. The files are not HX Edit's kind,
  so each program can only restore its own.
- **Automatic** ones are the same as full ones. The server makes one each day, once nobody has touched the pedal for a
  minute in the first 10 minutes after it is switched on, or for half an hour later on. Turning its volume knob does not
  count. It takes about 20 seconds, and stops at once if somebody uses the pedal. It waits while a track plays or an
  idea is recorded. It is kept only if something is different from the last full one. After about a month it goes again,
  but the newest one from before that stays, and so does any whose folder you gave a name of your own.

Each time you save from the app, the version being replaced is copied to
`backups/before saving/` first. If that fails, nothing is saved. Saving on the
pedal itself keeps no copy.

Changes that are not saved are written to `backups/.unsaved.json` a few seconds after the last one. If the pedal is
switched off, the Live page offers them the next time, whatever preset it starts with. They only come back on top of
the preset they were made to: if that is another one meanwhile, they go with its earlier versions. **Leave them** does
the same. Saving them, or loading another preset, removes the file. It is not copied to S3.

**Earlier versions…** on the Live page lists how the preset in that slot once was, from these copies and from every
backup, each version only once. **Hear it** plays one as a change that is not saved, so Undo takes it back. Unsaved
changes are added to the list before that, and also when somebody loads another preset in the app without saving, or
replaces the one that is playing. Changes that are left behind on the pedal itself are not. **Put back** saves the
version, and first copies what is there. The list goes by the slot, so after a move it can have another preset's
versions. It shows the name of each.

**Keep at most** on the Backups page says how many backups there may be. As long as it says **All of them**, only
automatic ones are ever deleted, after about a month, and nothing on S3. With a number, old ones of whatever kind go
whenever there are more, the oldest first:

- The newest full one of each pedal always stays, as ten copies of single presets could otherwise push it out. So do the
  one made last, and the one that was last restored from.
- Each offline change that an app sends makes one of what it replaces, called "before sending". If these are more than
  half of your number, the oldest of them go before the others. What they have also stays under **Earlier versions**.
- If the backups of several pedals are on one server, S3 keeps the newest full one of each as long as it is also here,
  and otherwise only the newest of all.
- S3 is counted by itself, and only if copying is on. What is gone here is no reason to delete it there, so a folder
  that is lost does not empty the bucket. The server only counts and deletes what it copied there itself or restored
  from there, as `remote-storage.json` says. Anything else that an earlier server left stays until you delete it. Two
  servers in one folder of S3 could delete each other's backups after a restore, so give each a folder of its own.
- Everybody who can open the app can choose that number. **Turn on versioning for the bucket** before you do: it keeps
  what was deleted as an old version, until the bucket's own rules remove that.
- The single copies in `backups/before saving/` are not counted, as they have
  [a number of their own](#how-many-earlier-versions-are-kept). A backup is not counted either, and stays, if you give
  its folder a name of your own, even if you only add a word to it.
- Nothing goes while something is being backed up or restored. After **Restore from S3** there can be more, until the
  next new backup.

### How many earlier versions are kept

**Earlier versions of each preset** on the Backups page says how many copies `backups/before saving/` may have of each
slot: 10, unless you choose another number or **All of them**. When there are more, the oldest are deleted for good:

- The newest copy of something that was saved always stays, as ten changes that were never saved could otherwise push
  out all of those. So does the copy made last, in case the server's clock is wrong. With a very small number, a slot
  can therefore have one or two more.
- Copies that are the same count once. If a slot has too many files, the older ones of these go first, and others only
  if that is not enough.
- While somebody listens to a version or keeps tries, none of that slot goes until another preset is loaded.
- As long as nobody chose a number, only as many of a slot go as the server itself has just added there. If a slot has
  more than 10 for another reason, nothing goes until somebody chooses, such as after an update from 1.5.0 or older, or
  if you copied files into the folder. Older copies of a sound that is there again do not count for this, and may go.
- Nothing goes either if **Restore from S3** brings back more than the number you chose, or if the file with your
  choice, `.versions-at-most`, cannot be read or makes no sense. Then somebody has to choose again.
- If you did choose a number, it also counts for copies that you put into the folder. Choose **All of them** before you
  copy many there.
- On S3 nothing is deleted. Every copy that was sent there stays.
- Files that you put into that folder yourself neither count nor go, unless they are named like the server's own.
- Nothing goes while something is being backed up or restored.
- Everybody who can open the app can choose that number.

## Restoring

Restoring puts back one preset, one part of a full backup, or all of it. It first compares,
then copies everything it is about to replace to a folder of its own, which shows up in the
list, so what it replaced can be put back. Only then does it write, one thing at a time, and only
what differs. It reads each one back and stops at the first that is not as it should be,
except that settings the pedal does not take are counted and skipped. Preset slots that
were empty in the backup are emptied. If a restore only fills empty preset slots, no folder is made, as there is nothing
to put back. Impulse responses and favorite blocks added since then stay, and those that a restore put into free slots
stay if you put the rest back. If the preset that is playing is replaced, it is loaded again. If the server stops while
it writes, such as in a power cut, the Backups page says so once the server runs again. Then start the restore again.
After a move, a copy or an import that was cut short, put back the newest backup called "Replaced or deleted" if the
page names it. If it does not, nothing was replaced. The tempo, and where the volume knob stands, are not treated as
settings.

## Remote storage

Settings > Remote storage keeps a copy in S3 of what the server has: the backups, with all presets, settings, impulse
responses and favorite blocks of the pedal, the starred presets, the notes, the blocks kept in the app, the set lists,
the backing tracks, the ideas, and how a Raspberry Pi is set up. The server makes a full backup of the pedal by itself
once a day. It sends what is new every minute or so, by itself, and nothing waits for it. It deletes nothing there by
itself, except old backups if **Keep at most** has a number. The passcode is not copied. All of this goes on with
`--view-only` too, which only keeps the pedal from being changed. While copying is on, the server also reads the pedal's
impulse responses after connecting and after each change to them, but not while a track plays or an idea is recorded. If
they are not as in the newest copy, it makes a new one, which is in the list under Settings > Backups like any other.

To set it up:

1. Make a bucket, and leave its public access blocked.
2. Make a key for that bucket alone. This policy allows everything that the app can do there, and nothing outside the
   bucket. Write the name of yours in place of `my-pedal`, in both lines:

   ```json
   {
     "Version": "2012-10-17",
     "Statement": [
       { "Effect": "Allow", "Action": "s3:ListBucket", "Resource": "arn:aws:s3:::my-pedal" },
       { "Effect": "Allow", "Action": ["s3:PutObject", "s3:GetObject", "s3:DeleteObject"],
         "Resource": "arn:aws:s3:::my-pedal/*" }
     ]
   }
   ```

   To only copy, `s3:PutObject` is enough. You can leave out the others:

   - **Restore from S3** and the page **Ideas on S3** need both `s3:GetObject` and `s3:ListBucket`. Without them, the
     server cannot see the lists of an earlier one either, and replaces them.
   - Deleting needs `s3:DeleteObject`: of ideas on **Ideas on S3**, for which the server also needs `s3:ListBucket`,
     and of old backups if **Keep at most** has a number. Without `s3:DeleteObject`, copying goes on, and the
     Backups page says that the old ones stay.
3. Type the key into the app, on the same page. The server keeps it in `s3-keys.json`, which git
   ignores, and which on a Pi only its own user can read. The app shows its access key ID, but never
   the secret, and neither is copied to S3. The connection to the server is not encrypted, so type
   it on a network you trust.
4. Fill in the bucket's ARN, such as `arn:aws:s3:::my-pedal`, and its region, and switch it on. The
   ARN is in Amazon's console, under the bucket's Properties. Just the bucket's name works as well.

On a Raspberry Pi, how it is set up goes into `system/`: `/etc/firewalker.conf`, and the
files that the installer wrote for nginx, systemd, the USB port and the Wi-Fi. Keys, passwords and certificates stay
out, and so does a file that somebody wrote a password or a secret into. **Restore from S3** leaves these files alone,
as nobody with access to the bucket should be able to change how the Pi works. On a new Pi, run the installer, which
makes them again, and compare them with the copies.

If no key was typed, the server looks where Amazon's own tools do: in `AWS_ACCESS_KEY_ID` and
`AWS_SECRET_ACCESS_KEY`, and then under `[default]` in `.aws/credentials` in your home folder.

For storage that is not Amazon's but works like it, set `AWS_ENDPOINT_URL` to its `https://`
address before starting the server. The choices, and what was copied, are in
`remote-storage.json`.

Ideas go after everything else, as they are large: a minute takes about 20 MB, and Amazon charges for the room. The
server keeps up to 5 GB, but S3 can have more, as ideas that were only deleted on the server stay there. Each has up to
three files under `ideas/`: the sound, the guitar only, and a small one with its name, its preset, when it was made and
how long it is. Nothing is sent while a track or an idea plays or something is recorded, as that could make it click. A
file that was on its way then is sent again later.

**Ideas on S3**, at the end of the Ideas page, lists them, copies them back to the server and deletes them there, also
while copying is off. One that comes back is under Ideas again, to play or to download. It waits while something plays
or is recorded. Everybody who can open the app can do all that. What is deleted on one side stays on the other, unless
you choose to delete both. With versioning on for the bucket, what was deleted there is kept as an old version, and can
be brought back at Amazon.

**Restore from S3**, under Settings > Remote storage, brings back everything but how the Pi is set up, such as after
moving to another computer. The server goes on running. It fetches the backups, backing tracks and ideas that are
missing here, also ideas that were deleted only from the server, and adds the starred presets, notes, kept blocks and
set lists to those here. Ideas for which the server has no room stay on S3. A kept block with a name that is here
already is left out. So is a set list that is still here, even if it was changed since. Another one with the same name
gets a number, such as "Friday (2)". It replaces and deletes nothing here, and changes nothing on the pedal. For that,
open one of the backups under Settings > Backups. A file counts only once it has arrived whole, and names that would
lead elsewhere are skipped.

The files with the stars, notes, kept blocks, set lists and tracks change, so the newest replaces the one on S3. A
server that finds files of another one there, such as of the one it replaces, first puts those aside under `earlier/`,
and **Restore from S3** looks there too. The same happens after a file here was damaged. So it does not matter if a new
server is used before its restore. A star, note, kept block, set list or track that was removed here only comes back if
one of those earlier files has it.

Restoring from a real S3 bucket has only been tried out as follows, which changes nothing. To know beforehand that it
would work for you, do the same:

    firewalker --try-restore

It does the same into a new temporary folder, reads every file, compares it with the one here if there still is one,
says what came back and what is missing or different, removes the folder, and stops. It leaves out the backing tracks
and the ideas, which are large, and only says how many of them were copied. It only reads from S3, changes nothing here,
and needs no pedal, so the server can go on running. On a Pi, run it as the app's own user, with the folder on the SD
card, as `/tmp` can be in memory:

    sudo -u firewalker-app env TMPDIR=/var/tmp /opt/firewalker/firewalker --try-restore

It needs as much free space as everything on S3 takes, without the tracks and ideas. Ctrl+C stops it and removes the
folder too. If `AWS_ENDPOINT_URL` or Amazon's own variables are set for the server, set them for this as well.

## Files

**Settings**, then **Files**, saves a preset (`.hlx`) or the whole setlist (`.hls`) in HX Edit's format.
Each preset in it also has the pedal's own copy, so **Import** puts it back exactly as it was. A file
made by HX Edit has no such copy. Its presets are put together block by block, with their settings and
the tempo, but without snapshots, footswitches and other assignments. The app says so before
anything is written. Whatever an import replaces is first copied to `backups/`.
