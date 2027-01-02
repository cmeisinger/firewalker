//! How many earlier versions of each preset are kept in the folder with what was saved over, and which ones go.
//!
//! Some of them are the only copy of a sound. So nothing goes until either somebody chose a number, or there are not
//! more than the usual one whenever the server starts.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, ErrorKind};
use std::sync::{Mutex, MutexGuard, PoisonError};

use chrono::{Days, Local, NaiveDateTime};

use super::{Library, NEVER_SAVED, REPLACED, REPLACED_AT, REPLACED_AT_LENGTH, own_file, trouble};
use crate::device::{Result, slot_label};
use crate::keeping;
use crate::log;
use crate::xl::PRESETS;

/// The file that says how many. Without it, nobody was asked yet.
const MOST: &str = ".versions-at-most";
/// What it says if all are kept, and what is before a number that nobody chose. None may go while it is asked for, and
/// while old ones are coming back from S3.
const ALL: &str = "all";
const UNASKED: &str = "usual ";
const ASK: &str = "ask ";
const WAIT: &str = "wait ";
/// How many are kept unless somebody chose another number. The owner asked for this one.
pub const USUAL: usize = 10;
/// Held while somebody decides or something goes, so that nothing goes by a number that no longer counts.
static DECIDING: Mutex<()> = Mutex::new(());
/// What somebody may choose.
pub const CHOICES: std::ops::RangeInclusive<usize> = 1..=1000;

/// How many earlier versions of each preset are kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limit {
    All,
    Most(usize),
    /// There are more than this somewhere, and nobody said yet whether those may go. So all stay.
    Asked(usize),
}

/// One that goes: its file, its slot, and when it was kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Going {
    pub file: String,
    pub index: usize,
    pub kept: NaiveDateTime,
}

/// What the file says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Written {
    Chosen(Limit),
    /// The usual number counts, as there were not too many. Nobody was asked.
    Unasked(usize),
    /// Nobody was asked yet, or that is open. It counts by itself once there are not too many.
    Open(usize),
    /// Old ones are coming back.
    Waiting(usize),
    /// It makes no sense. Nobody knows what was chosen, and that could have been more.
    Unknown,
}

fn deciding() -> MutexGuard<'static, ()> {
    DECIDING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One of the copies in a slot.
struct Copy {
    file: String,
    kept: NaiveDateTime,
    bytes: Vec<u8>,
    stays: bool,
}

impl Library {
    /// How many earlier versions of each preset to keep.
    pub fn versions_limit(&self) -> Limit {
        let has_looked = self.care().has_looked;
        match self.limit_written() {
            Written::Chosen(limit) => limit,
            Written::Unasked(most) if has_looked || self.has_room(most) => Limit::Most(most),
            // Nobody has to be asked if nothing would go.
            Written::Open(most) if self.has_room(most) => Limit::Most(most),
            Written::Unasked(most) | Written::Open(most) | Written::Waiting(most) => {
                Limit::Asked(most)
            }
            Written::Unknown => Limit::Asked(USUAL),
        }
    }

    fn limit_written(&self) -> Written {
        let number = |text: &str| text.parse().ok().filter(|most| CHOICES.contains(most));
        let text = match fs::read_to_string(self.folder.join(MOST)) {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => return Written::Open(USUAL),
            Err(_) => return Written::Unknown,
        };
        let text = text.trim();
        let after = |mark| text.strip_prefix(mark).and_then(number);
        if text == ALL {
            Written::Chosen(Limit::All)
        } else if let Some(most) = number(text) {
            Written::Chosen(Limit::Most(most))
        } else if let Some(most) = after(UNASKED) {
            Written::Unasked(most)
        } else if let Some(most) = after(ASK) {
            Written::Open(most)
        } else if let Some(most) = after(WAIT) {
            Written::Waiting(most)
        } else {
            Written::Unknown
        }
    }

    fn write_limit(&self, text: &str) -> Result<()> {
        let file = self.folder.join(MOST);
        fs::create_dir_all(&self.folder)
            .and_then(|()| keeping::write(&file, text))
            .map_err(|e| trouble(&file, &e))
    }

    /// Keep at most so many earlier versions of each preset from now on, or all. The others go when nothing is being
    /// copied or restored.
    pub fn limit_versions(&self, most: Option<usize>) -> Result<()> {
        if most.is_some_and(|most| !CHOICES.contains(&most)) {
            return Err("That many versions cannot be chosen.".into());
        }
        let _deciding = deciding();
        if most.is_some() && matches!(self.limit_written(), Written::Waiting(_)) {
            return Err(
                "Old versions are coming back from S3 right now. Choose once that is done.".into(),
            );
        }
        self.write_limit(&most.map_or(ALL.into(), |most| most.to_string()))?;
        self.care().is_due = true;
        Ok(())
    }

    /// Old versions are about to come back from S3. Somebody wants them, so none goes before all are here.
    pub fn hold_versions(&self) -> Result<()> {
        self.mark_limit(WAIT)
    }

    /// They are here. If there are too many now, somebody is asked again.
    pub fn ask_about_versions(&self) -> Result<()> {
        self.mark_limit(ASK)
    }

    /// Put this before the number, unless all are kept anyway.
    fn mark_limit(&self, mark: &str) -> Result<()> {
        let _deciding = deciding();
        match self.limit_written() {
            // What makes no sense deletes nothing either.
            Written::Chosen(Limit::All) | Written::Unknown => Ok(()),
            Written::Chosen(Limit::Most(most) | Limit::Asked(most))
            | Written::Unasked(most)
            | Written::Open(most)
            | Written::Waiting(most) => self.write_limit(&format!("{mark}{most}")),
        }
    }

    /// Whether no slot has more than so many. What cannot be read could be one more, so then it is not known.
    fn has_room(&self, most: usize) -> bool {
        self.too_many_versions(most)
            .is_ok_and(|going| going.is_empty())
    }

    /// The earlier versions that would go if at most so many of each preset were kept, the oldest first. One that
    /// cannot be read now neither counts nor goes.
    pub fn versions_going(&self, most: usize) -> Vec<Going> {
        self.too_many_versions(most)
            .unwrap_or_else(|readable| readable)
    }

    /// The same, as an error if not all could be read.
    fn too_many_versions(&self, most: usize) -> std::result::Result<Vec<Going>, Vec<Going>> {
        let made = self.care().copied.clone();
        let Ok(slots) = self.copies_by_slot() else {
            return Err(vec![]);
        };
        let (mut going, mut is_whole) = (vec![], true);
        for (index, files) in slots {
            if files.len() <= most {
                continue;
            }
            let mut copies = vec![];
            for (file, kept) in files {
                let Ok(bytes) = own_file(&self.folder.join(REPLACED), &file) else {
                    is_whole = false;
                    continue;
                };
                let stays = made.as_ref() == Some(&file);
                copies.push(Copy {
                    file,
                    kept,
                    bytes,
                    stays,
                });
            }
            going.extend(too_many(copies, most).into_iter().map(|copy| Going {
                file: copy.file,
                index,
                kept: copy.kept,
            }));
        }
        going.sort_by(|a, b| (a.kept, &a.file).cmp(&(b.kept, &b.file)));
        if is_whole { Ok(going) } else { Err(going) }
    }

    /// Whether this earlier version is about to go.
    pub fn is_going(&self, file: &str) -> bool {
        let Limit::Most(most) = self.versions_limit() else {
            return false;
        };
        self.versions_going(most)
            .iter()
            .any(|going| going.file == file)
    }

    /// The copies of every slot that has any, and when they were kept. Files with other names are somebody's own.
    fn copies_by_slot(&self) -> io::Result<BTreeMap<usize, Vec<(String, NaiveDateTime)>>> {
        let mut slots: BTreeMap<usize, Vec<_>> = BTreeMap::new();
        let files = match fs::read_dir(self.folder.join(REPLACED)) {
            Ok(files) => files,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(slots),
            Err(error) => return Err(error),
        };
        let labels: BTreeMap<_, _> = (0..PRESETS).map(|i| (slot_label(i), i)).collect();
        for file in files {
            let Ok(file) = file?.file_name().into_string() else {
                continue;
            };
            let index = file
                .split_once(' ')
                .and_then(|(label, _)| labels.get(label));
            if let (Some(&index), Some(kept)) = (index, kept_at(&file)) {
                slots.entry(index).or_default().push((file, kept));
            }
        }
        Ok(slots)
    }

    /// Remove the earlier versions that are too many, except of the slot that is `in_use`. True if some went.
    pub(super) fn tidy_versions(&self, in_use: Option<usize>) -> bool {
        let _deciding = deciding();
        let Some(most) = self.decide() else {
            return false;
        };
        let mut went = 0;
        for Going { file, .. } in self
            .versions_going(most)
            .into_iter()
            .filter(|going| Some(going.index) != in_use)
        {
            let path = self.folder.join(REPLACED).join(file);
            match fs::remove_file(&path) {
                Ok(()) => went += 1,
                Err(error) => log::error(format_args!("{}", trouble(&path, &error))),
            }
        }
        if went > 0 {
            log::info(format_args!("Removed {went} old versions of presets"));
        }
        went > 0
    }

    /// The number that counts now, if there is one. Without the folder, there is nothing to decide about yet.
    fn decide(&self) -> Option<usize> {
        let has_looked = std::mem::replace(&mut self.care().has_looked, true);
        let mut written = self.limit_written();
        // The server was off, and may have been another one. Many can be there now that nobody was asked about: a
        // folder that was put there, or what an older version kept, as that one never deleted any.
        if let Written::Unasked(most) = written
            && !has_looked
        {
            written = Written::Open(most);
        }
        // Whatever was coming back does not go on after a restart.
        if let Written::Waiting(most) = written
            && !has_looked
        {
            written = Written::Open(most);
        }
        let mark = match written {
            Written::Chosen(Limit::Most(most)) | Written::Unasked(most) => return Some(most),
            Written::Open(most) if self.folder.is_dir() => {
                let mark = if self.has_room(most) { UNASKED } else { ASK };
                format!("{mark}{most}")
            }
            _ => return None,
        };
        if let Err(problem) = self.write_limit(&mark) {
            log::error(format_args!("{problem}"));
        }
        None
    }

    /// See again whether there are too many, as one that had to stay may go now.
    pub fn look_for_old(&self) {
        self.care().is_due = true;
    }
}

/// When such a file was kept, as its name says.
fn kept_at(file: &str) -> Option<NaiveDateTime> {
    let stem = file.strip_suffix(".hxpreset")?;
    let stem = stem.strip_suffix(NEVER_SAVED).unwrap_or(stem);
    let (_, time) = stem.split_at_checked(stem.len().checked_sub(REPLACED_AT_LENGTH)?)?;
    NaiveDateTime::parse_from_str(time, REPLACED_AT).ok()
}

/// Which copies of one slot go so that at most so many different ones are left. The oldest go. But the newest of what
/// was saved stays, as ten tries of one evening could push out everything else.
fn too_many(mut copies: Vec<Copy>, most: usize) -> Vec<Copy> {
    if copies.len() <= most {
        return vec![];
    }
    copies.sort_by(|a, b| (b.kept, &b.file).cmp(&(a.kept, &a.file)));
    // One from the future, made while the clock was wrong, would be the newest for years. So another one stays too.
    let tomorrow = Local::now().naive_local() + Days::new(1);
    let (mut newest, mut newest_past) = (true, true);
    for copy in &mut copies {
        if copy.file.ends_with(&format!("{NEVER_SAVED}.hxpreset")) {
            continue;
        }
        let is_past = copy.kept <= tomorrow;
        copy.stays |= newest || (is_past && newest_past);
        newest = false;
        newest_past &= !is_past;
    }
    // The same sound twice counts once, and is listed once, with its newest date.
    let is_again: Vec<bool> = (0..copies.len())
        .map(|at| copies[..at].iter().any(|c| c.bytes == copies[at].bytes))
        .collect();
    let staying = copies
        .iter()
        .zip(&is_again)
        .filter(|(c, again)| c.stays && !**again);
    let mut room = most.saturating_sub(staying.count());
    let mut going = vec![];
    for (copy, is_again) in copies.into_iter().zip(is_again) {
        if copy.stays {
            continue;
        }
        if is_again || room == 0 {
            going.push(copy);
        } else {
            room -= 1;
        }
    }
    going
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backup::tests::Folder;

    /// Put such a file there: its slot and name, its day in January 2026, and what it has.
    fn put(folder: &Folder, slot: &str, day: u32, mark: &str, bytes: &str) -> String {
        let name = format!("{slot} 2026-01-{day:02} 10.00.00.000{mark}.hxpreset");
        let all = folder.0.join(REPLACED);
        fs::create_dir_all(&all).unwrap();
        fs::write(all.join(&name), bytes).unwrap();
        name
    }

    fn there(folder: &Folder) -> Vec<String> {
        let files = fs::read_dir(folder.0.join(REPLACED)).unwrap().flatten();
        let mut names: Vec<_> = files
            .map(|f| f.file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn files(going: Vec<Going>) -> Vec<String> {
        going.into_iter().map(|going| going.file).collect()
    }

    #[test]
    fn nothing_goes_before_somebody_was_asked() {
        let folder = Folder::new("versions-asked");
        for day in 1..=12 {
            put(&folder, "01A Lead", day, "", &day.to_string());
        }
        let library = Library::new(folder.0.clone());
        for _ in 0..2 {
            assert!(!library.tidy(None));
            library.look_for_old();
        }
        assert_eq!(library.versions_limit(), Limit::Asked(10));
        // More come, and another start changes nothing.
        put(&folder, "01A Lead", 13, "", "13");
        let library = Library::new(folder.0.clone());
        assert!(!library.tidy(None));
        assert_eq!(there(&folder).len(), 13);

        assert!(library.limit_versions(Some(0)).is_err());
        library.limit_versions(None).unwrap();
        assert!(!library.tidy(None));
        assert_eq!(library.versions_limit(), Limit::All);
        library.limit_versions(Some(10)).unwrap();
        assert!(library.tidy(None));
        assert_eq!(there(&folder).len(), 10);
        assert!(there(&folder)[0].contains("-04 "), "the oldest went");
    }

    #[test]
    fn nobody_is_asked_if_there_never_were_too_many() {
        let folder = Folder::new("versions-usual");
        for day in 1..=10 {
            put(&folder, "01A Lead", day, "", &day.to_string());
            put(&folder, "32D", day, "", &day.to_string());
        }
        let library = Library::new(folder.0.clone());
        assert!(!library.tidy(None));
        let oldest = put(&folder, "01A Other", 1, " not saved", "x");
        library.keep(0, "Lead", b"new").unwrap();
        assert!(library.tidy(None));
        let left = there(&folder);
        assert!(!left.contains(&oldest), "{left:?}");
        assert_eq!(left.iter().filter(|f| f.starts_with("01A")).count(), 10);
        assert_eq!(left.iter().filter(|f| f.starts_with("32D")).count(), 10);
    }

    #[test]
    fn a_choice_that_cannot_be_read_deletes_nothing() {
        let folder = Folder::new("versions-unreadable");
        let library = Library::new(folder.0.clone());
        put(&folder, "01A Lead", 1, "", "1");
        for text in ["", "0", "-3", "ten", "ask", "usual x", "5000"] {
            fs::write(folder.0.join(MOST), text).unwrap();
            library.look_for_old();
            assert!(!library.tidy(None));
            assert_eq!(library.versions_limit(), Limit::Asked(10), "{text}");
            assert_eq!(fs::read_to_string(folder.0.join(MOST)).unwrap(), text);
        }
    }

    #[test]
    fn the_newest_that_was_saved_stays_and_the_same_sound_counts_once() {
        let folder = Folder::new("versions-which");
        let library = Library::new(folder.0.clone());
        let old = put(&folder, "01A Lead", 1, "", "old");
        let saved = put(&folder, "01A Lead", 2, "", "saved");
        let tries: Vec<_> = (3..=7)
            .map(|day| put(&folder, "01A Lead", day, " not saved", &day.to_string()))
            .collect();
        assert_eq!(files(library.versions_going(7)), [""; 0]);
        let going = files(library.versions_going(3));
        assert_eq!(
            going,
            [&old, &tries[0], &tries[1], &tries[2]].map(Clone::clone)
        );
        assert!(!going.contains(&saved));
        // Back and forth between two sounds.
        for day in 10..=15 {
            put(&folder, "02B", day, "", &(day % 2).to_string());
        }
        let going = library.versions_going(5);
        let going: Vec<_> = going.iter().filter(|g| g.index == 5).collect();
        assert_eq!(going.len(), 4);
        assert!(going.iter().all(|g| g.file.as_str() < "02B 2026-01-14"));
    }

    #[test]
    fn a_wrong_clock_costs_neither_the_last_one_nor_the_newest() {
        let folder = Folder::new("versions-clock");
        let library = Library::new(folder.0.clone());
        let newest = put(&folder, "01A Lead", 20, "", "newest");
        let future = "01A Lead 2099-01-01 10.00.00.000.hxpreset";
        fs::write(folder.0.join(REPLACED).join(future), "future").unwrap();
        let early = put(&folder, "01A Lead", 1, "", "early");
        library.care().copied = Some(early.clone());
        put(&folder, "01A Lead", 5, "", "5");
        library.limit_versions(Some(1)).unwrap();
        assert!(library.tidy(None));
        assert_eq!(there(&folder), [early, newest, future.into()]);
    }

    #[test]
    fn what_is_somebodys_own_or_in_use_stays() {
        let folder = Folder::new("versions-own");
        let library = Library::new(folder.0.clone());
        for day in 1..=4 {
            put(&folder, "01A Lead", day, "", &day.to_string());
            put(&folder, "My best", day, "", &day.to_string());
            put(&folder, "99A Lead", day, "", &day.to_string());
        }
        fs::write(folder.0.join(REPLACED).join("01A Lead.hxpreset"), "x").unwrap();
        library.limit_versions(Some(2)).unwrap();
        assert!(!library.tidy(Some(0)));
        assert_eq!(there(&folder).len(), 13);
        library.look_for_old();
        assert!(library.tidy(None));
        assert_eq!(there(&folder).len(), 11);
    }

    #[test]
    fn what_comes_back_from_s3_is_asked_about() {
        let folder = Folder::new("versions-back");
        let library = Library::new(folder.0.clone());
        library.limit_versions(Some(2)).unwrap();
        assert!(!library.tidy(None), "it looks as the server starts");
        library.look_for_old();
        library.hold_versions().unwrap();
        assert!(!library.tidy(None) && library.limit_versions(Some(1)).is_err());
        for day in 1..=4 {
            put(&folder, "01A Lead", day, "", &day.to_string());
            library.look_for_old();
            assert!(!library.tidy(None));
        }
        library.ask_about_versions().unwrap();
        library.look_for_old();
        assert!(!library.tidy(None));
        assert_eq!(library.versions_limit(), Limit::Asked(2));
        // Without too many, the number from before counts again.
        fs::remove_dir_all(folder.0.join(REPLACED)).unwrap();
        library.look_for_old();
        assert!(!library.tidy(None));
        assert_eq!(library.versions_limit(), Limit::Most(2));
    }

    /// The folder of another server was put there while this one was off. Or an older version ran for a while, which
    /// never deleted any.
    #[test]
    fn many_that_come_while_the_server_is_off_are_asked_about() {
        let folder = Folder::new("versions-moved");
        fs::create_dir_all(&folder.0).unwrap();
        let library = Library::new(folder.0.clone());
        assert!(!library.tidy(None));
        assert_eq!(library.versions_limit(), Limit::Most(10));
        for day in 1..=30 {
            put(&folder, "01A Lead", day, "", &day.to_string());
        }
        let library = Library::new(folder.0.clone());
        assert_eq!(
            library.versions_limit(),
            Limit::Asked(10),
            "before it looked"
        );
        for _ in 0..2 {
            assert!(!library.tidy(None));
            library.look_for_old();
        }
        assert_eq!(library.versions_limit(), Limit::Asked(10));
        assert_eq!(there(&folder).len(), 30);
        // Whoever did choose a number need not be asked again.
        library.limit_versions(Some(20)).unwrap();
        assert!(Library::new(folder.0.clone()).tidy(None));
        assert_eq!(there(&folder).len(), 20);
    }

    #[test]
    fn what_cannot_be_read_is_not_taken_for_few() {
        let folder = Folder::new("versions-damaged");
        for day in 1..=10 {
            put(&folder, "01A Lead", day, "", &day.to_string());
        }
        // A folder cannot be read like a file, whoever runs this.
        let odd = folder
            .0
            .join(REPLACED)
            .join("01A Lead 2026-01-11 10.00.00.000.hxpreset");
        fs::create_dir(&odd).unwrap();
        let library = Library::new(folder.0.clone());
        assert!(!library.tidy(None));
        assert_eq!(library.versions_limit(), Limit::Asked(10));
        fs::remove_dir_all(folder.0.join(REPLACED)).unwrap();
        fs::write(folder.0.join(REPLACED), "no folder").unwrap();
        library.look_for_old();
        assert!(!library.tidy(None));
        assert_eq!(library.versions_limit(), Limit::Asked(10));
    }
}
