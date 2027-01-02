//! Copies of what is on the pedal, kept as files on this computer.
//!
//! A backup is a folder with a file for each preset, byte for byte as the pedal
//! stores it, and a `backup.json` saying which slot each came from. That is
//! written last, so a folder without one is not a finished backup. A full one
//! also has the global settings, in `backup.json`, a sound file for each impulse
//! response, and the favorite blocks. One can also be of just the impulse responses.
//! Nothing here replaces an older copy. Automatic ones go after a while, and if somebody chose how many
//! to keep, old ones of all kinds go for a new one.
//!
//! Restoring keeps what it replaces the same way, in a folder with just that,
//! so it can be undone by restoring that one.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use chrono::{DateTime, Days, Local, NaiveDateTime};
use hx_proto::Preset;
use hx_proto::msgpack::{Decoder, Encoder, Value};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

use crate::device::{Part, Result, is_unnamed, slot_label};
use crate::files::Recipe;
use crate::fingerprint::fingerprint;
use crate::keeping;
use crate::log;
use crate::pedal::has_blocks;

pub mod limit;

/// The list of what is in a backup. Without it, a backup is not finished.
const INDEX: &str = "backup.json";
/// Where presets go that were saved over, one file for each.
pub(crate) const REPLACED: &str = "before saving";
/// How their file names say when that was, to the millisecond, and how long that is.
const REPLACED_AT: &str = "%Y-%m-%d %H.%M.%S%.3f";
const REPLACED_AT_LENGTH: usize = 23;
/// Where an automatic backup is until it is known to have something new. Copying to S3 passes
/// over names that begin with a dot.
const NOT_YET: &str = ".automatic";
/// What the file name of one that was never saved ends with, after the time.
const NEVER_SAVED: &str = " not saved";
/// The file with changes that are not saved. S3 does not get it either.
const UNSAVED: &str = ".unsaved.json";
/// The file that says when an automatic one last found nothing new.
const CHECKED: &str = ".checked";
/// What is said after a restart if the server stopped while it was writing to the pedal.
const WRITING: &str = ".writing";
const CUT_SHORT: &str =
    "Writing to the pedal was cut short, as the server stopped. It may have only a part of it.";
/// The offline edits that are in the pedal.
const SENT: &str = ".sent.json";
/// How many of them are remembered. A phone asks again within minutes, or days at most.
const MOST_SENT: usize = 500;
/// How long automatic backups are kept, in seconds: 30 days.
const KEPT_FOR: i64 = 30 * 24 * 60 * 60;
/// How the names of backups begin, and how long that is.
const NAMED_BY: &str = "%Y-%m-%d %H.%M.%S";
const NAMED_BY_LENGTH: usize = 19;
/// The file that says how many backups to keep. Without it, all are.
const MOST: &str = ".at-most";
/// What somebody may choose. With fewer, there would be no room beside the newest full one.
pub const CHOICES: std::ops::RangeInclusive<usize> = 2..=1000;
/// Where a backup is while its files are removed, so that nobody sees half of one.
const GOING: &str = ".going";

/// The folder with all backups.
#[derive(Clone)]
pub struct Library {
    folder: PathBuf,
    care: Arc<Mutex<Care>>,
}

/// What to know when old backups make room.
struct Care {
    /// Something changed since it was looked whether there are too many.
    is_due: bool,
    /// The one made last. It stays, also if the clock was wrong and it looks old.
    made: Option<String>,
    /// The one opened last to restore from. It stays, as a restore can fail and be tried again.
    opened: Option<String>,
    /// The copy of a single preset that was made last. It stays for the same reason as `made`.
    copied: Option<String>,
    /// How many such copies were added to each slot since it was last looked whether there are too many.
    added: BTreeMap<usize, usize>,
}

/// A backup, as far as it matters for which ones go.
pub struct Dated {
    /// Of its folder, which begins with the date.
    pub name: String,
    /// Which kind of pedal it is of. The newest full one of each stays.
    pub device: String,
    /// It stays, whatever its age.
    pub stays: bool,
}

/// When the backup in a folder of this name was made. `None` if it is not a name that the app gives, as then
/// somebody chose it, also if only a word was added.
pub fn date_in(name: &str) -> Option<NaiveDateTime> {
    let (date, what) = name.split_at_checked(NAMED_BY_LENGTH)?;
    let date = NaiveDateTime::parse_from_str(date, NAMED_BY).ok()?;
    let what = what.strip_prefix(' ')?;
    let after = Kind::ALL
        .iter()
        .find_map(|kind| what.strip_prefix(kind.words()))?;
    // Another one of the same second has a number.
    let is_number = |n: &str| (1..=2).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit());
    (after.is_empty() || after.strip_prefix(' ').is_some_and(is_number)).then_some(date)
}

/// Which of these backups have to go so that there are at most so many. The oldest go first, but before them those
/// made for sending offline edits, if more than half are. Those with names of somebody's own neither count nor go.
pub fn too_many(mut all: Vec<Dated>, most: usize) -> Vec<String> {
    all.retain(|backup| date_in(&backup.name).is_some());
    all.sort_by(|a, b| a.name.cmp(&b.name));
    // Ten small ones could otherwise push out the only one with everything. One from the future, made while the
    // clock was wrong, would be the newest for years. But the clock can be wrong now, too, so both stay.
    let tomorrow = Local::now().naive_local() + Days::new(1);
    let is_of = |name: &str, kind: Kind| {
        name[NAMED_BY_LENGTH..]
            .trim_start()
            .starts_with(kind.words())
    };
    let is_full = |name: &str| is_of(name, Kind::Full) || is_of(name, Kind::Automatic);
    let is_past = |name: &str| date_in(name).is_some_and(|date| date <= tomorrow);
    let mut newest = BTreeSet::new();
    let mut newest_past = BTreeSet::new();
    for backup in all.iter_mut().rev().filter(|b| is_full(&b.name)) {
        backup.stays |= newest.insert(backup.device.clone());
        backup.stays |= is_past(&backup.name) && newest_past.insert(backup.device.clone());
    }
    for backup in all
        .iter_mut()
        .rev()
        .filter(|b| is_of(&b.name, Kind::Presets))
    {
        backup.stays |= newest.insert(backup.device.clone());
    }
    let surplus = all.len().saturating_sub(most);
    // Many of them would push out everything older. They can go, as each preset in them is kept a second time.
    let is_sent = |backup: &Dated| is_of(&backup.name, Kind::Sent);
    let sent = all.iter().filter(|backup| is_sent(backup)).count();
    let mut spare = sent.saturating_sub(most.div_ceil(2));
    let (mut going, mut later) = (vec![], vec![]);
    for backup in all.into_iter().filter(|backup| !backup.stays) {
        if spare > 0 && is_sent(&backup) {
            spare -= 1;
            going.push(backup.name);
        } else {
            later.push(backup.name);
        }
    }
    going.extend(later);
    going.truncate(surplus);
    going
}

/// What is written in a backup's `backup.json`.
#[derive(Serialize, Deserialize)]
pub struct Contents {
    version: u32,
    pub device: String,
    /// Seconds since 1970.
    pub taken: i64,
    /// Only what a restore replaced, not all there was.
    #[serde(default)]
    pub replaced: bool,
    /// Everything, not just presets.
    #[serde(default)]
    pub full: bool,
    /// Made without being asked, so it goes again after a while.
    #[serde(default)]
    pub automatic: bool,
    pub presets: Vec<Entry>,
    /// Global settings, by the pedal's own numbers for them.
    #[serde(default)]
    pub settings: BTreeMap<i64, Json>,
    #[serde(default)]
    pub responses: Vec<Stored>,
    #[serde(default)]
    pub favorites: Vec<Stored>,
}

/// An impulse response or a favorite block.
#[derive(Serialize, Deserialize)]
pub struct Stored {
    pub slot: i64,
    pub name: String,
    pub file: String,
}

/// What a backup is of.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Presets,
    Full,
    /// As full, but made without being asked.
    Automatic,
    /// Only the impulse responses, copied without being asked each time.
    Responses,
    /// What a restore is about to replace.
    Replaced,
    /// The same, for an offline edit that a phone sends.
    Sent,
}

impl Kind {
    const ALL: [Self; 6] = [
        Self::Presets,
        Self::Full,
        Self::Automatic,
        Self::Responses,
        Self::Replaced,
        Self::Sent,
    ];

    /// What the name of its folder says after the date.
    fn words(self) -> &'static str {
        match self {
            Self::Presets => "all presets",
            Self::Full => "full system",
            Self::Automatic => "automatic",
            Self::Responses => "impulse responses",
            Self::Replaced => "before restoring",
            Self::Sent => "before sending",
        }
    }
}

/// A backup, for choosing one from a list.
#[derive(Serialize)]
pub struct Summary {
    /// The name of its folder.
    pub id: String,
    pub taken: i64,
    pub replaced: bool,
    pub full: bool,
    pub automatic: bool,
    /// How many presets it holds, not counting slots nobody has used.
    pub presets: usize,
    /// The slots it covers.
    pub slots: Vec<String>,
    /// How many global settings.
    pub settings: usize,
    /// The names of its impulse responses and favorite blocks.
    pub responses: Vec<String>,
    pub favorites: Vec<String>,
}

/// What came of reading everything in every backup.
#[derive(Default)]
pub struct Checked {
    /// How many there are of each, and can be read.
    pub backups: usize,
    pub presets: usize,
    pub responses: usize,
    pub favorites: usize,
    /// Presets that were kept before saving over them.
    pub copies: usize,
    /// The files that are missing or make no sense, by their place among the backups.
    pub damaged: Vec<String>,
}

impl Checked {
    /// Look at one file, which has to make sense to `reads`. Gives how many that is, to count.
    fn look(&mut self, folder: &Path, file: &str, reads: fn(&[u8]) -> bool) -> usize {
        let is_fine = own_file(folder, file).is_ok_and(|bytes| reads(&bytes));
        if !is_fine {
            let backup = folder.file_name().unwrap_or_default().display();
            self.damaged.push(format!("{backup}/{file}"));
        }
        usize::from(is_fine)
    }
}

/// How a preset once was, in a backup or in the copy made before it was saved over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Version {
    /// The backup, or the file of the copy, to ask for it by.
    pub id: String,
    /// When it was like that, in seconds since 1970.
    pub taken: i64,
    pub name: String,
    /// It has changes that nobody saved.
    pub unsaved: bool,
}

/// One thing to put back.
pub enum Piece {
    Preset(Kept),
    /// A preset to put together from what a file says of it.
    Built {
        index: usize,
        name: String,
        recipe: Recipe,
    },
    Setting {
        id: i64,
        value: Json,
    },
    Response {
        slot: i64,
        name: String,
        samples: Vec<f32>,
    },
    Favorite {
        name: String,
        /// As the pedal describes it.
        block: Value,
    },
}

/// What is in a slot, or is to be put there. No bytes for an empty one.
#[derive(Debug)]
pub struct Kept {
    pub index: usize,
    pub name: String,
    pub bytes: Option<Vec<u8>>,
}

/// A preset slot in a backup, and whether something is in it whatever it is called.
#[derive(Serialize)]
pub struct Shown {
    #[serde(flatten)]
    entry: Entry,
    has_sound: bool,
}

/// A preset slot in a backup.
#[derive(Serialize, Deserialize)]
pub struct Entry {
    pub index: usize,
    pub label: String,
    pub name: String,
    /// `None` for an empty slot.
    pub file: Option<String>,
    /// Whether it has any blocks. Backups made before 2026-12-26 do not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_blocks: Option<bool>,
}

impl Entry {
    /// A pedal fills the slots nobody has used with empty presets of one name. Where it is not
    /// known whether they are empty, the name has to do.
    fn is_used(&self) -> bool {
        self.file.is_some() && (!is_unnamed(&self.name) || self.has_blocks == Some(true))
    }
}

/// Whether a preset has blocks, if it can be read.
fn holds_blocks(bytes: &[u8]) -> Option<bool> {
    Preset::parse(bytes).map(|preset| has_blocks(&preset))
}

impl Library {
    /// The folder is made when something is first put in it.
    pub fn new(folder: PathBuf) -> Self {
        let care = Care {
            is_due: true,
            made: None,
            opened: None,
            copied: None,
            added: BTreeMap::new(),
        };
        Self {
            folder,
            care: Arc::new(Mutex::new(care)),
        }
    }

    fn care(&self) -> MutexGuard<'_, Care> {
        self.care.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How many backups to keep. `None` keeps all.
    pub fn most(&self) -> Option<usize> {
        let chosen = fs::read_to_string(self.folder.join(MOST)).ok()?;
        let most = chosen.trim().parse().ok()?;
        CHOICES.contains(&most).then_some(most)
    }

    /// Keep at most so many from now on. The others go when nothing is being copied or restored.
    pub fn keep_at_most(&self, most: Option<usize>) -> Result<()> {
        let file = self.folder.join(MOST);
        let done = match most {
            Some(most) if CHOICES.contains(&most) => fs::create_dir_all(&self.folder)
                .and_then(|()| keeping::write(&file, most.to_string())),
            Some(_) => return Err("That many backups cannot be chosen.".into()),
            None => keeping::remove(&file),
        };
        done.map_err(|e| trouble(&file, &e))?;
        self.care().is_due = true;
        Ok(())
    }

    /// The backups that would go if at most so many were kept, in this order.
    pub fn going(&self, most: usize) -> Vec<String> {
        let (made, opened) = {
            let care = self.care();
            (care.made.clone(), care.opened.clone())
        };
        let dated = |(folder, contents): (PathBuf, Contents)| {
            let name = folder.file_name()?.to_str()?.to_string();
            let stays = [&made, &opened].contains(&&Some(name.clone()));
            Some(Dated {
                name,
                device: contents.device,
                stays,
            })
        };
        too_many(
            self.finished().into_iter().filter_map(dated).collect(),
            most,
        )
    }

    /// Remove an old backup if there are too many. One at a time, as phones wait meanwhile. Then remove the earlier
    /// versions that are too many, except of a slot that is `in_use`. This may only be asked while nothing is being
    /// copied or restored. True if something went.
    pub fn tidy(&self, in_use: Option<usize>) -> bool {
        if !std::mem::take(&mut self.care().is_due) {
            return false;
        }
        self.tidy_backups() || self.tidy_versions(in_use)
    }

    fn tidy_backups(&self) -> bool {
        // Left behind if the power went.
        let _ = fs::remove_dir_all(self.folder.join(GOING));
        let first = self
            .most()
            .and_then(|most| self.going(most).into_iter().next());
        let Some(name) = first else {
            return false;
        };
        match self.remove(&self.folder.join(&name)) {
            Ok(()) => {
                log::info(format_args!("Removed an old backup: {name}"));
                self.care().is_due = true;
                true
            }
            Err(error) => {
                log::error(format_args!("{}", trouble(&self.folder.join(name), &error)));
                false
            }
        }
    }

    /// Remove a backup. It is gone from the list at once, and its files then.
    fn remove(&self, folder: &Path) -> io::Result<()> {
        let going = self.folder.join(GOING);
        let _ = fs::remove_dir_all(&going);
        fs::rename(folder, &going)?;
        fs::remove_dir_all(going)
    }

    /// Start a backup. It counts once it is finished.
    pub fn begin(&self, device: &str, kind: Kind) -> Result<Backup> {
        let now = Local::now();
        let name = format!("{} {}", now.format(NAMED_BY), kind.words());
        fs::create_dir_all(&self.folder).map_err(|e| trouble(&self.folder, &e))?;
        let folder = if kind == Kind::Automatic {
            let folder = self.folder.join(NOT_YET);
            // Left behind if the power went while one was being made.
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir(&folder).map_err(|e| trouble(&folder, &e))?;
            folder
        } else {
            self.new_folder(&name)?
        };
        Ok(Backup {
            folder,
            name,
            care: self.care.clone(),
            finished: false,
            contents: Contents {
                version: 1,
                device: device.into(),
                taken: now.timestamp(),
                replaced: matches!(kind, Kind::Replaced | Kind::Sent),
                full: matches!(kind, Kind::Full | Kind::Automatic),
                automatic: kind == Kind::Automatic,
                presets: vec![],
                settings: BTreeMap::new(),
                responses: vec![],
                favorites: vec![],
            },
        })
    }

    /// Make a folder that was not there yet.
    fn new_folder(&self, name: &str) -> Result<PathBuf> {
        let mut folder = self.folder.join(name);
        // Another one can have started in the same second.
        for again in 2.. {
            match fs::create_dir(&folder) {
                Ok(()) => break,
                Err(e) if e.kind() == ErrorKind::AlreadyExists && again < 100 => {
                    folder = self.folder.join(format!("{name} {again}"));
                }
                Err(e) => return Err(trouble(&folder, &e)),
            }
        }
        Ok(folder)
    }

    /// Complete an automatic backup, if anything is different from the newest full one of
    /// this pedal. If not, it is dropped. Gives when it was made.
    pub fn finish_if_new(&self, mut backup: Backup) -> Result<Option<i64>> {
        let mut all = self.finished();
        all.retain(|(_, c)| c.device == backup.contents.device && c.full && !c.replaced);
        let is_same = |(folder, contents): (PathBuf, Contents)| {
            are_same_settings(&contents.settings, &backup.contents.settings)
                && everything(&folder, &contents) == everything(&backup.folder, &backup.contents)
        };
        if all.pop().is_some_and(is_same) {
            // Kept, so that a restart does not make the last backup look old.
            let now = Local::now().timestamp().to_string();
            if let Err(error) = fs::write(self.folder.join(CHECKED), now) {
                log::warn(format_args!(
                    "It could not be noted that nothing is new: {error}"
                ));
            }
            return Ok(None);
        }
        let folder = self.new_folder(&backup.name)?;
        // Windows moves it only to where nothing is yet.
        fs::remove_dir(&folder)
            .and_then(|()| fs::rename(&backup.folder, &folder))
            .map_err(|e| trouble(&folder, &e))?;
        backup.folder = folder;
        let taken = backup.finish()?;
        self.drop_old(taken);
        Ok(Some(taken))
    }

    /// The file with changes that nobody saved. It is only for this computer.
    pub fn unsaved(&self) -> PathBuf {
        self.folder.join(UNSAVED)
    }

    /// Keep these words until the pedal has all that is being written to it, as the power can go meanwhile.
    pub fn note_writing(&self, words: &str) {
        if let Err(error) = keeping::write(&self.folder.join(WRITING), words) {
            log::warn(format_args!(
                "It could not be noted that something is being written: {error}"
            ));
        }
    }

    /// It is written, or somebody was told that it is not. Gives the words that were kept.
    pub fn written(&self) -> Option<String> {
        let file = self.folder.join(WRITING);
        let words = fs::read_to_string(&file).ok()?;
        if let Err(error) = fs::remove_file(&file) {
            log::warn(format_args!("{}", trouble(&file, &error)));
        }
        // An empty one is what is left of it on a disk that lost its power.
        Some(if words.is_empty() {
            CUT_SHORT.into()
        } else {
            words
        })
    }

    /// When an automatic backup last found nothing new, in seconds since 1970.
    pub fn checked(&self) -> Option<i64> {
        let noted = fs::read_to_string(self.folder.join(CHECKED)).ok()?;
        noted.trim().parse().ok()
    }

    /// Remove the automatic backups that are too old. The newest of those stays for each pedal, as it is how
    /// everything was at the beginning of the time they are kept for. Those with names of somebody's own stay too.
    fn drop_old(&self, now: i64) {
        let mut all = self.finished();
        let is_ours = |folder: &Path| {
            let name = folder.file_name().and_then(|name| name.to_str());
            name.and_then(date_in).is_some()
        };
        all.retain(|(folder, c)| c.automatic && is_ours(folder));
        for (at, (folder, contents)) in all.iter().enumerate() {
            let mut later = all[at + 1..].iter();
            let Some((_, next)) = later.find(|(_, c)| c.device == contents.device) else {
                continue;
            };
            if next.taken < now - KEPT_FOR
                && let Err(error) = self.remove(folder)
            {
                log::error(format_args!("{}", trouble(folder, &error)));
            }
        }
    }

    /// Keep one preset that is about to be replaced.
    pub fn keep(&self, index: usize, name: &str, bytes: &[u8]) -> Result<PathBuf> {
        self.keep_as(index, name, bytes, Local::now(), "")
    }

    /// Keep a preset with changes that were never saved, and were there at this time, in seconds
    /// since 1970.
    pub fn keep_unsaved(
        &self,
        index: usize,
        name: &str,
        bytes: &[u8],
        taken: i64,
    ) -> Result<PathBuf> {
        let now = Local::now();
        // Two of the same second still get two names.
        let millis = now.timestamp_subsec_millis() * 1_000_000;
        let then = DateTime::from_timestamp(taken, millis).map(|time| time.with_timezone(&Local));
        self.keep_as(index, name, bytes, then.unwrap_or(now), NEVER_SAVED)
    }

    /// Write such a file, and see that it came out right.
    fn keep_as(
        &self,
        index: usize,
        name: &str,
        bytes: &[u8],
        time: DateTime<Local>,
        mark: &str,
    ) -> Result<PathBuf> {
        let folder = self.folder.join(REPLACED);
        fs::create_dir_all(&folder).map_err(|e| trouble(&folder, &e))?;
        let time = time.format(REPLACED_AT);
        let file = folder.join(format!("{} {time}{mark}.hxpreset", file_stem(index, name)));
        write_new(&file, bytes)?;
        if fs::read(&file).map_err(|e| trouble(&file, &e))? != bytes {
            return Err(format!("{} did not come out right", file.display()));
        }
        let mut care = self.care();
        care.copied = file.file_name().and_then(|n| n.to_str()).map(Into::into);
        *care.added.entry(index).or_default() += 1;
        care.is_due = true;
        drop(care);
        Ok(file)
    }

    /// The copies of what was saved over in one slot: the file, when that was, and as much of
    /// the name as a file name can have.
    fn copies(&self, index: usize) -> Vec<(String, i64, String)> {
        let Ok(files) = fs::read_dir(self.folder.join(REPLACED)) else {
            return vec![];
        };
        let start = format!("{} ", slot_label(index));
        let copy = |file: fs::DirEntry| {
            let file = file.file_name().into_string().ok()?;
            let stem = file.strip_prefix(&start)?.strip_suffix(".hxpreset")?;
            let stem = stem.strip_suffix(NEVER_SAVED).unwrap_or(stem);
            let (name, time) =
                stem.split_at_checked(stem.len().checked_sub(REPLACED_AT_LENGTH)?)?;
            let time = NaiveDateTime::parse_from_str(time, REPLACED_AT).ok()?;
            let taken = time.and_local_timezone(Local).earliest()?.timestamp();
            let name = name.trim_end().into();
            Some((file, taken, name))
        };
        files.flatten().filter_map(copy).collect()
    }

    /// The versions that a slot had before the one it has `now`, newest first and each only once.
    /// `names` are those on the pedal, as the name of a file can lack some of a preset's own.
    pub fn earlier(
        &self,
        index: usize,
        device: &str,
        now: Option<&[u8]>,
        names: &[String],
    ) -> Vec<Version> {
        let backups = self.finished();
        let entries = backups.iter().filter(|(_, c)| c.device == device);
        let entries = entries.flat_map(|(folder, contents)| {
            let presets = contents.presets.iter().filter(|p| p.index == index);
            presets.map(move |p| (folder, contents.taken, p))
        });
        let mut all: Vec<(Version, Vec<u8>)> = entries
            .filter_map(|(folder, taken, entry)| {
                let bytes = own_file(folder, entry.file.as_deref()?).ok()?;
                let id = folder.file_name()?.to_str()?.into();
                let name = entry.name.clone();
                let version = Version {
                    id,
                    taken,
                    name,
                    unsaved: false,
                };
                Some((version, bytes))
            })
            .collect();
        for (id, taken, short) in self.copies(index) {
            let Ok(bytes) = own_file(&self.folder.join(REPLACED), &id) else {
                continue;
            };
            let name = full_name(short, names, &backups);
            let unsaved = id
                .strip_suffix(".hxpreset")
                .is_some_and(|stem| stem.ends_with(NEVER_SAVED));
            let version = Version {
                id,
                taken,
                name,
                unsaved,
            };
            all.push((version, bytes));
        }
        all.sort_by(|(a, _), (b, _)| (b.taken, &b.id).cmp(&(a.taken, &a.id)));
        let mut seen: Vec<Vec<u8>> = now.map(<[u8]>::to_vec).into_iter().collect();
        let mut versions = vec![];
        for (version, bytes) in all {
            if !seen.contains(&bytes) {
                seen.push(bytes);
                versions.push(version);
            }
        }
        versions
    }

    /// Read the copy that was made before a slot was saved over, if this is the file of one.
    /// `names` are as for the list of versions.
    pub fn read_copy(&self, id: &str, index: usize, names: &[String]) -> Result<Option<Kept>> {
        let copies = self.copies(index).into_iter();
        let Some((_, _, short)) = copies.into_iter().find(|(file, ..)| file == id) else {
            return Ok(None);
        };
        let bytes = Some(own_file(&self.folder.join(REPLACED), id)?);
        let name = full_name(short, names, &self.finished());
        Ok(Some(Kept { index, name, bytes }))
    }

    /// The fingerprint that a slot got by the offline edit with this mark, if that is done.
    pub fn sent(&self, mark: &str) -> Option<String> {
        let found = self.all_sent().into_iter().find(|(known, _)| known == mark);
        found.map(|(_, fingerprint)| fingerprint)
    }

    /// Remember that an offline edit is in the pedal.
    pub fn note_sent(&self, mark: &str, fingerprint: &str) -> io::Result<()> {
        let mut all = self.all_sent();
        all.retain(|(known, _)| known != mark);
        all.push((mark.into(), fingerprint.into()));
        let first = all.len().saturating_sub(MOST_SENT);
        fs::create_dir_all(&self.folder)?;
        keeping::keep(&self.folder.join(SENT), &all[first..].to_vec())
    }

    /// Those that are remembered, oldest first.
    fn all_sent(&self) -> Vec<(String, String)> {
        let file = self.folder.join(SENT);
        let read = keeping::read_kept(&file).map(Option::unwrap_or_default);
        keeping::or_put_aside(&file, read)
    }

    /// What a slot had that gives this fingerprint, from the newest backup with it. The inner `None` is an empty slot.
    /// This slot is looked at first, as reading all files of many backups takes a Raspberry Pi long.
    pub fn with_fingerprint(&self, wanted: &str, slot: usize) -> Option<Option<Vec<u8>>> {
        let backups = self.finished();
        let entries = |is_first: bool| {
            let all = backups.iter().rev().flat_map(|(folder, contents)| {
                contents.presets.iter().map(move |entry| (folder, entry))
            });
            all.filter(move |(_, entry)| (entry.index == slot) == is_first)
        };
        entries(true)
            .chain(entries(false))
            .filter_map(|(folder, entry)| Some((entry, stored_in(folder, entry).ok()?)))
            .find(|(entry, bytes)| fingerprint(&entry.name, bytes.as_deref()) == wanted)
            .map(|(_, bytes)| bytes)
    }

    /// The newest finished backup of every preset.
    pub fn latest(&self) -> Option<(PathBuf, Contents)> {
        let mut all = self.finished();
        // A copy of just the impulse responses has no presets.
        all.retain(|(_, c)| !c.replaced && (c.responses.is_empty() || !c.presets.is_empty()));
        // One from the future, such as a damaged one from S3, would be the newest for years. A Pi has no
        // clock of its own, so it can be a little behind until it has asked for the time.
        let tomorrow = Local::now().timestamp() + 24 * 60 * 60;
        all.retain(|(_, c)| c.taken <= tomorrow);
        all.pop()
    }

    /// Keep these impulse responses, unless the newest copy of all of them is the same.
    /// Says whether it had to.
    pub fn keep_responses(
        &self,
        device: &str,
        responses: &[(i64, String, Vec<f32>)],
    ) -> Result<bool> {
        let mut all = self.finished();
        // A copy of just the presets says nothing about them.
        all.retain(|(_, c)| c.device == device && !c.replaced && (c.full || c.presets.is_empty()));
        let is_same = |(folder, contents): (PathBuf, Contents)| {
            let kept = &contents.responses;
            kept.len() == responses.len()
                && kept
                    .iter()
                    .zip(responses)
                    .all(|(kept, (slot, name, samples))| {
                        let file = own_file(&folder, &kept.file);
                        (kept.slot, &kept.name) == (*slot, name) && file == Ok(to_wav(samples))
                    })
        };
        if responses.is_empty() || all.pop().is_some_and(is_same) {
            return Ok(false);
        }
        let mut backup = self.begin(device, Kind::Responses)?;
        for (slot, name, samples) in responses {
            backup.add_response(*slot, name, samples)?;
        }
        backup.finish().map(|_| true)
    }

    /// Every finished backup, oldest first.
    fn finished(&self) -> Vec<(PathBuf, Contents)> {
        let Ok(folders) = fs::read_dir(&self.folder) else {
            return vec![];
        };
        let mut all: Vec<(PathBuf, Contents)> = folders
            .flatten()
            // Not a backup, whatever somebody has put in it: it would be thrown away as an old one.
            .filter(|entry| !entry.file_name().eq_ignore_ascii_case(REPLACED))
            .filter_map(|entry| {
                let text = fs::read(entry.path().join(INDEX)).ok()?;
                Some((entry.path(), serde_json::from_slice(&text).ok()?))
            })
            .collect();
        all.sort_by(|(a, first), (b, second)| (first.taken, a).cmp(&(second.taken, b)));
        all
    }

    /// Every finished backup, newest first.
    pub fn list(&self) -> Vec<Summary> {
        let summary = |(folder, contents): (PathBuf, Contents)| {
            Some(Summary {
                id: folder.file_name()?.to_str()?.into(),
                taken: contents.taken,
                replaced: contents.replaced,
                full: contents.full,
                automatic: contents.automatic,
                settings: contents.settings.len(),
                responses: contents.responses.into_iter().map(|r| r.name).collect(),
                favorites: contents.favorites.into_iter().map(|f| f.name).collect(),
                presets: contents.presets.iter().filter(|p| p.is_used()).count(),
                slots: contents.presets.into_iter().map(|p| p.label).collect(),
            })
        };
        self.finished()
            .into_iter()
            .rev()
            .filter_map(summary)
            .collect()
    }

    /// Read everything in every backup, to know that it could be restored. One that was never
    /// finished does not count.
    pub fn check(&self) -> Checked {
        let is_preset = |bytes: &[u8]| Preset::parse(bytes).is_some();
        let mut checked = Checked::default();
        let finished = self.finished();
        for entry in fs::read_dir(&self.folder).into_iter().flatten().flatten() {
            let folder = entry.path();
            let is_known = finished.iter().any(|(known, _)| *known == folder);
            if !is_known && folder.join(INDEX).exists() {
                // It is there, but was not understood.
                checked.look(&folder, INDEX, |_| false);
            }
        }
        for (folder, contents) in &finished {
            checked.backups += 1;
            for file in contents.presets.iter().filter_map(|p| p.file.as_ref()) {
                checked.presets += checked.look(folder, file, is_preset);
            }
            for Stored { file, .. } in &contents.responses {
                checked.responses += checked.look(folder, file, |b| from_wav(b).is_some());
            }
            for Stored { file, .. } in &contents.favorites {
                checked.favorites +=
                    checked.look(folder, file, |b| Decoder::new(b).value().is_ok());
            }
        }
        let replaced = self.folder.join(REPLACED);
        for copy in fs::read_dir(&replaced).into_iter().flatten().flatten() {
            let file = copy.file_name();
            checked.copies += checked.look(&replaced, &file.to_string_lossy(), is_preset);
        }
        checked
    }

    /// One of the backups in the list. Anything else, such as a path, is not.
    pub fn open(&self, id: &str) -> Option<(PathBuf, Contents)> {
        self.finished()
            .into_iter()
            .find(|(folder, _)| folder.file_name().is_some_and(|name| name == id))
    }

    /// The preset slots of one, to look at.
    pub fn slots(&self, id: &str) -> Option<Vec<Shown>> {
        let (folder, contents) = self.open(id)?;
        // Only those without a name have to be read for it.
        let read = |file: &str| holds_blocks(&own_file(&folder, file).ok()?);
        let shown = |entry: Entry| {
            let sound = |file: &String| {
                let known = || entry.has_blocks.or_else(|| read(file));
                !is_unnamed(&entry.name) || known() != Some(false)
            };
            let has_sound = entry.file.as_ref().is_some_and(sound);
            Shown { entry, has_sound }
        };
        Some(contents.presets.into_iter().map(shown).collect())
    }

    /// Open one to restore, which only its own kind of pedal can take.
    fn open_for(&self, id: &str, device: &str) -> Result<(PathBuf, Contents)> {
        let found = self.look_into(id, device)?;
        self.care().opened = Some(id.into());
        Ok(found)
    }

    /// The same, only to look at it.
    fn look_into(&self, id: &str, device: &str) -> Result<(PathBuf, Contents)> {
        let (folder, contents) = self.open(id).ok_or_else(|| {
            let is_version = id.ends_with(".hxpreset");
            let what = if is_version { "version" } else { "backup" };
            format!("That {what} is no longer there.")
        })?;
        if contents.device != device {
            return Err(format!(
                "That backup is from another pedal: {}.",
                contents.device
            ));
        }
        Ok((folder, contents))
    }

    /// Read these parts of a backup, apart from its presets.
    pub fn read_extras(&self, id: &str, device: &str, parts: &[Part]) -> Result<Vec<Piece>> {
        let (folder, contents) = self.open_for(id, device)?;
        let mut pieces = vec![];
        if parts.contains(&Part::Settings) {
            let settings = contents.settings.into_iter();
            pieces.extend(settings.map(|(id, value)| Piece::Setting { id, value }));
        }
        let damaged = |name: &str| format!("The backup's copy of {name} is damaged.");
        if parts.contains(&Part::Responses) {
            for Stored { slot, name, file } in contents.responses {
                let samples = from_wav(&own_file(&folder, &file)?).ok_or_else(|| damaged(&name))?;
                pieces.push(Piece::Response {
                    slot,
                    name,
                    samples,
                });
            }
        }
        if parts.contains(&Part::Favorites) {
            // The pedal puts each new one first, so the first goes back last.
            for Stored { name, file, .. } in contents.favorites.into_iter().rev() {
                let bytes = own_file(&folder, &file)?;
                let block = Decoder::new(&bytes).value().map_err(|_| damaged(&name))?;
                pieces.push(Piece::Favorite { name, block });
            }
        }
        Ok(pieces)
    }

    /// Read what a backup has for one slot, only to look at it.
    pub fn peek(&self, id: &str, device: &str, index: usize) -> Result<Option<Vec<u8>>> {
        let (folder, contents) = self.look_into(id, device)?;
        let entry = contents.presets.into_iter().find(|p| p.index == index);
        let file = entry.and_then(|entry| entry.file);
        file.map(|file| own_file(&folder, &file)).transpose()
    }

    /// Read what a backup has for one slot, or for all of them.
    pub fn read(&self, id: &str, device: &str, only: Option<usize>) -> Result<Vec<Kept>> {
        let (folder, contents) = self.open_for(id, device)?;
        let mut kept = vec![];
        for entry in contents.presets {
            if only.is_some_and(|index| index != entry.index) {
                continue;
            }
            let file = entry.file.map(|file| own_file(&folder, &file));
            let bytes = file.transpose()?;
            kept.push(Kept {
                index: entry.index,
                name: entry.name,
                bytes,
            });
        }
        if kept.is_empty() {
            return Err("That backup does not have that preset.".into());
        }
        Ok(kept)
    }
}

/// A backup being made. Dropping it unfinished removes it.
pub struct Backup {
    folder: PathBuf,
    /// What its folder is to be called.
    name: String,
    contents: Contents,
    care: Arc<Mutex<Care>>,
    finished: bool,
}

impl Backup {
    /// Add a slot. No bytes if it is empty.
    pub fn add(&mut self, index: usize, name: &str, bytes: Option<&[u8]>) -> Result<()> {
        let file = match bytes {
            Some(bytes) => {
                let file = format!("{}.hxpreset", file_stem(index, name));
                write_new(&self.folder.join(&file), bytes)?;
                Some(file)
            }
            None => None,
        };
        self.contents.presets.push(Entry {
            index,
            label: slot_label(index),
            name: name.into(),
            file,
            has_blocks: bytes.and_then(holds_blocks),
        });
        Ok(())
    }

    /// Add a global setting, by the pedal's own number for it.
    pub fn add_setting(&mut self, id: i64, value: Json) {
        self.contents.settings.insert(id, value);
    }

    /// Add an impulse response, as a sound file other programs can use too.
    pub fn add_response(&mut self, slot: i64, name: &str, samples: &[f32]) -> Result<()> {
        let file = format!("IR {slot:03} {}.wav", safe(name));
        self.add_checked(&file, &to_wav(samples))?;
        self.contents.responses.push(Stored {
            slot,
            name: name.into(),
            file,
        });
        Ok(())
    }

    /// Add a favorite block, as the pedal describes it.
    pub fn add_favorite(&mut self, slot: i64, name: &str, block: &Value) -> Result<()> {
        let file = format!("Favorite {:02} {}.hxfavorite", slot + 1, safe(name));
        self.add_checked(&file, &Encoder::encode(block))?;
        self.contents.favorites.push(Stored {
            slot,
            name: name.into(),
            file,
        });
        Ok(())
    }

    /// Write a file and see that it came out right.
    fn add_checked(&self, name: &str, bytes: &[u8]) -> Result<()> {
        let file = self.folder.join(name);
        write_new(&file, bytes)?;
        if fs::read(&file).map_err(|e| trouble(&file, &e))? != bytes {
            return Err(format!("{} did not come out right", file.display()));
        }
        Ok(())
    }

    /// Whether the file for a slot, read back, holds exactly this.
    pub fn holds(&self, index: usize, name: &str, bytes: Option<&[u8]>) -> Result<bool> {
        let mut entries = self.contents.presets.iter();
        let Some(entry) = entries.find(|entry| entry.index == index) else {
            return Ok(false);
        };
        let kept = match &entry.file {
            Some(file) => {
                let file = self.folder.join(file);
                Some(fs::read(&file).map_err(|e| trouble(&file, &e))?)
            }
            None => None,
        };
        Ok(entry.name == name && kept.as_deref() == bytes)
    }

    /// Whether there is nothing to restore from it, as only empty slots were replaced.
    pub fn is_of_nothing(&self) -> bool {
        let all = &self.contents;
        all.replaced
            && all.presets.iter().all(|entry| entry.file.is_none())
            && all.settings.is_empty()
            && all.responses.is_empty()
            && all.favorites.is_empty()
    }

    /// Write the list of what is in it. Gives when it was made. One of nothing is dropped, as it would
    /// push out another one.
    pub fn finish(mut self) -> Result<i64> {
        if self.is_of_nothing() {
            return Ok(self.contents.taken);
        }
        let text = serde_json::to_vec_pretty(&self.contents).map_err(|e| e.to_string())?;
        write_new(&self.folder.join(INDEX), &text)?;
        self.finished = true;
        let mut care = self.care.lock().unwrap_or_else(PoisonError::into_inner);
        care.made = self
            .folder
            .file_name()
            .and_then(|n| n.to_str())
            .map(Into::into);
        care.is_due = true;
        drop(care);
        Ok(self.contents.taken)
    }
}

impl Drop for Backup {
    fn drop(&mut self) {
        if !self.finished {
            // This made the folder, so everything in it is its own.
            let _ = fs::remove_dir_all(&self.folder);
        }
    }
}

/// Whether a setting still is the same. The pedal can say a number a tiny bit differently from one day to the next.
pub fn is_same_setting(one: &Json, other: &Json) -> bool {
    const ROOM: f64 = 1e-6;
    match (one, other) {
        (Json::Number(a), Json::Number(b)) if a.is_f64() && b.is_f64() => {
            let (a, b) = (
                a.as_f64().unwrap_or(f64::NAN),
                b.as_f64().unwrap_or(f64::NAN),
            );
            (a - b).abs() <= ROOM * a.abs().max(1.0)
        }
        _ => one == other,
    }
}

fn are_same_settings(some: &BTreeMap<i64, Json>, others: &BTreeMap<i64, Json>) -> bool {
    some.len() == others.len()
        && some.iter().all(|(id, value)| {
            others
                .get(id)
                .is_some_and(|other| is_same_setting(value, other))
        })
}

/// All that a backup holds but its settings, to compare it with another one. A file that cannot be read is
/// different from any that can.
type Everything<'a> = (
    Vec<(usize, &'a str, Option<Vec<u8>>)>,
    [Vec<(i64, &'a str, Option<Vec<u8>>)>; 2],
);

fn everything<'a>(folder: &Path, contents: &'a Contents) -> Everything<'a> {
    let read = |file: &str| own_file(folder, file).ok();
    let presets = contents.presets.iter().map(|p| {
        let bytes = p.file.as_deref().and_then(read);
        (p.index, p.name.as_str(), bytes)
    });
    let kept = [&contents.responses, &contents.favorites].map(|list| {
        let all = list
            .iter()
            .map(|s| (s.slot, s.name.as_str(), read(&s.file)));
        all.collect()
    });
    (presets.collect(), kept)
}

/// Write a file that is not there yet, and wait for it to reach the disk.
fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    let write = || {
        let mut file = fs::File::create_new(path)?;
        file.write_all(bytes)?;
        file.sync_all()
    };
    write().map_err(|e| trouble(path, &e))
}

const DISK_FULL: &str = "There is no space left where Firewalker keeps its files.";

/// What went wrong with a file, in words.
fn trouble(path: &Path, error: &io::Error) -> String {
    match error.kind() {
        ErrorKind::StorageFull => DISK_FULL.into(),
        _ => format!("Could not use {}: {error}", path.display()),
    }
}

/// What a backup has for a slot. `None` if it was empty.
pub fn stored_in(folder: &Path, entry: &Entry) -> Result<Option<Vec<u8>>> {
    let file = entry.file.as_ref().map(|file| own_file(folder, file));
    file.transpose()
}

/// Read one of a backup's own files, whatever somebody may have written in its
/// list.
fn own_file(folder: &Path, name: &str) -> Result<Vec<u8>> {
    if Path::new(name).file_name() != Some(name.as_ref()) {
        return Err("That backup is damaged.".into());
    }
    let file = folder.join(name);
    fs::read(&file).map_err(|e| trouble(&file, &e))
}

/// The name of a preset that a file name has as much of as this, if the pedal or a backup knows it.
fn full_name(short: String, names: &[String], backups: &[(PathBuf, Contents)]) -> String {
    let kept = backups.iter().flat_map(|(_, c)| &c.presets);
    let mut all = names.iter().chain(kept.map(|p| &p.name));
    all.find(|name| safe(name) == short)
        .cloned()
        .unwrap_or(short)
}

/// The slot, then the name.
fn file_stem(index: usize, name: &str) -> String {
    format!("{} {}", slot_label(index), safe(name))
        .trim_end()
        .into()
}

/// As much of a name as every system allows in a file name.
fn safe(name: &str) -> String {
    let safe: String = name
        .chars()
        .take(40)
        .map(|c| match c {
            c if c.is_alphanumeric() || " -_".contains(c) => c,
            _ => '_',
        })
        .collect();
    safe.trim().into()
}

/// The start of a sound file with `size` bytes of 48 kHz mono 32-bit samples,
/// which is how the pedal keeps an impulse response.
fn wav_header(size: u32) -> Vec<u8> {
    const RATE: u32 = 48_000;
    let mut header = vec![];
    header.extend(b"RIFF");
    header.extend((36 + size).to_le_bytes());
    header.extend(b"WAVEfmt ");
    header.extend(16u32.to_le_bytes());
    for half in [3u16, 1] {
        header.extend(half.to_le_bytes()); // fractions, one channel
    }
    header.extend(RATE.to_le_bytes());
    header.extend((RATE * 4).to_le_bytes());
    for half in [4u16, 32] {
        header.extend(half.to_le_bytes()); // bytes and bits in a sample
    }
    header.extend(b"data");
    header.extend(size.to_le_bytes());
    header
}

/// A sound file with these samples.
fn to_wav(samples: &[f32]) -> Vec<u8> {
    let mut file = wav_header(samples.len() as u32 * 4);
    file.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
    file
}

/// Read one of our own sound files. `None` for anything the pedal could not
/// take: sending it more than 2048 samples would lock it up.
fn from_wav(file: &[u8]) -> Option<Vec<f32>> {
    const MOST: usize = 2048;
    let (header, sound) = file.split_at_checked(wav_header(0).len())?;
    if header != wav_header(sound.len() as u32) {
        return None;
    }
    let (samples, rest) = sound.as_chunks::<4>();
    let samples: Vec<f32> = samples.iter().map(|s| f32::from_le_bytes(*s)).collect();
    let fine = rest.is_empty()
        && (1..=MOST).contains(&samples.len())
        && samples.iter().all(|sample| sample.is_finite());
    fine.then_some(samples)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(super) struct Folder(pub PathBuf);

    impl Folder {
        pub fn new(name: &str) -> Self {
            let folder =
                std::env::temp_dir().join(format!("firewalker-{}-{name}", std::process::id()));
            Self(folder)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_backup_holds_what_it_was_given() {
        let folder = Folder::new("whole");
        let library = Library::new(folder.0.clone());
        assert!(library.latest().is_none());
        let mut backup = library.begin("HX Stomp XL", Kind::Presets).unwrap();
        backup.add(0, "AC/DC: Live?", Some(b"one")).unwrap();
        backup.add(1, "", None).unwrap();
        assert!(!backup.holds(2, "", None).unwrap());
        assert!(backup.holds(0, "AC/DC: Live?", Some(b"one")).unwrap());
        assert!(!backup.holds(0, "AC/DC: Live?", Some(b"two")).unwrap());
        assert!(!backup.holds(0, "Renamed", Some(b"one")).unwrap());
        assert!(!backup.holds(0, "AC/DC: Live?", None).unwrap());
        assert!(backup.holds(1, "", None).unwrap());
        assert!(library.latest().is_none(), "it is not finished");
        backup.finish().unwrap();
        let (place, contents) = library.latest().unwrap();
        assert_eq!(contents.presets.len(), 2);
        assert_eq!(contents.presets[0].name, "AC/DC: Live?");
        let file = contents.presets[0].file.as_ref().unwrap();
        assert_eq!(file, "01A AC_DC_ Live_.hxpreset");
        assert_eq!(fs::read(place.join(file)).unwrap(), b"one");
    }

    #[test]
    fn two_in_the_same_second_are_kept_apart() {
        let folder = Folder::new("same-second");
        let library = Library::new(folder.0.clone());
        for _ in 0..3 {
            let mut backup = library.begin("HX Stomp XL", Kind::Replaced).unwrap();
            backup.add_setting(16, 1.into());
            backup.finish().unwrap();
        }
        assert_eq!(library.list().len(), 3);
    }

    #[test]
    fn a_disk_problem_is_put_in_words() {
        let file = Path::new("a file");
        let full = trouble(file, &io::Error::from(ErrorKind::StorageFull));
        assert_eq!(full, DISK_FULL);
        let other = trouble(file, &io::Error::from(ErrorKind::PermissionDenied));
        assert!(other.starts_with("Could not use a file: "), "{other}");
    }

    #[test]
    fn an_abandoned_backup_leaves_nothing_behind() {
        let folder = Folder::new("abandoned");
        let mut backup = Library::new(folder.0.clone())
            .begin("HX Stomp XL", Kind::Presets)
            .unwrap();
        backup.add(0, "Lead", Some(b"one")).unwrap();
        drop(backup);
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 0);
    }

    #[test]
    fn only_a_finished_backup_counts() {
        let folder = Folder::new("counts");
        let library = Library::new(folder.0.clone());
        library
            .begin("HX Stomp XL", Kind::Presets)
            .unwrap()
            .finish()
            .unwrap();
        let (first, _) = library.latest().unwrap();
        // Something else in the folder, and one somebody damaged.
        fs::write(folder.0.join("notes.txt"), "mine").unwrap();
        fs::create_dir(folder.0.join("damaged")).unwrap();
        fs::write(folder.0.join("damaged").join(INDEX), "{").unwrap();
        library.keep(0, "Lead", b"one").unwrap();
        assert_eq!(library.latest().unwrap().0, first);
        // The newest by when it was made, whatever its folder is called.
        let newer = folder.0.join("a newer one");
        fs::create_dir(&newer).unwrap();
        let index = |taken: i64| {
            format!(r#"{{"version":1,"device":"HX Stomp XL","taken":{taken},"presets":[]}}"#)
        };
        fs::write(newer.join(INDEX), index(Local::now().timestamp() + 60 * 60)).unwrap();
        assert_eq!(library.latest().unwrap().0, newer);
        // One from far in the future would hide for years that there are no new ones.
        let wrong = folder.0.join("from the future");
        fs::create_dir(&wrong).unwrap();
        fs::write(wrong.join(INDEX), index(99_999_999_999)).unwrap();
        assert_eq!(library.latest().unwrap().0, newer);
    }

    #[test]
    fn backups_can_be_listed_and_read() {
        let folder = Folder::new("listed");
        let library = Library::new(folder.0.clone());
        assert!(library.list().is_empty());
        let mut whole = library.begin("HX Stomp XL", Kind::Presets).unwrap();
        whole.add(0, "Lead", Some(b"one")).unwrap();
        whole.add(1, "New Preset", Some(b"new")).unwrap();
        whole.finish().unwrap();
        let mut some = library.begin("HX Stomp XL", Kind::Replaced).unwrap();
        some.add(9, "Mine", Some(b"two")).unwrap();
        some.finish().unwrap();
        let list = library.list();
        assert_eq!(list.len(), 2);
        assert!(list[0].taken >= list[1].taken);
        let some = list.iter().find(|b| b.replaced).unwrap();
        let whole = list.iter().find(|b| !b.replaced).unwrap();
        assert_eq!((whole.presets, whole.slots.len()), (1, 2));
        assert_eq!((some.presets, some.slots.join(" ")), (1, "03B".into()));
        assert_eq!(library.latest().unwrap().0, folder.0.join(&whole.id));

        let read = |id: &str, only| library.read(id, "HX Stomp XL", only);
        let all = read(&whole.id, None).unwrap();
        assert_eq!(all[0].bytes.as_deref(), Some(&b"one"[..]));
        assert_eq!((all[1].index, all[1].name.as_str()), (1, "New Preset"));
        assert_eq!(read(&some.id, Some(9)).unwrap()[0].name, "Mine");
        assert!(read(&some.id, Some(0)).is_err());
        assert!(library.read(&some.id, "HX Stomp", None).is_err());
        for bad in ["", ".", "..", "nothing", REPLACED] {
            assert!(read(bad, None).is_err(), "{bad}");
        }
        fs::remove_file(folder.0.join(&whole.id).join("01A Lead.hxpreset")).unwrap();
        assert!(read(&whole.id, None).is_err());
    }

    /// An automatic one with just this setting, made so many days after 1970.
    fn automatic(library: &Library, setting: i64, day: i64) -> bool {
        let mut backup = library.begin("HX Stomp XL", Kind::Automatic).unwrap();
        backup.add(0, "Lead", Some(b"one")).unwrap();
        backup.add_setting(16, setting.into());
        backup.contents.taken = day * 24 * 60 * 60;
        library.finish_if_new(backup).unwrap().is_some()
    }

    #[test]
    fn a_setting_that_the_pedal_says_a_tiny_bit_differently_is_the_same() {
        let same = |a: Json, b: Json| is_same_setting(&a, &b);
        assert!(same((-0.100_000_024).into(), (-0.100_000_001).into()));
        assert!(same(440.000_03.into(), 440.0.into()));
        for (a, b) in [(-0.1, -0.2), (440.0, 440.1), (0.0, 0.01), (0.1, -0.1)] {
            assert!(!same(a.into(), b.into()), "{a} and {b}");
        }
        assert!(!same(1.into(), 2.into()));
        assert!(!same(1.into(), 1.0.into()), "another kind");
        assert!(!same(true.into(), 1.into()));
        assert!(same("A".into(), "A".into()));
        let some = BTreeMap::from([(46, Json::from(-0.1))]);
        assert!(!are_same_settings(&some, &BTreeMap::new()));
        assert!(!are_same_settings(&BTreeMap::new(), &some));
    }

    #[test]
    fn a_backup_of_nothing_is_dropped_but_a_whole_one_of_an_empty_pedal_is_not() {
        let folder = Folder::new("nothing");
        let library = Library::new(folder.0.clone());
        for (kind, is_kept) in [
            (Kind::Replaced, false),
            (Kind::Sent, false),
            (Kind::Presets, true),
        ] {
            let mut backup = library.begin("HX Stomp XL", kind).unwrap();
            backup.add(0, "New Preset", None).unwrap();
            backup.finish().unwrap();
            assert_eq!(library.list().len(), usize::from(is_kept));
        }
        let mut backup = library.begin("HX Stomp XL", Kind::Replaced).unwrap();
        backup.add(0, "New Preset", None).unwrap();
        backup.add(1, "Lead", Some(b"one")).unwrap();
        backup.finish().unwrap();
        assert_eq!(library.list().len(), 2, "one of them has a sound");
    }

    #[test]
    fn automatic_backups_are_kept_for_a_while_if_they_have_something_new() {
        let folder = Folder::new("automatic");
        let library = Library::new(folder.0.clone());
        let days = || -> Vec<i64> {
            let list = library.list().into_iter();
            list.map(|b| b.taken / (24 * 60 * 60)).collect()
        };
        assert!(automatic(&library, 1, 100));
        assert!(!automatic(&library, 1, 101), "nothing new");
        assert!(automatic(&library, 2, 102));
        assert!(!automatic(&library, 2, 140), "still the same");
        assert_eq!(days(), [102, 100]);
        // One that somebody asked for stays, however old.
        let mut asked = library.begin("HX Stomp XL", Kind::Full).unwrap();
        asked.contents.taken = 24 * 60 * 60;
        asked.finish().unwrap();
        // How it was 30 days earlier can still be had: that is the one from day 102.
        assert!(automatic(&library, 3, 141));
        assert_eq!(days(), [141, 102, 1]);
        assert!(automatic(&library, 4, 160));
        assert_eq!(days(), [160, 141, 102, 1]);
        // Another pedal has its own.
        let mut other = library.begin("HX Stomp", Kind::Automatic).unwrap();
        other.contents.taken = 100 * 24 * 60 * 60;
        library.finish_if_new(other).unwrap();
        assert!(automatic(&library, 5, 161));
        assert_eq!(days(), [161, 160, 141, 102, 100, 1]);
        assert!(!folder.0.join(NOT_YET).exists());
    }

    #[test]
    fn the_same_decimal_is_nothing_new() {
        let folder = Folder::new("decimals");
        let library = Library::new(folder.0.clone());
        let is_kept = |value: f32| {
            let mut backup = library.begin("HX Stomp XL", Kind::Automatic).unwrap();
            backup.add_setting(35, f64::from(value).into());
            library.finish_if_new(backup).unwrap().is_some()
        };
        for value in [-0.1, 0.013, 0.014, 0.029] {
            assert!(is_kept(value), "{value} is new");
            assert!(!is_kept(value), "{value} is the same as before");
        }
        assert!(is_kept(-0.1));
        assert!(
            !is_kept(-0.100_000_024),
            "the pedal says the same one differently"
        );
    }

    #[test]
    fn an_automatic_backup_with_a_name_of_somebodys_own_stays() {
        let folder = Folder::new("own-name");
        let library = Library::new(folder.0.clone());
        for (setting, day) in [(1, 100), (2, 102)] {
            assert!(automatic(&library, setting, day));
        }
        let first = library.list().pop().unwrap().id;
        let own = format!("{first} before the gig");
        fs::rename(folder.0.join(&first), folder.0.join(&own)).unwrap();
        for (setting, day) in [(3, 141), (4, 180)] {
            assert!(automatic(&library, setting, day));
        }
        let left: Vec<_> = library.list().into_iter().map(|b| b.id).collect();
        assert_eq!(left.len(), 3, "the one from day 102 is gone: {left:?}");
        assert!(left.contains(&own));
    }

    #[test]
    fn half_an_automatic_backup_is_nobodys() {
        let folder = Folder::new("half");
        let library = Library::new(folder.0.clone());
        // As if the power had gone.
        let mut backup = library.begin("HX Stomp XL", Kind::Automatic).unwrap();
        backup.add(0, "Lead", Some(b"one")).unwrap();
        std::mem::forget(backup);
        assert!(library.list().is_empty());
        assert!(automatic(&library, 1, 100));
        assert_eq!(library.list().len(), 1);
    }

    /// Whole backups with these names, and nothing in them. Gives those that are left after tidying up.
    fn left(folder: &Folder, library: &Library, names: &[&str]) -> Vec<String> {
        for name in names {
            let mut backup = library.begin("HX Stomp XL", Kind::Presets).unwrap();
            let named = folder.0.join(name);
            fs::rename(&backup.folder, &named).unwrap();
            backup.folder = named;
            backup.finish().unwrap();
        }
        while library.tidy(None) {}
        let mut left: Vec<_> = library.list().into_iter().map(|b| b.id).collect();
        left.sort();
        left
    }

    #[test]
    fn only_as_many_as_somebody_chose_are_kept() {
        let folder = Folder::new("at-most");
        let library = Library::new(folder.0.clone());
        let full = "2026-01-01 10.00.00 full system";
        let one = "2026-01-02 10.00.00 before restoring";
        let two = "2026-01-03 10.00.00 before restoring 2";
        let own = "The good old days";
        let presets = "2025-01-01 10.00.00 all presets";
        let all = [own, presets, full, one, two];
        assert_eq!(library.most(), None);
        assert_eq!(
            left(&folder, &library, &all).len(),
            5,
            "all, unless somebody chose"
        );
        let copy = library.keep(0, "Lead", b"one").unwrap();
        assert_eq!(library.going(3), [presets]);
        assert!(library.keep_at_most(Some(1)).is_err());
        library.keep_at_most(Some(2)).unwrap();
        // The newest full one stays, and what has a name of its own does not count.
        assert_eq!(left(&folder, &library, &[]), [full, two, own]);
        assert!(copy.exists(), "it is no backup");
        // The one just made stays also if the clock is wrong.
        let early = "1970-01-01 00.00.10 before restoring";
        assert_eq!(left(&folder, &library, &[early]), [early, full, own]);
        // A newer full one takes the place of the other, and one of a wrong date does not.
        let (newer, future) = (
            "2026-02-01 10.00.00 automatic",
            "2099-01-01 10.00.00 full system",
        );
        assert_eq!(
            left(&folder, &library, &[newer, future]),
            [newer, future, own]
        );
        assert!(!folder.0.join(GOING).exists());
        // Nothing went away with the choice, and another start knows it.
        assert_eq!(Library::new(folder.0.clone()).most(), Some(2));
        library.keep_at_most(None).unwrap();
        library.keep_at_most(None).unwrap();
        assert_eq!(library.most(), None);
        assert_eq!(left(&folder, &library, &[one, two]).len(), 5);
    }

    #[test]
    fn many_sent_edits_do_not_push_out_the_others() {
        let dated = |name: String| Dated {
            name,
            device: "HX Stomp XL".into(),
            stays: false,
        };
        let full = |day: usize| format!("2026-01-{day:02} 10.00.00 automatic");
        let edit = |second: usize| format!("2026-02-01 10.00.{second:02} before sending");
        let all = |sent: usize| (1..=12).map(full).chain((0..sent).map(edit)).map(dated);
        // Up to half of them, it goes by age alone.
        let oldest: Vec<_> = (1..=2).map(full).collect();
        assert_eq!(too_many(all(10).collect(), 20), oldest);
        // Beyond that, they only push out each other.
        let going = too_many(all(40).collect(), 20);
        assert_eq!(going[..30], (0..30).map(edit).collect::<Vec<_>>());
        assert_eq!(going[30..], oldest);
        // One at a time comes to the same.
        let mut left: Vec<_> = (1..=12).map(full).chain((0..40).map(edit)).collect();
        for name in going {
            let first = too_many(left.iter().cloned().map(dated).collect(), 20);
            assert_eq!(first[0], name);
            left.retain(|other| *other != name);
        }
        assert_eq!(left.len(), 20);
        // What a move or a delete replaced is kept nowhere else, so it goes by age alone.
        let deleted = "2026-01-13 10.00.00 before restoring".to_string();
        let many = all(40).chain([dated(deleted.clone())]).collect();
        assert!(!too_many(many, 20).contains(&deleted));
    }

    #[test]
    fn what_is_being_restored_stays() {
        let folder = Folder::new("source");
        let library = Library::new(folder.0.clone());
        let source = "2026-01-01 10.00.00 before restoring";
        let full = "2026-01-02 10.00.00 full system";
        left(&folder, &library, &[source, full]);
        library.keep_at_most(Some(2)).unwrap();
        assert!(
            library.read(source, "HX Stomp XL", None).is_err(),
            "it is empty"
        );
        let copy = "2026-01-03 10.00.00 before restoring";
        assert_eq!(left(&folder, &library, &[copy]), [source, full, copy]);
        // Until another one is.
        assert!(library.read(full, "HX Stomp XL", None).is_err());
        library.keep_at_most(Some(2)).unwrap();
        assert_eq!(left(&folder, &library, &[]), [full, copy]);
    }

    #[test]
    fn each_pedal_keeps_its_newest_full_backup() {
        let dated = |name: &str, device: &str| Dated {
            name: name.into(),
            device: device.into(),
            stays: false,
        };
        let all = vec![
            dated("2026-01-01 10.00.00 automatic", "HX Stomp"),
            dated("2026-01-02 10.00.00 all presets", "Helix"),
            dated("2026-01-03 10.00.00 full system", "HX Stomp XL"),
            dated("2026-01-04 10.00.00 impulse responses", "HX Stomp XL"),
            dated("2026-01-05 10.00.00 before restoring", "HX Stomp XL"),
        ];
        assert_eq!(
            too_many(all, 2),
            [
                "2026-01-04 10.00.00 impulse responses",
                "2026-01-05 10.00.00 before restoring"
            ]
        );
        // With the clock far behind, the newest one still stays, as does the newest before that.
        let ahead = vec![
            dated("2026-01-01 10.00.00 full system", "HX Stomp XL"),
            dated("2026-01-02 10.00.00 full system", "HX Stomp XL"),
            dated("2098-01-01 10.00.00 full system", "HX Stomp XL"),
            dated("2099-01-01 10.00.00 full system", "HX Stomp XL"),
            dated("2099-01-02 10.00.00 before restoring", "HX Stomp XL"),
        ];
        let going = [
            "2026-01-01 10.00.00 full system",
            "2098-01-01 10.00.00 full system",
        ];
        assert_eq!(too_many(ahead, 3), going);
        for given in [
            "automatic",
            "full system 2",
            "before restoring 99",
            "before sending 2",
        ] {
            assert!(
                date_in(&format!("2026-01-04 10.00.00 {given}")).is_some(),
                "{given}"
            );
        }
        for own in [
            "full system - my best",
            "full system 2 best",
            "my full system",
            "automatic ",
            "full system 2026",
        ] {
            assert!(
                date_in(&format!("2026-01-04 10.00.00 {own}")).is_none(),
                "{own}"
            );
        }
        for own in [
            "",
            "2026-01-04",
            "2026-01-04 10.00.00",
            "2026-13-04 10.00.00 automatic",
            "Größe größe größe größe",
        ] {
            assert!(date_in(own).is_none(), "{own}");
        }
    }

    #[test]
    fn a_backup_cannot_reach_other_files() {
        let folder = Folder::new("reach");
        let inside = folder.0.join("changed");
        fs::create_dir_all(&inside).unwrap();
        fs::write(folder.0.join("secret"), "x").unwrap();
        let text = r#"{"version":1,"device":"HX Stomp XL","taken":1,"presets":
            [{"index":0,"label":"01A","name":"x","file":"../secret"}]}"#;
        fs::write(inside.join(INDEX), text).unwrap();
        let read = Library::new(folder.0.clone()).read("changed", "HX Stomp XL", None);
        assert_eq!(read.err().unwrap(), "That backup is damaged.");
    }

    #[test]
    fn a_full_backup_has_everything() {
        let folder = Folder::new("full");
        let library = Library::new(folder.0.clone());
        let mut backup = library.begin("HX Stomp XL", Kind::Full).unwrap();
        backup.add(0, "Lead", Some(b"one")).unwrap();
        backup.add_setting(203, true.into());
        backup.add_setting(16, 120.5.into());
        backup.add_response(1, "Best/IR", &[0.5, -1.0]).unwrap();
        let blocks = [Value::Int(1), Value::F32(0.1)];
        backup.add_favorite(0, "First", &blocks[0]).unwrap();
        backup.add_favorite(1, "Second", &blocks[1]).unwrap();
        backup.finish().unwrap();

        let listed = library.list().remove(0);
        assert!(listed.full && !listed.replaced && listed.id.ends_with("full system"));
        assert_eq!((listed.presets, listed.settings), (1, 2));
        assert_eq!(listed.responses, ["Best/IR"]);
        assert_eq!(listed.favorites, ["First", "Second"]);
        assert_eq!(library.latest().unwrap().1.taken, listed.taken);

        let all = [Part::Settings, Part::Responses, Part::Favorites];
        let read = |parts: &[Part]| library.read_extras(&listed.id, "HX Stomp XL", parts);
        let pieces = read(&all).unwrap();
        assert_eq!(pieces.len(), 5);
        let Piece::Setting { id: 16, value } = &pieces[0] else {
            panic!("settings come first")
        };
        assert_eq!(value, 120.5);
        let Piece::Response { slot, samples, .. } = &pieces[2] else {
            panic!("then responses")
        };
        assert_eq!((*slot, &samples[..]), (1, &[0.5, -1.0][..]));
        let Piece::Favorite { name, block } = &pieces[3] else {
            panic!("then favorites")
        };
        assert_eq!((name.as_str(), block), ("Second", &blocks[1]));
        assert_eq!(read(&[Part::Presets]).unwrap().len(), 0);
        assert!(library.read_extras(&listed.id, "HX Stomp", &all).is_err());

        let damage = |file: &str| {
            fs::write(folder.0.join(&listed.id).join(file), b"").unwrap();
            read(&all).err().unwrap()
        };
        assert!(damage("Favorite 01 First.hxfavorite").contains("First is damaged"));
        assert!(damage("IR 001 Best_IR.wav").contains("Best/IR is damaged"));
    }

    #[test]
    fn only_a_sound_the_pedal_can_take_is_read() {
        assert_eq!(from_wav(&to_wav(&[0.25; 2048])).unwrap(), [0.25; 2048]);
        assert!(from_wav(&to_wav(&[0.25; 2049])).is_none());
        assert!(from_wav(&to_wav(&[])).is_none());
        assert!(from_wav(&to_wav(&[f32::NAN])).is_none());
        let mut cut = to_wav(&[0.25; 4]);
        cut.pop();
        assert!(from_wav(&cut).is_none());
        assert!(from_wav(b"RIFF").is_none());
    }

    #[test]
    fn any_name_makes_a_file_name() {
        assert_eq!(file_stem(0, "  "), "01A");
        assert_eq!(file_stem(9, "../../x"), "03B ______x");
        assert_eq!(
            file_stem(127, &"y".repeat(90)),
            format!("32D {}", "y".repeat(40))
        );
    }

    #[test]
    fn a_replaced_preset_is_kept_and_never_overwritten() {
        let folder = Folder::new("kept");
        let library = Library::new(folder.0.clone());
        let file = library.keep(5, "New Preset", b"old").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"old");
        assert!(write_new(&file, b"new").is_err());
        assert_eq!(fs::read(&file).unwrap(), b"old");
    }

    #[test]
    fn every_version_of_a_slot_is_listed_once() {
        const XL: &str = "HX Stomp XL";
        let folder = Folder::new("versions");
        let library = Library::new(folder.0.clone());
        let names = ["AC/DC".to_string()];
        let list = |now: &[u8]| library.earlier(1, XL, Some(now), &names);
        assert_eq!(list(b"now"), []);

        let mut backup = library.begin(XL, Kind::Presets).unwrap();
        backup.add(0, "Other", Some(b"other")).unwrap();
        backup.add(1, "First", Some(b"one")).unwrap();
        backup.contents.taken = 1000;
        backup.finish().unwrap();
        // The same again, on a later day.
        let mut backup = library.begin(XL, Kind::Full).unwrap();
        backup.add(1, "First", Some(b"one")).unwrap();
        backup.contents.taken = 2000;
        backup.finish().unwrap();
        // One of another pedal, and one of when the slot was empty.
        let mut backup = library.begin("HX Stomp", Kind::Presets).unwrap();
        backup.add(1, "Not mine", Some(b"not")).unwrap();
        backup.finish().unwrap();
        let mut backup = library.begin(XL, Kind::Replaced).unwrap();
        backup.add(1, "", None).unwrap();
        backup.finish().unwrap();
        library.keep(1, "AC/DC", b"two").unwrap();
        library.keep(0, "Other", b"three").unwrap();
        // An index in there does not make it a backup.
        let index =
            r#"{"version":1,"device":"HX Stomp XL","taken":0,"automatic":true,"presets":[]}"#;
        fs::write(folder.0.join(REPLACED).join(INDEX), index).unwrap();
        assert!(library.list().iter().all(|backup| backup.id != REPLACED));
        fs::write(folder.0.join(REPLACED).join("01B odd.hxpreset"), "x").unwrap();
        fs::write(folder.0.join(REPLACED).join("notes.txt"), "x").unwrap();

        let versions = list(b"now");
        let found: Vec<_> = versions.iter().map(|v| v.name.as_str()).collect();
        assert_eq!(found, ["AC/DC", "First"]);
        assert_eq!(versions[1].taken, 2000);
        assert!((Local::now().timestamp() - versions[0].taken).abs() < 60);
        assert_eq!(list(b"two").len(), 1, "that is how it is now");

        let id = &versions[0].id;
        let kept = library.read_copy(id, 1, &names).unwrap().unwrap();
        assert_eq!((kept.index, kept.name.as_str()), (1, "AC/DC"));
        assert_eq!(kept.bytes.as_deref(), Some(&b"two"[..]));
        assert!(library.read_copy(id, 0, &names).unwrap().is_none());
        let outside = "../01B x 2026-01-01 00.00.00.000.hxpreset";
        assert!(library.read_copy(outside, 1, &names).unwrap().is_none());
        // Without a name on the pedal, it is as in the name of the file.
        assert_eq!(library.earlier(1, XL, None, &[])[0].name, "AC_DC");
    }
}
