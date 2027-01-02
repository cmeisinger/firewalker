# Firewalker on the Raspberry Pi

[The README](../README.md#from-nothing-to-a-working-pedal) says how to install it. This is for afterwards: where
things are, how to update, and how to add HTTPS or a Wi-Fi of its own.

There are two packages: `firewalker-pi-64bit.tar.gz` for the 64-bit Raspberry Pi OS, and `firewalker-pi-32bit.tar.gz`
for the 32-bit one, on any Pi. On a Pi that is set up already, `getconf LONG_BIT` says which one it has: `64` or `32`.
If you can choose, take the 64-bit system. The 32-bit package passes the same tests on GitHub's computers, but nobody
has tried it on a real Pi yet, and tracks may be too much for the oldest ones. Releases up to 1.2.2 have no 32-bit
package.

## How it runs

Firewalker starts with the Pi, and again if it ever stops. It uses the standard port, 80, so there is no number to
type. It does not run as root: it has a user of its own, `firewalker-app`, which gets only the right to that port, to
Line 6 pedals and, for the tuner, the tracks and the ideas, to sound.

- **What it keeps** is in `/opt/firewalker`, and an update leaves it alone. To move from another computer, copy
  `backups/`, `favorites.json`, `notes.json`, `blocks.json`, `setlists.json`, `tracks/`, `tracks.json`, `ideas/` and
  `ideas.json` there while it is stopped, as far as you have them. Then run `install.sh` again, which gives them to its
  user and starts it. If you chose a number for **Earlier versions of each preset** on the Pi before, set it to **All
  of them** first. Otherwise the oldest of the copied versions go without a question.
- **How it runs** is in `/etc/firewalker.conf`. It lets in every device on the network, without a passcode, unless
  `--no-passcode` is taken out there. Then phones have to give the passcode in `passcode.txt` once. Delete that file for
  a new one. You also get a new one if the file is damaged. `--view-only` there lets everybody look at the pedal without
  being able to change it. What the server keeps can still be changed: favorites, notes, kept blocks, set lists, tracks,
  ideas, remote storage and the Pi's Wi-Fi. After a change: `sudo systemctl restart firewalker`.
- **Who can reach it.** The connection is not encrypted, so use it on a network you trust. Other websites cannot
  reach it, even from a browser on the same network, and it serves no files but its own.
  No one device can take all of its connections.
- **On a phone,** Share, then Add to Home Screen in Safari gives it an icon.
- **Another name** needs a DNS record that leads to the Pi's address at home, and the server has to know it:
  `sudo sh firewalker/install.sh pedal.example.com` the first time, or `--name pedal.example.com` in that file.
  All other public names are refused, so that a hostile website cannot reach the pedal through one.
- **The tuner, the tracks and the ideas** need `alsa-utils`, which the installer adds. If it could not: `sudo apt
  install alsa-utils`.
- **What it says** is shown by `journalctl -u firewalker`.
- **To start sooner**, `install.sh` leaves out what the app does not need, from the next start on: cloud-init, once it
  has set up a new Pi, and with HTTPS the wait for a network. If something else on that Pi needs them, undo it with
  `sudo rm /etc/cloud/cloud-init.disabled` and `sudo systemctl enable NetworkManager-wait-online`. The next update
  leaves them out again.

## Updates from the app

From 1.1.0 on, **Settings**, then **Updates**, installs a newer release on a Raspberry Pi, and checks the installed
files. Versions 1.1.0 to 1.2.1 can no longer do this, because the project has a new name on GitHub. Update those once by
hand, as below. [The manual](manual.md#updates) says what it does and what it cannot know. The app may not change its
own program: it only leaves a wish in `/run/firewalker/update`. `pi/update.py` runs beside it as root and decides for
itself. It installs nothing but the newest release of this project, never an older one, and only if the SHA-256 is
right. It fetches the same kind of package as the one that is installed, 64-bit or 32-bit. Opening Settings asks GitHub
by itself whether there is a newer one, at most once an hour.

- **To go back by hand** to the version before: `sudo sh /usr/local/lib/firewalker/previous/install.sh`. Before you go
  back to 1.4.0 or older, take `--try-offline-blocks` out of `/etc/firewalker.conf` if it is there, and for 1.3.0 or
  older `--try-offline-edits` as well
- **What it did** is shown by `journalctl -u firewalker-update`.
- **To switch it off**: `sudo systemctl disable --now firewalker-update.path`. Installing a version by hand switches it
  on again

**By hand,** or to go back to an older one, do steps 3 and 4 of [the
installation](../README.md#from-nothing-to-a-working-pedal) with the address of the file that you want: each
[release](https://github.com/cmeisinger/firewalker/releases) has its own packages. What is yours in `/opt/firewalker`
stays, Line 6's files too. In 1.0.0 the file is called `firewalker-pi.tar.gz`, and it is for the 64-bit system as well.

## A new Pi, or another one

All that makes a Pi what it is, in this order. Each step can be done again, and shows nothing secret:

1. The system and the package, as in steps 2 and 3 of [the
   installation](../README.md#from-nothing-to-a-working-pedal). Unpack it with `tar -xf firewalker-pi-64bit.tar.gz`, or
   `32bit` for that system.
2. `sudo sh firewalker/install.sh pedal.example.com` installs the app, what the tuner, the tracks, the ideas and the
   Wi-Fi need, and starts it. At the end it says what is not set up yet. Leave the name out if you have none. Then copy
   Line 6's files as in step 5 there.
3. `sudo sh firewalker/https.sh pedal.example.com`, for HTTPS. The name has to lead to the address of this Pi.
4. `sudo sh firewalker/wifi.sh setup`, for a Wi-Fi of its own.
5. In the app, under Settings, then Remote storage, type the key again and restore from S3, if you use it. Your
   ideas come back too, if they were copied there.

Passwords and keys are never copied, so you type them again. Whoever updates the Pi over SSH needs their key in
`~/.ssh/authorized_keys` there. That, and whether `sudo` asks for a password, is up to you: no script changes it.

## With HTTPS

    sudo sh firewalker/https.sh pedal.example.com

gets a certificate for that name from Let's Encrypt, which renews itself, and puts nginx in front of the app. The
name has to be in Amazon Route 53: a Pi at home cannot be reached from the internet, so the proof goes into the
name's DNS. It asks for an AWS key, which stays on the Pi in `/etc/letsencrypt/firewalker-aws`. Make a user in IAM only
for this, with these rights, and with your own zone's ID and name:

```json
{
  "Version": "2012-10-17",
  "Statement": [
    {
      "Effect": "Allow",
      "Action": ["route53:ListHostedZones", "route53:GetChange"],
      "Resource": "*"
    },
    {
      "Effect": "Allow",
      "Action": "route53:ChangeResourceRecordSets",
      "Resource": "arn:aws:route53:::hostedzone/YOURZONEID",
      "Condition": {
        "ForAllValues:StringEquals": {
          "route53:ChangeResourceRecordSetsNormalizedRecordNames": ["_acme-challenge.pedal.example.com"],
          "route53:ChangeResourceRecordSetsRecordTypes": ["TXT"]
        }
      }
    }
  ]
}
```

The name then leads to HTTPS. The Pi's address and its `.local` name go on working without it, also when the
internet is gone. The app then no longer has the right to use low ports. To do without nginx again, take
`--listen 127.0.0.1:8088` out of `/etc/firewalker.conf`, switch nginx off and run `install.sh`. Every certificate is in
public lists, so the name can be found there, but not the app.

If you set this up with version 1.3.0 or older, do it once more after updating, with your own name:

    sudo sh /usr/local/lib/firewalker/package/https.sh pedal.example.com

Otherwise, what an app sends to that name without `https://` in front can get lost on the way.

Do not make it reachable from the internet, not even with HTTPS: it is made for the devices in your own network.

## A Wi-Fi of its own

For playing where there is no Wi-Fi, the Pi can have its own. Set it up once, at home. It asks for a name and a
password:

    sudo sh firewalker/wifi.sh setup

It starts by itself about a minute after the Pi finds no network that it knows, and can be chosen under Settings, then
Wi-Fi. The app has the same address there as at home if it has a name of its own, and always `http://10.73.71.1`. The
phone will say that this network has no internet: stay on it.
Switched on again, the Pi looks for the network at home first.

While it is on, the Pi can also join a network nearby for the internet. The app can then be opened from both, and shows
its address on the other one. Everybody there can use it unless it has a passcode, but reaches nothing else on the Pi.
The Pi forgets that network and its password when it leaves it or is switched off. Networks with a page to sign in on do
not work.

The app itself may not change the network. It leaves a wish in `/run/firewalker`, and `wifi.sh` carries it out.

## Line 6's files

A real pedal needs `line6-data/`, because it describes its blocks by number, and these files say what the numbers mean.
As long as they are not there, the server shows a page that asks for them in place of the app.

Open that page on the PC or Mac that has HX Edit, say yes to using the files only for yourself, and choose HX Edit's
folder:

- On Windows it is `C:\Program Files (x86)\Line6\HX Edit\res`.
- On a Mac it is inside the program: in Finder, Applications, Line6, hold Control and click HX Edit, Show Package
  Contents, Contents. Copy the folder Resources from there to the desktop, and choose the copy.

The browser sends only the lists of models and controls and their pictures (`HX_ModelCatalog.json`,
`HelixControls.json`, `Helix.sym`, `*.models` and `icons_models/*.png`, about 18 MB) to the server, and nothing to the
internet. The server uses them only once all have arrived and can be read, and then takes no others. Everybody in your
network can open that page while it is there, so copy them soon.

**After an update to HX Edit** they have to be copied again. Only somebody who can log in to the Pi can start that:

    sudo rm -r /opt/firewalker/line6-data
    sudo systemctl restart firewalker

Then the page is back. Until the files are copied, only the pretend pedal works. Your presets, backups and favorites are
not touched.

With a `line6-data` folder on another computer, `scp -r line6-data you@firewalker.local:firewalker/` and then
`sudo sh firewalker/install.sh` on the Pi do the same.

**These files belong to Line 6.** They are not in this project, and its license does not cover them. We
cannot give you permission to copy them. HX Edit's own license applies: read it first (`license.txt` in HX Edit's folder
on Windows). Do not pass them on, do not put them into a repository, and do not send them with a report of a problem.
Git ignores the folder, and the package for the Pi never has them.

## Log levels

`--log-level` in `/etc/firewalker.conf` sets how much the server prints, or `FIREWALKER_LOG` in the environment. If both
are there, the option counts. Each level also has what those above it have:

| Level | What it adds |
|---|---|
| `error` | What was asked for and did not happen, such as a backup that was not finished |
| `warn` | What went wrong and is tried again, such as a lost pedal or copying to S3 |
| `info` | Connecting to the pedal, where the real names came from, and stopping. This is the default |
| `debug` | What phones ask for, the changes that the pedal announces, and how many files went to S3 |
| `trace` | Everything the pedal announces, to work out how it behaves |

`--log` is short for `--log-level debug`. The address, the passcode and what keeps the server from
starting are printed at every level.
