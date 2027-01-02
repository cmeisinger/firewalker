//! The real pedal, over USB. The app can change what it is playing, store that
//! in the slot it came from, rename or empty slots, change its settings and impulse
//! responses, and put back what is in a backup or a file. Nothing else stored on the
//! pedal can change.
//!
//! `link` has the requests a pedal can be sent, `layout` and `values` make sense
//! of a preset, `changes` and `assigning` alter one, and `building` puts one together from a file.
//! `undoing` takes changes back, and compares them with what is saved.
//! `known` describes a backup for a phone without the pedal.
//! `sending` puts what a phone changed offline into its slot, which `description` makes sense of.
//! `following` keeps up with the pedal, and `copying`, `keeping` and `restoring` are backups.

mod assigning;
mod building;
mod changes;
mod copying;
mod description;
mod following;
mod jobs;
mod keeping;
mod known;
mod layout;
mod link;
mod rebuilding;
mod responses;
mod restoring;
mod sending;
mod settings;
mod undoing;
mod unreadable;
mod unsaved;
mod values;
mod wire;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::NaiveDate;
use hx_proto::Preset;
use hx_usb::Error;

use self::assigning::{Wish, in_words};
use self::changes::{Pair, models_in};
use self::copying::Copying;
use self::following::explain;
use self::keeping::Keeping;
use self::link::{Link, plugged_in};
use self::rebuilding::Away;
use self::restoring::{Restoring, Source, favorite_document};
use self::undoing::{Kept as Moment, Try};
use self::unsaved::Notebook;
use self::values::{Knob, SECOND_HALF, in_kind, stored_value};
use crate::assignments::{Assignment, Controller, End, Footswitch, NO_TRAVEL, WITH_ITS_AMP};
use crate::backup::{Kept, Kind, Library, Piece, Version};
use crate::calm::Calm;
use crate::device::{
    Backups, Block, Compared, Device, Gear, Move, NOT_THAT_COPY, NOT_THERE, Param, Part, Paths,
    PresetEntry, RELEASED, Result, Saved, State, Tries, in_use, is_unnamed, new_name, preset_name,
    slot_label, snapshot_name,
};
use crate::edits::Edits;
use crate::files::{Incoming, Sound};
use crate::log;
use crate::models::Models;
use crate::offline_edits::{Edit, Held, Tried};
use crate::responses::{NewResponse, response_name};
use crate::settings::{NOT_A_CHOICE, Settings, has_choice};
use crate::undo::{History, Turning, Way};

pub use self::assigning::{assignments_of, footswitches_of};
pub use self::description::{Description, from_phone};
pub use self::known::{Known, known};
pub use self::layout::{blocks_of, fork_of, has_blocks, spots_of};
pub use self::link::{Connect, Reached, within_limits};
pub use self::sending::{like, may_be_another};
pub use self::values::can_turn;

/// The pedal drops a quiet connection, and too much traffic has locked pedals
/// up. This is the pace tonepush settled on.
const HEARTBEAT: Duration = Duration::from_millis(700);
/// The same while a track plays or an idea is recorded, as a Raspberry Pi 3 loses bits of the sound each time. An XL
/// went on answering with 3 seconds, and stopped with 5.
const CALM_HEARTBEAT: Duration = Duration::from_secs(2);
/// How long after the pedal reports a change to read it, so that turning a
/// knob costs a few reads a second and not one for every step.
const SETTLE: Duration = Duration::from_millis(200);
/// How long the pedal may take to say that it has loaded a preset again.
const LOADS_AGAIN: Duration = Duration::from_secs(1);
/// How long to rest after listening without news, while a track plays.
const REST: Duration = Duration::from_millis(250);
/// How many times to listen before an edit, at most.
const MOST_NEWS: usize = 20;
/// After changing something ourselves we know the value, and the pedal may still
/// describe the old one for a moment. Read it back once the changes stop.
const READ_BACK: Duration = Duration::from_millis(400);
/// How long a change waits at most for the pedal to say that another snapshot plays.
const SNAPSHOT: Duration = Duration::from_millis(300);
/// How long reading a preset again may take before going on without it.
const REREAD: Duration = Duration::from_secs(2);
/// How long to wait before looking again for a pedal that is not there.
const LOOK_AGAIN: Duration = Duration::from_secs(2);
/// Knocking again and again on a pedal that will not answer can make it worse.
const SLOWEST_RETRY: Duration = Duration::from_secs(30);

const NO_PEDAL: &str = "Switch the pedal on, and plug it by USB into the Raspberry Pi or computer \
    that runs Firewalker.";
/// The pedal's refusal when a preset would need more than it can process.
const TOO_MUCH: i64 = -306;

/// How long to go on with a backup or a restore before looking whether
/// somebody wants something else.
const BURST: Duration = Duration::from_millis(100);
/// How long somebody is still plugging in and tuning after switching the pedal on. That is the best
/// time for an automatic backup, as many switch it off as soon as they stop playing.
const WARM_UP: Duration = Duration::from_mins(10);
/// How long nobody has to have used the pedal before an automatic backup in that time.
const PAUSE: Duration = Duration::from_mins(1);
/// The same later on. Playing does not count,
/// as the pedal says nothing about it, so this has to be longer than one sound lasts at a gig.
const QUIET: Duration = Duration::from_mins(30);

/// How long the pedal may be on without an automatic backup that is overdue.
const PATIENCE: Duration = Duration::from_hours(1);

pub(crate) const LOOK_ONLY: &str = "This server was started to look at the pedal, not change it.";
const LOOKING: &str = "Looking for the pedal…";
const RESTORING: &str = "Something is being restored or imported. Wait until that has finished.";

/// The pedal that is plugged in, or a wait for one.
pub struct Pedal {
    /// How long to go on with a backup before listening to anyone.
    pub burst: Duration,
    /// How long the pedal counts as just switched on.
    pub warm_up: Duration,
    /// How long nobody has to have used it before an automatic backup, in that time and later on.
    pub pause: Duration,
    pub quiet: Duration,
    /// How long to wait for an automatic backup before saying that there is none.
    pub patience: Duration,
    connected_at: Instant,
    /// When somebody last used it, here or on the pedal itself.
    used_at: Instant,
    /// The day of the last automatic backup, or of finding that there was nothing new.
    looked_on: Option<NaiveDate>,
    reach: Connect,
    models: Arc<Models>,
    library: Library,
    copying: Option<Copying>,
    restoring: Option<Restoring>,
    keeping: Option<Keeping>,
    /// The move that has finished, until somebody asks.
    moved: Option<Move>,
    /// Whether there is a copy of the impulse responses as they are now.
    responses_kept: bool,
    link: Option<Link>,
    names: Vec<String>,
    /// What each slot has in it, as far as known, and which ones to look into again.
    inside: Vec<Option<Vec<Gear>>>,
    unknown: BTreeSet<usize>,
    /// How many automatic backups in a row have failed, and why the last one did.
    failed: (usize, String),
    state: State,
    edits: Edits,
    history: History<Moment>,
    /// The version with the changes, while the saved one is playing.
    aside: Option<Arc<Preset>>,
    /// The blocks that were changed for others in this preset, each with its cab, as they were then.
    replaced: Vec<Vec<Block>>,
    notebook: Notebook,
    /// The earlier versions of this preset that were played, and their names in the library.
    heard: Vec<(String, Preset)>,
    /// What somebody kept to choose from.
    tries: Tries<Try>,
    /// The app changed something since the pedal was last read, so what is new is no surprise.
    ours: bool,
    /// The preset as it was last read.
    loaded: Option<Arc<Preset>>,
    /// Another preset was announced and has not been read yet, so what is on
    /// screen is not what an edit would land on.
    stale: bool,
    /// An announcement could not be read, so anything may have changed.
    missed: bool,
    /// What plays is the older version of a slot that an offline edit was just put in.
    sent_under: bool,
    /// Something was announced that has not been read yet, and may be an edit.
    is_news: bool,
    /// Until then, news of a loaded preset is about the app loading the same one again. What was
    /// kept for undoing still counts.
    loads_again: Option<Instant>,
    /// What played before the pedal builds something for an edit, until that plays again.
    away: Option<Away>,
    /// When to read the pedal again, if it has changed.
    read_at: Option<Instant>,
    retry_at: Instant,
    retry_wait: Duration,
    calm: Calm,
    /// When to listen again, while it should be calm.
    look_at: Instant,
}

impl Pedal {
    /// Starts unconnected. Polling finds the pedal, now or whenever it appears.
    /// `read_only` refuses every change.
    /// It is asked less often for news while it should be `calm`.
    pub fn new(models: Arc<Models>, library: Library, read_only: bool, calm: Calm) -> Self {
        let at_the_cable = calm.clone();
        let reach = move || plugged_in(&at_the_cable);
        Self::reached_by(Box::new(reach), models, library, read_only).calm_with(calm)
    }

    /// Listen for news only now and then while it should be calm.
    #[must_use]
    pub fn calm_with(mut self, calm: Calm) -> Self {
        if let Some(link) = &mut self.link {
            link.calm_with(calm.clone());
        }
        self.calm = calm;
        self
    }

    /// The same, by some other way than USB. Tests have a pretend pedal there.
    pub fn reached_by(
        reach: Connect,
        models: Arc<Models>,
        library: Library,
        read_only: bool,
    ) -> Self {
        let now = Instant::now();
        let latest = library.latest().map(|(_, contents)| contents.taken);
        let checked = library.checked();
        let problem = library.written();
        Self {
            burst: BURST,
            warm_up: WARM_UP,
            pause: PAUSE,
            quiet: QUIET,
            patience: PATIENCE,
            connected_at: now,
            used_at: now,
            looked_on: None,
            reach,
            models,
            library,
            copying: None,
            restoring: None,
            keeping: None,
            moved: None,
            responses_kept: false,
            link: None,
            names: vec![],
            inside: vec![],
            unknown: BTreeSet::new(),
            failed: (0, String::new()),
            state: State {
                device: crate::xl::NAME.into(),
                firmware: None,
                simulated: false,
                read_only,
                released: false,
                problem: Some(LOOKING.into()),
                epoch: 1,
                preset: 0,
                edited: false,
                comparing: false,
                can_undo: false,
                can_redo: false,
                unsaved: None,
                version: None,
                tries: vec![],
                trying: None,
                tempo: 120.0,
                snapshot: 0,
                snapshots: vec![],
                blocks: vec![],
                spots: vec![],
                fork: None,
                assignments: vec![],
                footswitches: vec![],
                settings: Settings::new(),
                responses: vec![],
                backups: Some(Backups {
                    latest,
                    checked,
                    problem,
                    ..Backups::default()
                }),
            },
            edits: Edits::default(),
            history: History::default(),
            aside: None,
            notebook: Notebook::default(),
            heard: vec![],
            tries: Tries::default(),
            replaced: vec![],
            ours: false,
            loaded: None,
            stale: false,
            missed: false,
            sent_under: false,
            is_news: false,
            loads_again: None,
            away: None,
            read_at: None,
            retry_at: now,
            retry_wait: LOOK_AGAIN,
            calm: Calm::default(),
            look_at: now,
        }
    }

    /// Read something that no edit depends on.
    fn ask<T>(&mut self, read: impl FnOnce(&mut Link) -> hx_usb::Result<T>) -> Result<T> {
        let mut link = self.link.take().ok_or("The pedal is not connected.")?;
        match read(&mut link) {
            Ok(answer) => {
                self.link = Some(link);
                Ok(answer)
            }
            Err(error) if !error.loses_session() => {
                self.link = Some(link);
                Err(format!("The pedal refused to be read: {error}"))
            }
            Err(error) => {
                link.show_unreadable(&error);
                self.retry_wait = LOOK_AGAIN;
                self.lost(explain(&error));
                Err("The connection to the pedal was lost.".into())
            }
        }
    }

    /// Follow what is new on the pedal. True if there is something.
    fn keep_up(&mut self, mut link: Link) -> bool {
        match self.follow(&mut link) {
            Ok(changed) => {
                self.link = Some(link);
                changed
            }
            Err(error) => {
                link.show_unreadable(&error);
                log::warn(format_args!("Lost the pedal: {error}"));
                link.show_last_words();
                self.retry_wait = LOOK_AGAIN;
                self.lost(explain(&error))
            }
        }
    }

    /// Change something, unless the pedal has just moved to another preset.
    fn change<T>(&mut self, action: impl FnOnce(&mut Link) -> hx_usb::Result<T>) -> Result<T> {
        if self.state.read_only {
            return Err(LOOK_ONLY.into());
        }
        if self.restoring.is_some() {
            return Err(RESTORING.into());
        }
        self.in_use();
        let Some(mut link) = self.link.take() else {
            return Err("The pedal is not connected.".into());
        };
        let outcome = match self.catch_up(&mut link) {
            Ok(()) if self.stale => {
                self.link = Some(link);
                return Err("The preset was changing just then. Try again.".into());
            }
            Ok(()) => {
                self.ours = true;
                action(&mut link)
            }
            Err(error) => Err(error),
        };
        match outcome {
            Ok(done) => {
                self.read_at = Some(Instant::now() + READ_BACK);
                self.link = Some(link);
                Ok(done)
            }
            Err(error) if !error.loses_session() => {
                self.read_at = Some(Instant::now() + SETTLE);
                self.link = Some(link);
                Err(match error {
                    Error::Device(TOO_MUCH) => {
                        "The pedal has no processing power left for that in this preset.".into()
                    }
                    _ => format!("The pedal refused that: {error}"),
                })
            }
            Err(error) => {
                link.show_unreadable(&error);
                log::warn(format_args!(
                    "Lost the pedal while changing something: {error}"
                ));
                link.show_last_words();
                self.retry_wait = LOOK_AGAIN;
                self.lost(explain(&error));
                Err("The connection to the pedal was lost.".into())
            }
        }
    }

    /// A block's place in `state.blocks`.
    fn block(&self, id: u32) -> Result<usize> {
        let place = self.state.blocks.iter().position(|b| b.id == id);
        place.ok_or_else(|| "That block is not in this preset.".into())
    }

    /// Refuse a cab that shares its amp's block, as only the two together can be switched.
    fn check_whole(&self, block: u32) -> Result<()> {
        let is_whole = self.state.blocks[self.block(block)?].part_of.is_none();
        is_whole.then_some(()).ok_or_else(|| WITH_ITS_AMP.into())
    }

    /// Change which models a slot holds.
    fn rebuild(&mut self, slot: usize, becomes: Pair) -> Result<()> {
        let loaded = self.loaded.as_ref().ok_or("No preset is loaded.")?;
        let was = models_in(loaded.slots.get(slot).ok_or("There is no such place.")?);
        self.rearrange(|link| changes::rebuild(link, slot, was, becomes))
    }

    /// What is in each slot, as somebody saw it.
    fn shown(&self) -> Result<Vec<Pair>> {
        let loaded = self.loaded.as_ref().ok_or("No preset is loaded.")?;
        Ok(loaded.slots.iter().map(models_in).collect())
    }

    /// Assign something, and show the preset as the pedal then has it. What the blocks are
    /// stays the same, so edits on their way still land where they were meant to.
    fn assign(&mut self, wish: Wish) -> Result<()> {
        let shown = self.shown()?;
        let now = self.change(|link| assigning::assign(link, &shown, wish))??;
        self.take_assignments(now);
        Ok(())
    }

    /// Take in what the preset has assigned, after changing that.
    fn take_assignments(&mut self, now: Preset) {
        self.state.assignments = in_words(&now, &self.models);
        self.state.footswitches = footswitches_of(&now);
        self.loaded = Some(Arc::new(now));
        self.edits.made();
        self.state.edited = true;
    }

    /// One of a block's controls.
    fn param(&self, block: u32, param: u32) -> Result<&Param> {
        let block = &self.state.blocks[self.block(block)?];
        let mut params = block.params.iter();
        let found = params.find(|p| p.id == param);
        found.ok_or_else(|| "That block has no such control.".into())
    }

    /// Change which block is where.
    fn rearrange(
        &mut self,
        action: impl FnOnce(&mut Link) -> hx_usb::Result<Result<()>>,
    ) -> Result<()> {
        let outcome = self.change(action)?;
        // Whatever happened, what is on screen may be out of date. Edits made
        // for it must not land on something else.
        self.state.epoch += 1;
        self.read_at = Some(Instant::now());
        outcome?;
        self.edits.made();
        self.state.edited = true;
        Ok(())
    }
}

impl Device for Pedal {
    fn presets(&self) -> Vec<PresetEntry> {
        self.names
            .iter()
            .enumerate()
            .map(|(index, name)| PresetEntry {
                index,
                label: slot_label(index),
                name: name.clone(),
                unused: is_unnamed(name) && !self.has_sound(index),
            })
            .collect()
    }

    fn inside(&self) -> Vec<Option<Vec<Gear>>> {
        self.inside.clone()
    }

    fn state(&self) -> State {
        State {
            // Loading another preset would lose the changes, so it has to be asked about.
            edited: self.state.edited || self.aside.is_some(),
            comparing: self.aside.is_some(),
            can_undo: self.history.can(Way::Back),
            can_redo: self.history.can(Way::Forth),
            tries: self.tries.numbers(),
            ..self.state.clone()
        }
    }

    fn poll(&mut self) -> Result<bool> {
        let is_busy = self.restoring.is_some() || self.copying.is_some() || self.keeping.is_some();
        // What somebody listens to may be one that would go, and the app says that it is there.
        let is_listening = !self.heard.is_empty() || !self.tries.numbers().is_empty();
        let in_use = is_listening.then_some(self.state.preset);
        if !is_busy && self.library.tidy(in_use) {
            self.backups().version += 1;
            return Ok(true);
        }
        if let Some(link) = self.link.take() {
            return Ok(self.keep_up(link));
        }
        if self.state.released || Instant::now() < self.retry_at {
            return Ok(false);
        }
        Ok(match self.connect() {
            Ok(true) => {
                log::info(format_args!("Connected to the {}", self.state.device));
                self.retry_wait = LOOK_AGAIN;
                true
            }
            Ok(false) => {
                self.retry_wait = LOOK_AGAIN;
                self.lost(NO_PEDAL.into())
            }
            Err(error) => {
                log::warn(format_args!("Could not connect to the pedal: {error}"));
                self.retry_wait = (self.retry_wait * 2).min(SLOWEST_RETRY);
                self.lost(explain(&error))
            }
        })
    }

    fn select_preset(&mut self, index: usize) -> Result<()> {
        if index >= self.names.len() {
            return Err("There is no such preset.".into());
        }
        self.change(|link| link.load_preset(index))?;
        self.edits.loaded();
        self.forget_changes();
        self.state.edited = false;
        // Edits made for what was playing before must not land on this.
        self.state.epoch += 1;
        self.read_at = Some(Instant::now());
        Ok(())
    }

    fn select_snapshot(&mut self, index: usize) -> Result<()> {
        if index >= self.state.snapshots.len() {
            return Err("There is no such snapshot.".into());
        }
        self.change(|link| link.choose_snapshot(index))?;
        self.edits.chose_snapshot();
        self.state.snapshot = index;
        Ok(())
    }

    fn set_enabled(&mut self, block: u32, enabled: bool) -> Result<()> {
        let place = self.block(block)?;
        if self.state.blocks[place].part_of.is_some() {
            return Err("A cab switches on and off with its amp.".into());
        }
        self.change(|link| link.switch_block(block, enabled))?;
        for b in &mut self.state.blocks {
            if b.id == block || b.part_of == Some(block) {
                b.enabled = enabled;
            }
        }
        self.edits.made();
        self.state.edited = true;
        Ok(())
    }

    fn set_param(&mut self, block: u32, param: u32, value: f32) -> Result<()> {
        let place = self.block(block)?;
        let knob = self.state.blocks[place]
            .params
            .iter()
            .position(|p| p.id == param)
            .ok_or("That block has no such control.")?;
        self.state.blocks[place].params[knob].check(value)?;
        let loaded = self.loaded.as_ref().ok_or("No preset is loaded.")?;
        let address = Knob::new(block, param);
        let wire = stored_value(loaded, address)
            .and_then(|stored| in_kind(stored, value))
            .ok_or("The pedal keeps that control in a way the app does not know.")?;
        let slot = &loaded.slots[address.slot];
        let model = if address.second {
            slot.paired
        } else {
            slot.model
        };
        let text = model.and_then(|model| self.models.text_for(model, param as usize, value));
        self.change(|link| link.turn_knob(address, wire))?;
        let knob = &mut self.state.blocks[place].params[knob];
        knob.value = value;
        knob.text = text;
        self.edits.made();
        self.state.edited = true;
        Ok(())
    }

    fn set_tempo(&mut self, bpm: f32) -> Result<()> {
        // A preset with a slower one could not be read again.
        if !(40.0..=240.0).contains(&bpm) {
            return Err("Tempo must be between 40 and 240.".into());
        }
        self.change(|link| link.set_tempo(bpm))?;
        self.state.tempo = bpm;
        self.edits.made();
        self.state.edited = true;
        Ok(())
    }

    fn add_block(&mut self, spot: u32, model: u32, cab: Option<u32>) -> Result<()> {
        if !self.state.spots.iter().any(|s| s.id == spot) {
            return Err("There is no room there.".into());
        }
        if !self.models.can_add(model, cab) {
            return Err("The app cannot add that.".into());
        }
        self.rebuild(spot as usize, (Some(model), cab))
    }

    fn change_block(&mut self, block: u32, model: u32, cab: Option<u32>) -> Result<()> {
        let place = self.block(block)?;
        if self.state.blocks[place].part_of.is_some() {
            return Err("A cab changes with its amp.".into());
        }
        if !self.models.can_add(model, cab) {
            return Err("The app cannot add that.".into());
        }
        self.keep_replaced(block);
        self.rebuild(block as usize, (Some(model), cab))
    }

    fn cab_called(&self, id: &str) -> Option<u32> {
        self.models.cab_called(id)
    }

    fn remove_block(&mut self, block: u32) -> Result<()> {
        let place = self.block(block)?;
        if self.state.blocks[place].part_of.is_some() {
            return Err("A cab goes with its amp.".into());
        }
        self.replaced.clear();
        self.rebuild(block as usize, (None, None))
    }

    fn move_block(&mut self, block: u32, to: u32) -> Result<()> {
        let place = self.block(block)?;
        if self.state.blocks[place].part_of.is_some() {
            return Err("A cab moves with its amp.".into());
        }
        let blocks = self.state.blocks.iter();
        let mut places = blocks
            .filter(|b| b.part_of.is_none())
            .map(|b| b.id)
            .chain(self.state.spots.iter().map(|s| s.id));
        if to == block || !places.any(|id| id == to) {
            return Err("That is not a place to move it to.".into());
        }
        let shown = self.shown()?;
        self.replaced.clear();
        self.rearrange(|link| changes::move_slot(link, &shown, block as usize, to as usize))
    }

    fn set_paths(&mut self, paths: &Paths) -> Result<()> {
        let shown = self.shown()?;
        self.replaced.clear();
        self.rearrange(|link| changes::set_paths(link, &shown, paths))
    }

    fn rename(&mut self, name: &str) -> Result<()> {
        let name = preset_name(name)?;
        if self.is_copying() {
            return Err("A backup is being made. Rename when it has finished.".into());
        }
        let preset = self.state.preset;
        self.change(|link| changes::rename(link, preset, name))??;
        if let Some(now) = self.names.get_mut(preset) {
            *now = name.into();
        }
        Ok(())
    }

    fn rename_snapshot(&mut self, index: usize, name: &str) -> Result<()> {
        let name = snapshot_name(name)?;
        self.rearrange(|link| changes::rename_snapshot(link, index, name))
    }

    fn copy_snapshot(&mut self, from: usize, to: usize) -> Result<()> {
        self.rearrange(|link| changes::copy_snapshot(link, from, to))
    }

    fn delete_preset(&mut self, index: usize, name: &str) -> Result<()> {
        if self.is_copying() {
            return Err("A backup is being made. Delete when it has finished.".into());
        }
        let library = self.library.clone();
        let device = self.state.device.clone();
        let outcome = self.change(|link| changes::delete(link, &library, &device, index, name))?;
        self.backups().version += 1;
        let (names, was_playing) = outcome?;
        self.take_names(names);
        self.unknown.insert(index);
        // Nobody should be told of a sound in it until it is looked into again.
        if let Some(inside) = self.inside.get_mut(index) {
            *inside = Some(vec![]);
        }
        if was_playing {
            self.edits.loaded();
            self.forget_changes();
            self.state.edited = false;
            self.state.epoch += 1;
            self.read_at = Some(Instant::now());
        }
        Ok(())
    }

    fn move_preset(&mut self, going: Move, name: &str) -> Result<()> {
        self.check_free()?;
        going.check()?;
        let names = self.ask(Link::preset_names)?;
        self.take_names(names);
        if self.names.get(going.from).is_none_or(|n| n != name) {
            return Err(NOT_THERE.into());
        }
        self.write(Restoring::moving(going));
        Ok(())
    }

    fn copy_preset(&mut self, from: usize, to: usize, name: &str) -> Result<()> {
        self.check_free()?;
        let names = self.ask(Link::preset_names)?;
        self.take_names(names);
        if self.names.get(from).is_none_or(|n| n != name) {
            return Err(NOT_THAT_COPY.into());
        }
        // The name alone proves nothing: people build a sound and never give it one.
        let is_named = self.names.get(to).is_none_or(|n| !is_unnamed(n));
        let there = self.ask(|link| link.stored_preset(to))?;
        if is_named || there.is_some_and(|p| has_blocks(&p)) {
            self.unknown.insert(to);
            return Err(in_use(to, "copied"));
        }
        self.write(Restoring::copying(from, to));
        Ok(())
    }

    fn moved(&mut self) -> Option<Move> {
        self.moved.take()
    }

    fn read_settings(&mut self) -> Result<()> {
        if self.restoring.is_some() {
            return Err(RESTORING.into());
        }
        self.state.settings = self.ask(settings::read_shown)?;
        Ok(())
    }

    fn set_setting(&mut self, id: u32, value: u8) -> Result<()> {
        if !has_choice(id, value) {
            return Err(NOT_A_CHOICE.into());
        }
        let (taken, now) = self.change(|link| {
            let taken = settings::choose(link, id, value)?;
            Ok((taken, settings::read_shown(link)?))
        })?;
        self.state.settings = now;
        if !taken {
            return Err("The pedal did not take that setting.".into());
        }
        Ok(())
    }

    fn read_responses(&mut self) -> Result<()> {
        if self.restoring.is_some() {
            return Err(RESTORING.into());
        }
        self.state.responses = self.ask(responses::read)?;
        Ok(())
    }

    fn install_responses(&mut self, new: Vec<NewResponse>) -> Result<()> {
        self.check_free()?;
        let pieces = new.into_iter().map(|response| Piece::Response {
            slot: response.slot.into(),
            name: response.name,
            samples: response.samples,
        });
        self.put_back(pieces.collect(), Source::File);
        Ok(())
    }

    fn rename_response(&mut self, slot: u8, was: &str, name: &str) -> Result<()> {
        let name = response_name(name)?;
        self.check_free()?;
        self.responses_changed();
        let (outcome, now) = self.change(|link| {
            let outcome = responses::rename(link, slot, was, name)?;
            Ok((outcome, responses::read(link)?))
        })?;
        self.state.responses = now;
        outcome
    }

    fn delete_response(&mut self, slot: u8, name: &str) -> Result<()> {
        self.check_free()?;
        self.responses_changed();
        let library = self.library.clone();
        let device = self.state.device.clone();
        let (outcome, now) = self.change(|link| {
            let outcome = responses::delete(link, &library, &device, slot, name)?;
            Ok((outcome, responses::read(link)?))
        })?;
        self.backups().version += 1;
        self.state.responses = now;
        outcome
    }

    fn set_connected(&mut self, connected: bool) -> Result<()> {
        if self.restoring.is_some() {
            return Err(RESTORING.into());
        }
        if self.is_copying() {
            return Err("A backup is being made. Disconnect when it has finished.".into());
        }
        // Dropping it says goodbye, so the pedal is ready for the next one.
        self.link = None;
        self.state.released = !connected;
        self.retry_wait = LOOK_AGAIN;
        self.lost(if connected { LOOKING } else { RELEASED }.into());
        self.retry_at = Instant::now();
        Ok(())
    }

    fn assign_switch(&mut self, block: u32, number: Option<u8>) -> Result<()> {
        self.check_whole(block)?;
        number.map_or(Ok(()), |number| Controller::Footswitch(number).check())?;
        self.assign(Wish::Switch {
            slot: block,
            number,
        })
    }

    fn assign_midi(&mut self, block: u32, cc: Option<u8>) -> Result<()> {
        self.check_whole(block)?;
        cc.map_or(Ok(()), |cc| Controller::Midi(cc).check())?;
        self.assign(Wish::Midi { slot: block, cc })
    }

    fn assign_control(
        &mut self,
        block: u32,
        param: u32,
        controller: Option<Controller>,
    ) -> Result<()> {
        self.param(block, param)?;
        controller.map_or(Ok(()), Controller::check)?;
        self.assign(Wish::Control {
            knob: Knob::new(block, param),
            to: controller,
        })
    }

    fn set_travel(&mut self, block: u32, param: u32, end: End, value: f32) -> Result<()> {
        let control = self.param(block, param)?;
        control.check(value)?;
        let share = (value - control.min) / (control.max - control.min);
        let model = self.loaded.as_ref().and_then(|loaded| {
            let slot = loaded.slots.get(Knob::new(block, param).slot)?;
            if block >= SECOND_HALF {
                slot.paired
            } else {
                slot.model
            }
        });
        let text = model.and_then(|model| self.models.text_for(model, param as usize, value));
        let of_this = |a: &Assignment| (a.block, a.param) == (block, Some(param));
        let assigned = self.state.assignments.iter();
        let place = assigned
            .clone()
            .position(|a| of_this(a) && a.travel.is_some())
            .ok_or(NO_TRAVEL)?;
        self.change(|link| link.set_end(Knob::new(block, param), end, share))?;
        if let Some(travel) = &mut self.state.assignments[place].travel {
            match end {
                End::Min => (travel.min, travel.min_text) = (value, text),
                End::Max => (travel.max, travel.max_text) = (value, text),
            }
        }
        self.edits.made();
        self.state.edited = true;
        Ok(())
    }

    fn set_footswitch(&mut self, wanted: Footswitch) -> Result<()> {
        let wanted = wanted.checked()?;
        let now = self.change(|link| assigning::set_footswitch(link, &wanted))??;
        self.take_assignments(now);
        Ok(())
    }

    fn before_change(&mut self, turning: Option<Turning>) {
        self.see_new_snapshot();
        self.keep_for_undo(turning);
    }

    fn params_before(&self, block: u32) -> Vec<Param> {
        let blocks = self
            .history
            .start()
            .map(|kept| blocks_of(&kept.preset, &self.models));
        let block = blocks.and_then(|all| all.into_iter().find(|b| b.id == block));
        block.map_or_else(Vec::new, |b| b.params)
    }

    fn catch_up(&mut self) -> Result<()> {
        self.hear_what_is_new()?;
        self.settle();
        Ok(())
    }

    fn hear_edits(&mut self) -> Result<()> {
        // What is asked for is refused then, and says why.
        if self.state.read_only || self.restoring.is_some() || self.link.is_none() {
            return Ok(());
        }
        self.hear_what_is_new()?;
        // The pedal does not always say that something was changed, only that there is news.
        if self.is_news
            && !self.stale
            && !self.state.edited
            && let Some(link) = self.link.take()
        {
            self.read_at = Some(Instant::now());
            self.keep_up(link);
        }
        Ok(())
    }

    fn began_with(&self, block: u32, model: u32) -> bool {
        let began = self.history.before_run(Turning::Model(block));
        let blocks = began.map(|kept| blocks_of(&kept.preset, &self.models));
        let block = blocks.and_then(|all| all.into_iter().find(|b| b.id == block));
        block.is_some_and(|b| self.models.new_block(model).model == b.model)
    }

    fn as_left(&self, block: u32, model: u32, cab: Option<u32>) -> Option<Vec<Block>> {
        let model = self.models.new_block(model).model;
        let is_it = |was: &&Vec<Block>| {
            was[0].id == block && was[0].model == model && (was.len() > 1) == cab.is_some()
        };
        self.replaced.iter().find(is_it).cloned()
    }

    fn after_change(&mut self, worked: bool) {
        self.history.end(worked);
    }

    fn settle(&mut self) {
        let give_up = Instant::now() + REREAD;
        while self.read_at.is_some() && Instant::now() < give_up {
            // What goes wrong here is in the state, and the next change says so.
            let _ = self.poll();
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn step(&mut self, way: Way) -> Result<()> {
        self.take_step(way)
    }

    fn compare(&mut self, saved: bool) -> Result<()> {
        self.hear(saved)
    }

    fn bring_back(&mut self, wanted: bool) -> Result<()> {
        if wanted {
            self.play_unsaved()
        } else {
            self.leave_unsaved()
        }
    }

    fn saved(&mut self) -> Result<Saved> {
        self.stored_version()
    }

    fn save(&mut self) -> Result<()> {
        if self.is_copying() {
            return Err("A backup is being made. Save when it has finished.".into());
        }
        let library = self.library.clone();
        let preset = self.state.preset;
        if !self.change(|link| changes::save(link, &library, preset))?? {
            // What plays is the only one that has everything.
            self.edits.unsaved();
            self.state.edited = true;
            return Err(format!(
                "{} was saved, but does not match what was playing. Check it on the pedal. \
                 The old version is in the backups folder.",
                slot_label(preset)
            ));
        }
        self.edits.saved();
        self.history.rest();
        self.nothing_kept_is_saved();
        self.state.edited = false;
        self.unknown.insert(preset);
        Ok(())
    }

    fn send_edit(&mut self, edit: &Edit, other: Option<Held>) -> Result<Tried> {
        self.send(edit, other)
    }

    fn save_as(&mut self, to: usize, name: &str) -> Result<()> {
        let name = new_name(name)?;
        self.check_free()?;
        let preset = self.state.preset;
        let outcome = self.change(|link| changes::save_as(link, preset, to, name))?;
        // Even if it went wrong there may be something in it now.
        self.unknown.insert(to);
        let (names, switched) = outcome?;
        self.take_names(names);
        switched?;
        self.edits.loaded();
        self.forget_changes();
        self.state.edited = false;
        self.state.epoch += 1;
        self.read_at = Some(Instant::now());
        Ok(())
    }

    fn restore(&mut self, backup: &str, parts: &[Part], only: Option<usize>) -> Result<()> {
        self.check_free()?;
        let device = &self.state.device;
        let copy = match only {
            Some(index) => self.library.read_copy(backup, index, &self.names)?,
            None => None,
        };
        let kept = if let Some(copy) = copy {
            vec![copy]
        } else if parts.contains(&Part::Presets) {
            self.library.read(backup, device, only)?
        } else {
            vec![]
        };
        let damaged =
            |what: &str| format!("The backup's copy of {what} is damaged. Nothing was restored.");
        for slot in &kept {
            let bytes = slot.bytes.as_deref();
            if slot.index >= self.names.len() || bytes.is_some_and(|b| Preset::parse(b).is_none()) {
                return Err(damaged(&slot_label(slot.index)));
            }
        }
        let extras = if parts == [Part::Presets] {
            vec![]
        } else {
            self.library.read_extras(backup, device, parts)?
        };
        for piece in &extras {
            if let Piece::Favorite { name, block } = piece
                && favorite_document(block).is_none()
            {
                return Err(damaged(name));
            }
        }
        let pieces: Vec<Piece> = kept.into_iter().map(Piece::Preset).chain(extras).collect();
        if pieces.is_empty() {
            return Err("That backup does not have that.".into());
        }
        self.put_back(pieces, Source::Backup);
        Ok(())
    }

    fn export(&mut self, index: usize) -> Result<Kept> {
        if self.restoring.is_some() {
            return Err(RESTORING.into());
        }
        let name = self.names.get(index).ok_or("There is no such slot.")?;
        let name = name.clone();
        let bytes = self.ask(|link| link.stored_bytes(index))?;
        Ok(Kept { index, name, bytes })
    }

    fn import(&mut self, presets: Vec<Incoming>) -> Result<()> {
        self.check_free()?;
        if presets.iter().any(|p| p.index >= self.names.len()) {
            return Err("The pedal has fewer slots than that. Nothing was imported.".into());
        }
        let pieces = presets.into_iter().map(|preset| {
            let Incoming { index, name, .. } = preset;
            let bytes = match preset.sound {
                Sound::Recipe(recipe) => {
                    return Piece::Built {
                        index,
                        name,
                        recipe,
                    };
                }
                Sound::Exact(bytes) => Some(bytes),
                Sound::Empty => None,
            };
            Piece::Preset(Kept { index, name, bytes })
        });
        self.put_back(pieces.collect(), Source::File);
        Ok(())
    }

    fn keep_responses(&mut self) -> Result<()> {
        self.start_keeping()
    }

    fn earlier(&mut self, index: usize) -> Result<Vec<Version>> {
        let now = self.export(index)?.bytes;
        let device = &self.state.device;
        let now = now.as_deref();
        Ok(self.library.earlier(index, device, now, &self.names))
    }

    fn compared(&mut self, index: usize, backup: &str) -> Result<Compared> {
        self.compare_with_now(index, backup)
    }

    fn keep_dropped(&mut self) {
        self.keep_what_is_dropped();
    }

    fn keep_try(&mut self) -> Result<()> {
        self.keep_playing_as_try()
    }

    fn hear_try(&mut self, number: u32) -> Result<()> {
        self.play_try(number)
    }

    fn drop_try(&mut self, number: u32) {
        self.tries.remove(number);
        self.state.trying = self.state.trying.filter(|playing| *playing != number);
    }

    fn compared_try(&mut self, number: u32) -> Result<Compared> {
        self.compare_with_try(number)
    }

    fn hear_version(&mut self, backup: &str) -> Result<()> {
        self.play_version_of(backup)
    }

    fn back_up(&mut self, full: bool) -> Result<()> {
        if self.restoring.is_some() {
            return Err(RESTORING.into());
        }
        if self.is_copying() {
            return Err("A backup is already being made.".into());
        }
        if self.link.is_none() {
            return Err("The pedal is not connected.".into());
        }
        let kind = if full { Kind::Full } else { Kind::Presets };
        let backup = self.library.begin(&self.state.device, kind)?;
        self.copying = Some(Copying::new(backup, kind));
        let backups = self.backups();
        backups.running = Some(0);
        backups.problem = None;
        backups.restored = None;
        Ok(())
    }
}
