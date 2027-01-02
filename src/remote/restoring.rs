//! Brings what is in S3 back to the running server: the backups that are missing
//! here, the starred presets, the notes, the set lists, the backing tracks and the ideas. Nothing that is here is
//! replaced or deleted.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use serde::de::DeserializeOwned;

use super::{AT_ONCE, Choice, Inner, version_of};
use crate::backup::{Library, REPLACED};
use crate::favorites::NOTES;
use crate::keeping::read_kept;
use crate::kept_blocks::{BLOCKS, KeptBlock};
use crate::log;
use crate::notes::ByPreset;
use crate::s3::{Bucket, Found};
use crate::setlists::{SETLISTS, Setlist};
use crate::tracks;
use std::time::SystemTime;

/// The lists that change, and so are replaced there.
pub(super) const LISTS: [&str; 5] = ["favorites.json", NOTES, BLOCKS, SETLISTS, tracks::LIST];
/// Where the lists of earlier servers are put aside there, each in a folder called by the time.
const EARLIER: &str = "earlier";
/// How many of those are looked at, from the newest on.
const MOST_EARLIER: usize = 30;
/// Where files go until they have arrived whole.
pub(super) const ARRIVING: &str = "remote-storage.partial";
/// Says what is in a backup. One without it does not count yet.
pub(super) const INDEX: &str = "/backup.json";
/// Far more than anything a pedal holds, in bytes.
const LARGEST: u64 = 32 * 1024 * 1024;

/// Where things come back from, and where they go.
pub(super) struct Origin<'a> {
    pub home: &'a Path,
    /// Where files are until they are whole.
    pub arriving: &'a Path,
    pub bucket: &'a Bucket,
    pub choice: &'a Choice,
    /// Of the choices, to tell whether it still counts.
    pub turn: u64,
}

impl Inner {
    /// Fetch everything that is missing. Says how many files that was. An error
    /// without words means that something else was chosen meanwhile.
    pub(super) fn restore(&self, home: &Path) -> Result<usize, Option<String>> {
        let (choice, turn) = {
            let now = self.now();
            (now.kept.choice.clone(), now.turn)
        };
        let bucket = Bucket::new(&choice.bucket, &choice.region, &self.access())?;
        let start = there(&choice, "");
        let mut missing = vec![];
        for file in bucket.list(&format!("{start}backups/"))? {
            let name = file.name.strip_prefix(&start).unwrap_or_default();
            let is_new = fs::symlink_metadata(home.join(name)).is_err();
            if is_backup(name) && is_new && file.size <= LARGEST {
                missing.push(name.to_string());
            }
        }
        // A backup counts from when its index is there, so those come last.
        missing.sort_by_key(|name| (name.ends_with(INDEX), name.clone()));
        let [starred, noted, blocks, setlists, listed] =
            lists_there(&bucket, &choice, self.sounds.tracks.is_some())?;
        self.now().waiting = missing.len();

        let arriving = home.join(ARRIVING);
        let origin = Origin {
            home,
            arriving: &arriving,
            bucket: &bucket,
            choice: &choice,
            turn,
        };
        let fetched = self.fetch_backups(&origin, &missing);
        let others = fetched.and_then(|()| {
            let (mut files, mut damaged) = (0, vec![]);
            for name in &starred {
                match fetch_kept::<BTreeSet<u8>>(&arriving, &bucket, name, "favorites")? {
                    Some(starred) => files += usize::from(self.favorites.add(&starred)?),
                    None => damaged.push("The copy of the favorites is damaged."),
                }
            }
            for name in &noted {
                match fetch_kept::<ByPreset>(&arriving, &bucket, name, "notes")? {
                    Some(notes) => files += usize::from(self.favorites.notes.add(notes)?),
                    None => damaged.push("The copy of the notes is damaged."),
                }
            }
            for name in &blocks {
                match fetch_kept::<Vec<KeptBlock>>(&arriving, &bucket, name, "blocks")? {
                    Some(blocks) => files += usize::from(self.favorites.blocks.add(blocks)?),
                    None => damaged.push("The copy of your kept blocks is damaged."),
                }
            }
            for name in &setlists {
                match fetch_kept::<Vec<Setlist>>(&arriving, &bucket, name, "setlists")? {
                    Some(lists) => files += usize::from(self.favorites.setlists.add(lists)?),
                    None => damaged.push("The copy of the set lists is damaged."),
                }
            }
            let (songs, trouble) = self.fetch_tracks(&origin, &listed)?;
            damaged.extend(trouble);
            damaged.dedup();
            let (came, trouble) = self.fetch_ideas(&origin)?;
            if damaged.is_empty() {
                let mut now = self.now();
                if now.turn == turn && self.sounds.tracks.is_some() {
                    now.kept.replaceable = LISTS.map(String::from).into();
                    self.store(&now.kept)?;
                }
            }
            damaged.extend(trouble);
            if damaged.is_empty() {
                Ok(files + songs + came)
            } else {
                Err(Some(format!(
                    "{} Everything else is back.",
                    damaged.join(" ")
                )))
            }
        });
        // Only ever holds what was on its way.
        let _ = fs::remove_dir_all(&arriving);
        Ok(missing.len() + others?)
    }

    /// Fetch what is missing of the backups. None of the earlier versions among them goes again before somebody was
    /// asked, as they may be more than are kept.
    fn fetch_backups(&self, origin: &Origin, missing: &[String]) -> Result<(), Option<String>> {
        let versions = format!("backups/{REPLACED}/");
        if !missing.iter().any(|name| name.starts_with(&versions)) {
            return self.fetch_all(origin, missing, AT_ONCE, LARGEST);
        }
        let library = Library::new(origin.home.join("backups"));
        library.hold_versions().map_err(Some)?;
        let fetched = self.fetch_all(origin, missing, AT_ONCE, LARGEST);
        library.ask_about_versions().map_err(Some)?;
        fetched
    }

    /// Fetch the songs that are missing. Says how many came, and what is wrong with the others.
    fn fetch_tracks(
        &self,
        origin: &Origin,
        lists: &[String],
    ) -> Result<(usize, Option<&'static str>), Option<String>> {
        let Some(tracks) = &self.sounds.tracks else {
            return Ok((0, None));
        };
        let songs = there(origin.choice, tracks::FOLDER) + "/";
        if lists.is_empty() {
            return Ok((0, None));
        }
        let (mut listed, mut is_damaged) = (vec![], false);
        for list in lists {
            match fetch_kept::<tracks::Kept>(origin.arriving, origin.bucket, list, "tracks")? {
                Some(kept) => listed.extend(kept.tracks),
                None => is_damaged = true,
            }
        }
        let there: BTreeMap<_, _> = origin
            .bucket
            .list(&songs)?
            .into_iter()
            .map(|file| (file.name, file.size))
            .collect();
        let (mut missing, is_full) = tracks.missing(listed);
        let count = missing.len();
        // Another size is another file, and the list says how much room they need.
        missing.retain(|track| there.get(&format!("{songs}{}", track.id)) == Some(&track.bytes));
        let trouble = if is_damaged {
            Some("The copy of the list of tracks is damaged.")
        } else if is_full {
            Some("There is no room for some of the tracks.")
        } else {
            (missing.len() < count).then_some("Some of the tracks are not there.")
        };
        let names = missing
            .iter()
            .map(|t| format!("{}/{}", tracks::FOLDER, t.id));
        // One that came the last time, when something went wrong after it, is here already.
        let names = names.filter(|name| fs::symlink_metadata(origin.home.join(name)).is_err());
        let names: Vec<_> = names.collect();
        self.now().waiting = names.len();
        let fetched = self.fetch_all(origin, &names, 1, tracks::LARGEST);
        // Also if it did not get to the end.
        let added = tracks.add(missing)?;
        fetched?;
        Ok((added, trouble))
    }

    /// Fetch these, and put each in its place once it is whole.
    fn fetch_all(
        &self,
        origin: &Origin,
        missing: &[String],
        at_once: usize,
        largest: u64,
    ) -> Result<(), Option<String>> {
        let Origin {
            home,
            arriving,
            bucket,
            choice,
            turn,
        } = *origin;
        let trouble = |e: std::io::Error| format!("This could not be stored on the server: {e}");
        fs::create_dir_all(arriving).map_err(trouble)?;
        for some in missing.chunks(at_once) {
            let files: Vec<_> = (0..some.len())
                .map(|place| arriving.join(place.to_string()))
                .zip(some.iter().map(|name| there(choice, name)))
                .collect();
            let (arrived, problem) = bucket.get(&files, largest);
            for (name, (new, _)) in some.iter().zip(&files).take(arrived) {
                let place = home.join(name);
                if let Some(folder) = place.parent() {
                    fs::create_dir_all(folder).map_err(trouble)?;
                }
                // The pedal may have been backed up meanwhile.
                if fs::symlink_metadata(&place).is_err() {
                    fs::rename(new, &place).map_err(trouble)?;
                }
            }
            let mut now = self.now();
            if now.turn != turn {
                return Err(None);
            }
            // They came from there, so they need not go there again.
            let known = some[..arrived].iter();
            let known = known.filter_map(|name| {
                let about = fs::symlink_metadata(home.join(name)).ok()?;
                Some((name.clone(), version_of(&about)))
            });
            now.kept.copied.extend(known);
            now.waiting -= arrived;
            self.store(&now.kept)?;
            if let Some(problem) = problem {
                return Err(Some(problem));
            }
        }
        Ok(())
    }
}

/// The names of what is there of each of the lists: the one that counts, and then the earlier ones,
/// from the newest on. A trial wants to know whether the one that counts is as it should be, and
/// does without the others.
fn lists_there(
    bucket: &Bucket,
    choice: &Choice,
    wants_earlier: bool,
) -> Result<[Vec<String>; LISTS.len()], String> {
    let mut earlier = vec![];
    if wants_earlier {
        earlier = bucket.list(&(there(choice, EARLIER) + "/"))?;
    }
    // Only the ones that were put there by a server. Others could push those out.
    let now = super::seconds_since_1970(SystemTime::now());
    let put_aside_at = |file: &Found| {
        let time = file.name.rsplit('/').nth(1)?.parse::<u64>().ok()?;
        (file.size <= LARGEST && time <= now).then_some(time)
    };
    earlier.retain(|file| put_aside_at(file).is_some());
    // By the number: as text, 9 comes after 1700000000.
    earlier.sort_by_key(|file| Reverse(put_aside_at(file)));
    let mut found = [const { vec![] }; LISTS.len()];
    for (place, list) in LISTS.iter().enumerate() {
        let now = there(choice, list);
        let is_there = bucket.list(&now)?.iter().any(|file| file.name == now);
        found[place].extend(is_there.then_some(now));
        let end = format!("/{list}");
        let older = earlier.iter().filter(|file| file.name.ends_with(&end));
        let many = older.clone().count();
        if many > MOST_EARLIER {
            log::warn(format_args!(
                "Of {many} earlier copies of {list}, only the newest {MOST_EARLIER} are used"
            ));
        }
        found[place].extend(older.take(MOST_EARLIER).map(|file| file.name.clone()));
    }
    Ok(found)
}

/// Put a list that is there under another name, unless it is the same as this `file`.
pub(super) fn put_aside(
    bucket: &Bucket,
    choice: &Choice,
    name: &str,
    file: &Path,
    folder: &Path,
    now: u64,
) -> Result<(), String> {
    let place = there(choice, name);
    let is_there = |f: &Found| f.name == place && f.size <= LARGEST;
    if !bucket.list(&place)?.iter().any(is_there) {
        return Ok(());
    }
    let trouble = |e: std::io::Error| format!("This could not be stored on the server: {e}");
    fs::create_dir_all(folder).map_err(trouble)?;
    let old = folder.join(name);
    if let Some(problem) = bucket.get(&[(old.clone(), place)], LARGEST).1 {
        return Err(problem);
    }
    if fs::read(&old).map_err(trouble)? == fs::read(file).map_err(trouble)? {
        return Ok(());
    }
    let aside = there(choice, &format!("{EARLIER}/{now}/{name}"));
    bucket.put(&[(old, aside)]).1.map_or(Ok(()), Err)
}

/// Read one of the small files that are there. `None` if it makes no sense. What is here already is
/// added to, so it does not go straight in its place.
fn fetch_kept<T: DeserializeOwned>(
    arriving: &Path,
    bucket: &Bucket,
    name: &str,
    what: &str,
) -> Result<Option<T>, Option<String>> {
    let file = arriving.join(what);
    let (_, problem) = bucket.get(&[(file.clone(), name.into())], LARGEST);
    if let Some(problem) = problem {
        return Err(Some(problem));
    }
    let read = fs::read(file).map_err(|e| e.to_string())?;
    Ok(serde_json::from_slice(&read).ok())
}

/// Whether one of the lists is here and makes sense.
pub(super) fn is_readable(home: &Path, name: &str) -> bool {
    fn reads<T: DeserializeOwned>(file: &Path) -> bool {
        matches!(read_kept::<T>(file), Ok(Some(_)))
    }
    let file = home.join(name);
    match name {
        NOTES => reads::<ByPreset>(&file),
        BLOCKS => reads::<Vec<KeptBlock>>(&file),
        SETLISTS => reads::<Vec<Setlist>>(&file),
        tracks::LIST => reads::<tracks::Kept>(&file),
        _ => reads::<BTreeSet<u8>>(&file),
    }
}

/// The name that something here has there.
pub(super) fn there(choice: &Choice, name: &str) -> String {
    match choice.folder.as_str() {
        "" => name.to_string(),
        folder => format!("{folder}/{name}"),
    }
}

/// Whether a file with this name belongs among the backups. Anybody who can put
/// files in the bucket can name them, so nothing may lead anywhere else.
fn is_backup(name: &str) -> bool {
    let parts: Vec<_> = name.split('/').collect();
    let is_plain = |part: &&str| {
        let bad = |c: char| c.is_control() || "\\:*?\"<>|".contains(c);
        // Windows takes these for devices, whatever comes after the dot.
        let device = part.split('.').next().unwrap_or_default().trim();
        let device = device.to_ascii_uppercase();
        let numbered = |start| device.len() == 4 && device.starts_with(start);
        !part.is_empty()
            && part.len() <= 200
            && !part.starts_with('.')
            && !part.ends_with(['.', ' '])
            && !part.contains(bad)
            && !["CON", "PRN", "AUX", "NUL"].contains(&device.as_str())
            && !numbered("COM")
            && !numbered("LPT")
    };
    // Copies made before saving are kept in a folder that is not a backup, and must not look like one.
    let in_copies = parts
        .get(1)
        .is_some_and(|p| p.eq_ignore_ascii_case(REPLACED));
    let is_index = |part: &&str| part.eq_ignore_ascii_case(&INDEX[1..]);
    let is_fake = in_copies && parts.get(2).is_none_or(is_index);
    let is_deep = (2..=4).contains(&parts.len());
    parts[0] == "backups" && is_deep && !is_fake && parts.iter().all(is_plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_only_come_back_among_the_backups() {
        for good in [
            "backups/2026-12-22 13.54.31 all presets/backup.json",
            "backups/before saving/01A Größe (2) [x].hxpreset",
            "backups/COMBO.hlx",
        ] {
            assert!(is_backup(good), "{good}");
        }
        for bad in [
            "",
            "backups",
            "backups/",
            "passcode.txt",
            "favorites.json",
            "backups/../passcode.txt",
            "backups/a/../../../x",
            "backups//x",
            "backups/..\\..\\x",
            "/backups/x",
            "backups/C:/x",
            "backups/x:hidden",
            "backups/.ssh",
            "backups/nul.txt",
            "backups/COM1",
            "backups/a/b/c/d",
            "backups/trailing.",
            "backups/new\nline",
            "backups/before saving",
            "backups/before saving/backup.json",
            "backups/Before Saving/BACKUP.json",
        ] {
            assert!(!is_backup(bad), "{bad}");
        }
    }
}
