//! What the rest of the program needs from a pedal, real or simulated.

use serde::{Deserialize, Serialize};

use crate::assignments::{Assignment, Controller, End, Footswitch};
use crate::backup::{Kept, Version};
use crate::files::Incoming;
use crate::offline_edits::{Answer, Edit, Held, Tried};
use crate::responses::{NewResponse, Response};
use crate::settings::Settings;
use crate::undo::{NOTHING_THERE, Turning, Way};
use crate::xl::{PER_BANK, PRESETS};

/// An error is a sentence to show to whoever is holding the phone.
pub type Result<T> = std::result::Result<T, String>;

/// Why no changes can be brought back.
pub const NOTHING_LEFT: &str = "There are no unsaved changes to bring back.";

/// A block and its cab, in this order, out of all blocks of a preset.
pub fn with_cab(blocks: Vec<Block>, block: u32) -> Vec<Block> {
    let own = |b: &Block| b.id == block || b.part_of == Some(block);
    let mut parts: Vec<_> = blocks.into_iter().filter(own).collect();
    parts.sort_by_key(|b| b.part_of.is_some());
    parts
}

/// A pedal. Calls may block, so only the engine's thread makes them.
pub trait Device: Send {
    /// Every preset slot, in order.
    fn presets(&self) -> Vec<PresetEntry>;
    /// What is playing, and everything about it that can be shown.
    fn state(&self) -> State;

    /// Load a preset. Unsaved changes to the one that was playing are lost.
    fn select_preset(&mut self, index: usize) -> Result<()>;
    /// Choose one of the snapshots of the preset that is playing.
    fn select_snapshot(&mut self, index: usize) -> Result<()>;
    /// Switch a block on or off, along with a cab that shares it.
    fn set_enabled(&mut self, block: u32, enabled: bool) -> Result<()>;
    /// Turn one of a block's controls.
    fn set_param(&mut self, block: u32, param: u32, value: f32) -> Result<()>;
    /// Change the tempo of the preset that is playing.
    fn set_tempo(&mut self, bpm: f32) -> Result<()>;

    /// Put a model in one of the free `spots`, with a cab sharing the block if
    /// one is given. Models go by the pedal's own numbers. The new block's id
    /// is the spot's.
    fn add_block(&mut self, spot: u32, model: u32, cab: Option<u32>) -> Result<()>;
    /// Put another model where a block is, as `add_block` would in a free place.
    /// It starts with its own settings, and the block keeps its id.
    fn change_block(&mut self, block: u32, model: u32, cab: Option<u32>) -> Result<()>;
    /// The number of the cab with this id, if there is one, to pair it with an amp.
    fn cab_called(&self, _id: &str) -> Option<u32> {
        None
    }
    /// Empty a block's place. A cab that shares the block goes too.
    fn remove_block(&mut self, block: u32) -> Result<()>;
    /// Put a block where another one or a free spot is. Along one path the
    /// blocks between shift to make room. From one path to another, the two
    /// places are exchanged.
    fn move_block(&mut self, block: u32, to: u32) -> Result<()>;
    /// Divide the blocks over two paths, or put them all back on one.
    fn set_paths(&mut self, paths: &Paths) -> Result<()>;

    /// Have a footswitch turn a block on and off, in place of the one that does, or none.
    fn assign_switch(&mut self, _block: u32, _number: Option<u8>) -> Result<()> {
        Err(NOTHING_TO_ASSIGN.into())
    }
    /// The same for a MIDI control. A block can have both.
    fn assign_midi(&mut self, _block: u32, _cc: Option<u8>) -> Result<()> {
        Err(NOTHING_TO_ASSIGN.into())
    }
    /// Have something move one of a block's controls, or nothing.
    fn assign_control(
        &mut self,
        _block: u32,
        _param: u32,
        _controller: Option<Controller>,
    ) -> Result<()> {
        Err(NOTHING_TO_ASSIGN.into())
    }
    /// Say how far it is moved: where it stands at this `end`.
    fn set_travel(&mut self, _block: u32, _param: u32, _end: End, _value: f32) -> Result<()> {
        Err(NOTHING_TO_ASSIGN.into())
    }
    /// Have a footswitch that does something behave like this.
    fn set_footswitch(&mut self, _wanted: Footswitch) -> Result<()> {
        Err(NOTHING_TO_ASSIGN.into())
    }

    /// The preset that is playing is about to be changed. Keep it as it is now, to go back to.
    /// `turning` is for a control that sends many values for one change.
    fn before_change(&mut self, _turning: Option<Turning>) {}
    /// The controls of this block before the change that is being made, with all that it is more of.
    fn params_before(&self, _block: u32) -> Vec<Param> {
        vec![]
    }
    /// Take in what somebody did on the device in the last moment.
    fn catch_up(&mut self) -> Result<()> {
        Ok(())
    }
    /// The same, as far as it takes to know whether something is unsaved. It is quicker.
    fn hear_edits(&mut self) -> Result<()> {
        Ok(())
    }
    /// Whether this block had this model before several were tried in it one after another.
    fn began_with(&self, _block: u32, _model: u32) -> bool {
        false
    }
    /// The block with its cab, as it was when it had that model and was changed for another. Nothing if it never had.
    fn as_left(&self, _block: u32, _model: u32, _cab: Option<u32>) -> Option<Vec<Block>> {
        None
    }
    /// Whether that change was made.
    fn after_change(&mut self, _worked: bool) {}
    /// Wait until what is known of the preset is how it is after a change, if that takes a while.
    fn settle(&mut self) {}
    /// Take the last change back, or make it again.
    fn step(&mut self, _way: Way) -> Result<()> {
        Err(NOTHING_THERE.into())
    }

    /// Play the preset as it is `saved`, to compare, or the one with unsaved changes again. The
    /// snapshot stays the same.
    fn compare(&mut self, _saved: bool) -> Result<()> {
        Err(NOTHING_SAVED.into())
    }

    /// Play the `unsaved` changes from before the pedal was last off, or leave them where they are,
    /// among the earlier versions of their preset.
    fn bring_back(&mut self, _wanted: bool) -> Result<()> {
        Err(NOTHING_LEFT.into())
    }

    /// What is stored in the slot that the playing preset was loaded from.
    fn saved(&mut self) -> Result<Saved> {
        Err(NOTHING_SAVED.into())
    }
    /// Store what is playing in the slot it was loaded from.
    fn save(&mut self) -> Result<()>;
    /// Store what is playing in a blank slot under this `name`, and play that one from then on. The
    /// slot it was loaded from stays as it is stored. If anything goes wrong, nothing is switched.
    fn save_as(&mut self, _to: usize, _name: &str) -> Result<()> {
        Err("This pedal cannot save to another slot.".into())
    }
    /// Give the preset that is playing another name, in the slot it was loaded
    /// from. This lasts. Its sound is not saved with it.
    fn rename(&mut self, name: &str) -> Result<()>;

    /// Give a snapshot of the preset that is playing another name.
    fn rename_snapshot(&mut self, index: usize, name: &str) -> Result<()>;
    /// Make a snapshot sound like another one. It keeps its own name.
    fn copy_snapshot(&mut self, from: usize, to: usize) -> Result<()>;

    /// Empty a slot, if it still holds the preset of this `name`. This lasts.
    fn delete_preset(&mut self, index: usize, name: &str) -> Result<()>;

    /// Put a preset in another slot, if it still has this `name`. This lasts. With a real
    /// pedal this only starts it, and polling does the work.
    fn move_preset(&mut self, going: Move, name: &str) -> Result<()>;

    /// Put what is stored in a slot in a blank one too, if it still has this `name`. This lasts.
    /// With a real pedal this only starts it, and polling does the work.
    fn copy_preset(&mut self, _from: usize, _to: usize, _name: &str) -> Result<()> {
        Err("This pedal cannot copy presets.".into())
    }

    /// The move that has finished since this was last asked.
    fn moved(&mut self) -> Option<Move> {
        None
    }

    /// What each slot has in it as it is stored, or nothing where that is not known yet.
    fn inside(&self) -> Vec<Option<Vec<Gear>>>;

    /// Start copying every preset to this computer, and with `full` everything
    /// else worth keeping too. Polling does the work.
    fn back_up(&mut self, _full: bool) -> Result<()> {
        Err("Only a real pedal can be backed up.".into())
    }

    /// The versions that a slot had before the one that is stored in it now.
    fn earlier(&mut self, _index: usize) -> Result<Vec<Version>> {
        Err("Only a real pedal can be backed up.".into())
    }

    /// One of them, and what is stored in the slot now.
    fn compared(&mut self, _index: usize, _backup: &str) -> Result<Compared> {
        Err("Only a real pedal can be backed up.".into())
    }

    /// Unsaved changes are about to be lost, and somebody agreed to that. Keep them anyway, among the
    /// earlier versions of their preset, if there are any.
    fn keep_dropped(&mut self) {}

    /// Keep what is playing as one of several tries, to switch between them.
    fn keep_try(&mut self) -> Result<()> {
        Err(NO_SUCH_TRY.into())
    }

    /// Play the try with this number, as a change that is not saved.
    fn hear_try(&mut self, _number: u32) -> Result<()> {
        Err(NO_SUCH_TRY.into())
    }

    /// Take one off the list.
    fn drop_try(&mut self, _number: u32) {}

    /// What is playing, and the try with this number, to tell what is different.
    fn compared_try(&mut self, _number: u32) -> Result<Compared> {
        Err(NO_SUCH_TRY.into())
    }

    /// Play one of them in the preset that is playing, as a change that is not saved.
    fn hear_version(&mut self, _backup: &str) -> Result<()> {
        Err("Only a real pedal can be backed up.".into())
    }

    /// Start putting these parts of a backup back. `only` leaves out all presets
    /// but one. Polling does the work.
    fn restore(&mut self, _backup: &str, _parts: &[Part], _only: Option<usize>) -> Result<()> {
        Err("Only a real pedal can be restored.".into())
    }

    /// A preset as it is stored, for a file.
    fn export(&mut self, _index: usize) -> Result<Kept> {
        Err("Only a real pedal has presets to export.".into())
    }

    /// Start putting presets from a file in the slots they name. Polling does the
    /// work.
    fn import(&mut self, _presets: Vec<Incoming>) -> Result<()> {
        Err("Only a real pedal can take presets from a file.".into())
    }

    /// Put what a phone changed offline into its slot. `other` has the bytes to make it from, if the slot does not.
    fn send_edit(&mut self, _edit: &Edit, _other: Option<Held>) -> Result<Tried> {
        let words = "Only a real pedal can take changes that were made offline.".into();
        Ok(Tried::Answered(Answer::Refused { words }))
    }

    /// Look up how the pedal itself is set up, as somebody may have changed that on it.
    fn read_settings(&mut self) -> Result<()> {
        Err(NO_SETTINGS.into())
    }

    /// Give one of the pedal's own settings another of its choices. This lasts.
    fn set_setting(&mut self, _id: u32, _value: u8) -> Result<()> {
        Err(NO_SETTINGS.into())
    }

    /// Let go of the pedal and leave it alone, or connect to it anew. What is
    /// playing on it, saved or not, stays as it is.
    fn set_connected(&mut self, connected: bool) -> Result<()>;

    /// Look up which impulse responses there are.
    fn read_responses(&mut self) -> Result<()> {
        Err(NO_RESPONSES.into())
    }

    /// Start putting these in their slots, in place of what is there. Polling does
    /// the work. This lasts.
    fn install_responses(&mut self, _new: Vec<NewResponse>) -> Result<()> {
        Err(NO_RESPONSES.into())
    }

    /// Give one another name, if it is still called what it `was`. This lasts.
    fn rename_response(&mut self, _slot: u8, _was: &str, _name: &str) -> Result<()> {
        Err(NO_RESPONSES.into())
    }

    /// Delete one, if its slot still holds the one of this `name`. This lasts.
    fn delete_response(&mut self, _slot: u8, _name: &str) -> Result<()> {
        Err(NO_RESPONSES.into())
    }

    /// See that this computer has a copy of the impulse responses as they are now. Polling
    /// does the work, and nobody hears of it.
    fn keep_responses(&mut self) -> Result<()> {
        Ok(())
    }

    /// Take in anything that happened on the pedal itself. True if the state
    /// changed. Called often, even when nobody is sending commands.
    fn poll(&mut self) -> Result<bool>;

    /// Pretend somebody used the pedal's own controls. Simulator only.
    fn press_panel(&mut self, _action: PanelAction) -> Result<()> {
        Err("Only the simulated pedal can do that.".into())
    }
}

/// Why there is nothing to set up.
const NO_RESPONSES: &str = "This pedal has no IRs to change.";
const NOTHING_TO_ASSIGN: &str = "This pedal has nothing to assign.";
const NO_SETTINGS: &str = "This pedal has no settings to show.";

/// What a backup can hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    Presets,
    /// The pedal's own menu of global settings.
    Settings,
    /// Impulse responses.
    Responses,
    /// Blocks saved with their settings, to use in any preset.
    Favorites,
}

/// What somebody can do on the simulated pedal itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelAction {
    NextPreset,
    NextSnapshot,
}

/// What the pedal's screen calls a preset slot.
pub fn slot_label(index: usize) -> String {
    let letter = (b'A' + (index % PER_BANK) as u8) as char;
    format!("{:02}{letter}", index / PER_BANK + 1)
}

/// A preset on its way to another slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Move {
    pub from: usize,
    pub to: usize,
    /// The two change places. Otherwise all those between them make room.
    pub swap: bool,
}

impl Move {
    /// Whether there are such slots, and it goes anywhere.
    pub fn check(self) -> Result<()> {
        if self.from >= PRESETS || self.to >= PRESETS {
            return Err("There is no such slot.".into());
        }
        if self.from == self.to {
            return Err("It is in that slot already.".into());
        }
        Ok(())
    }

    /// Where the preset in this slot is afterwards.
    pub fn now_in(self, index: usize) -> usize {
        let Self { from, to, swap } = self;
        if index == from {
            to
        } else if swap {
            if index == to { from } else { index }
        } else if from < index && index <= to {
            index - 1
        } else if to <= index && index < from {
            index + 1
        } else {
            index
        }
    }

    /// Every slot that gets another preset, and the slot which that comes from.
    pub fn sources(self) -> Vec<(usize, usize)> {
        let between = self.from.min(self.to)..=self.from.max(self.to);
        between
            .map(|index| (self.now_in(index), index))
            .filter(|(slot, source)| slot != source)
            .collect()
    }
}

/// More tries than this are hard to tell apart, and to fit on a phone.
pub const MOST_TRIES: usize = 6;

/// Why a try cannot be played.
pub const NO_SUCH_TRY: &str = "That try is no longer there.";

/// Several sounds that somebody made of the preset that is playing, each with its number.
#[derive(Debug, Clone)]
pub struct Tries<T> {
    all: Vec<(u32, T)>,
    /// The number of the one before.
    last: u32,
}

impl<T> Default for Tries<T> {
    fn default() -> Self {
        Self {
            all: vec![],
            last: 0,
        }
    }
}

impl<T> Tries<T> {
    pub fn numbers(&self) -> Vec<u32> {
        self.all.iter().map(|(number, _)| *number).collect()
    }

    pub fn get(&self, number: u32) -> Result<&T> {
        let found = self.all.iter().find(|(n, _)| *n == number);
        found.map(|(_, it)| it).ok_or_else(|| NO_SUCH_TRY.into())
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.all.iter_mut().map(|(_, it)| it)
    }

    /// The number of the first one that `is_it`.
    pub fn number_of(&self, is_it: impl Fn(&T) -> bool) -> Option<u32> {
        self.all.iter().find(|(_, it)| is_it(it)).map(|(n, _)| *n)
    }

    /// Keep another one, unless there `is_it` already. A number is not used again before all are cleared:
    /// another phone may still show the one that had it.
    pub fn add(&mut self, new: T, is_it: impl Fn(&T) -> bool) -> Result<u32> {
        if let Some(number) = self.number_of(is_it) {
            return Err(format!("This is already try {number}."));
        }
        if self.all.len() >= MOST_TRIES {
            return Err(format!(
                "There are {MOST_TRIES} tries already. Delete one first."
            ));
        }
        self.last += 1;
        self.all.push((self.last, new));
        Ok(self.last)
    }

    pub fn remove(&mut self, number: u32) {
        self.all.retain(|(n, _)| *n != number);
    }

    pub fn clear(&mut self) {
        self.all.clear();
        self.last = 0;
    }
}

/// Why there is nothing to compare with.
pub const NOTHING_SAVED: &str = "There is no saved version to compare with.";

/// Why nothing is compared.
pub const NOT_EDITED: &str = "There are no changes to compare.";

/// What is wrong when `released`.
pub const RELEASED: &str = "Disconnected. Another program can use the pedal now.";

/// Why a preset is not deleted if its slot was given another one meanwhile.
pub const NOT_THAT_ONE: &str = "Another preset is in that slot now. Nothing was deleted.";

/// Why a preset is not moved if its slot was given another one meanwhile.
pub const NOT_THERE: &str = "Another preset is in that slot now. Nothing was moved.";

/// Why a preset is not copied if its slot was given another one meanwhile.
pub const NOT_THAT_COPY: &str = "Another preset is in that slot now. Nothing was copied.";

/// Why nothing is `done`, such as copied, over a slot that is in use, whatever it is called.
pub fn in_use(index: usize, done: &str) -> String {
    let label = slot_label(index);
    format!("There is a sound in {label}. Choose another slot. Nothing was {done}.")
}

/// Why nothing is copied to or from a snapshot.
pub const NOT_A_COPY: &str = "Choose another snapshot to copy to.";

/// The most letters in a preset's name.
const LONGEST_NAME: usize = 16;
/// The most letters in a snapshot's name: as many as in the pedal's own, like
/// "SNAPSHOT 1". None longer was found in any preset.
const LONGEST_SNAPSHOT_NAME: usize = 10;

/// A preset's name as the pedal can keep and show it.
pub fn preset_name(name: &str) -> Result<&str> {
    checked_name("A preset", name, LONGEST_NAME)
}

/// The name of a preset that gets a slot of its own. That of an unused slot would hide it.
pub fn new_name(name: &str) -> Result<&str> {
    let name = preset_name(name)?;
    if is_unnamed(name) {
        return Err("Unused slots are called New Preset. Choose another name.".into());
    }
    Ok(name)
}

/// A snapshot's name as the pedal can keep and show it.
pub fn snapshot_name(name: &str) -> Result<&str> {
    checked_name("A snapshot", name, LONGEST_SNAPSHOT_NAME)
}

/// A name without the spaces around it, if it has at most the `longest` number of letters.
pub fn checked_name<'a>(whose: &str, name: &'a str, longest: usize) -> Result<&'a str> {
    let name = name.trim();
    if name.is_empty() {
        return Err(format!("{whose} needs a name."));
    }
    if !name.chars().all(|c| c == ' ' || c.is_ascii_graphic()) {
        return Err("The pedal can only show plain letters, numbers and signs.".into());
    }
    if name.len() > longest {
        return Err(format!("{whose}'s name has at most {longest} characters."));
    }
    Ok(name)
}

/// As much of a name from elsewhere as the pedal can keep and show.
pub fn tidy_name(name: &str) -> String {
    let shown = name.chars().filter(|c| *c == ' ' || c.is_ascii_graphic());
    let shown: String = shown.collect();
    let short: String = shown.trim().chars().take(LONGEST_NAME).collect();
    match short.trim_end() {
        "" => "No name".into(),
        short => short.into(),
    }
}

/// A preset slot, for a list of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PresetEntry {
    pub index: usize,
    /// What the pedal's own screen calls the slot, such as `01A`.
    pub label: String,
    pub name: String,
    /// Nobody has put anything in it, as far as is known.
    pub unused: bool,
}

/// An amp or effect, as far as needed to know it again in the list of all there are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gear {
    pub name: String,
    pub based_on: Option<String>,
    pub kind: Category,
}

impl From<&Block> for Gear {
    fn from(block: &Block) -> Self {
        Self {
            name: block.name.clone(),
            based_on: block.based_on.clone(),
            kind: block.category,
        }
    }
}

/// What a pedal calls the slots that nobody has used. The name alone proves nothing: people build a
/// sound and never give it one.
pub fn is_unnamed(name: &str) -> bool {
    name.trim() == "New Preset"
}

/// All that a phone shows of the pedal. Every phone gets all of it on every change.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct State {
    pub device: String,
    /// The version of its firmware, such as `3.80`, if it said.
    pub firmware: Option<String>,
    pub simulated: bool,
    /// The pedal can be looked at but not changed.
    pub read_only: bool,
    /// What is wrong, when the pedal cannot be shown.
    pub problem: Option<String>,
    /// Somebody disconnected the pedal in the app, so it is not looked for.
    pub released: bool,
    /// Goes up each time a preset is loaded, and when its blocks are others or elsewhere. An edit names
    /// the epoch it was made against, so one sent just before that cannot land on the wrong preset or block.
    pub epoch: u64,
    pub preset: usize,
    pub edited: bool,
    /// The saved version is playing, and the one with unsaved changes is kept meanwhile.
    pub comparing: bool,
    /// There is a change to take back.
    pub can_undo: bool,
    /// There is one that was taken back, to make again.
    pub can_redo: bool,
    /// Changes from before the pedal was last off, which can be brought back.
    pub unsaved: Option<UnsavedChanges>,
    /// The earlier version that is playing just as it was, as `Version::id`.
    pub version: Option<String>,
    /// The numbers of the tries that were kept of this preset.
    pub tries: Vec<u32>,
    /// The one of them that is playing just as it was kept.
    pub trying: Option<u32>,
    pub tempo: f32,
    pub snapshot: usize,
    pub snapshots: Vec<String>,
    pub blocks: Vec<Block>,
    /// Where a block can be added: one place for each gap between blocks.
    pub spots: Vec<Spot>,
    /// Where the two paths part and meet again, if there are two.
    pub fork: Option<Fork>,
    /// What switches blocks and moves controls.
    pub assignments: Vec<Assignment>,
    /// The footswitches that do something in this preset.
    pub footswitches: Vec<Footswitch>,
    /// How the pedal itself is set up. Empty if it does not say.
    pub settings: Settings,
    /// Its impulse responses, by slot, as they were when somebody last looked.
    pub responses: Vec<Response>,
    /// `None` when there is nothing to back up.
    pub backups: Option<Backups>,
}

/// Changes that were not saved before the pedal was switched off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnsavedChanges {
    /// The slot of the preset they were made to.
    pub index: usize,
    pub name: String,
    /// When, in seconds since 1970.
    pub taken: i64,
}

/// The version of the preset that is playing which is stored in its slot, to tell what was
/// changed since. In the same words as in `State`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Saved {
    pub tempo: f32,
    /// The one it would be in when loaded. What snapshots move is only comparable if that
    /// is the one that is playing.
    pub snapshot: usize,
    pub snapshots: Vec<String>,
    /// Switched on and off as in the snapshot that is playing.
    pub blocks: Vec<Block>,
    pub fork: Option<Fork>,
    pub assignments: Vec<Assignment>,
    pub footswitches: Vec<Footswitch>,
    /// What is different in the snapshots that do not play now.
    pub elsewhere: Vec<Elsewhere>,
}

/// An earlier version of a preset beside what its slot has now, to tell what putting it back would change.
/// Both are as in the snapshot that the earlier one would play.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Compared {
    /// With what is different `elsewhere` in the earlier version.
    pub now: Saved,
    pub then: Saved,
}

/// What is different from the saved version in a snapshot that does not play now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Elsewhere {
    pub snapshot: usize,
    /// The blocks that are now switched otherwise there, by their ids, and whether they are on.
    pub switched: Vec<(u32, bool)>,
    /// Something else is different too, such as a knob that the snapshot moves.
    pub has_more: bool,
}

/// How backing up and restoring are going.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Backups {
    /// How far along one is, in percent, while it is being made.
    pub running: Option<usize>,
    /// The same for restoring, and for importing.
    pub restoring: Option<usize>,
    /// When the last finished one was made, in seconds since 1970.
    pub latest: Option<i64>,
    /// When the server last looked by itself and found nothing new.
    pub checked: Option<i64>,
    /// Why there was no automatic one for days, if somebody should look at that.
    pub stopped: Option<String>,
    /// What went wrong the last time, in full.
    pub problem: Option<String>,
    /// How the last restore went, if it went well.
    pub restored: Option<String>,
    /// Goes up when there is another one to list, and when something that was asked for ends, well or not.
    pub version: u64,
    /// How often unsaved changes were let go of and are kept among the earlier versions. Not part of
    /// `version`, which also says that something that was asked for is done.
    pub dropped: usize,
}

/// An empty place in the chain. Its lane and position are as for a block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Spot {
    pub id: u32,
    pub lane: u8,
    pub position: u8,
}

/// The stretch of the main path that has another one beside it. In positions, as
/// for a block: from `split` on, and before `join`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fork {
    pub split: u8,
    pub join: u8,
}

/// How somebody wants the blocks divided over two paths.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Paths {
    /// The blocks for the second path, by id. None of them makes it one path.
    pub second: Vec<u32>,
    /// How many of the other blocks come before the split.
    pub split: usize,
    /// How many of them come before the join.
    pub join: usize,
}

/// A place for every block, by column.
#[derive(Debug, PartialEq, Eq)]
pub struct Arrangement {
    pub main: Vec<usize>,
    pub second: Vec<usize>,
    pub split: usize,
    pub join: usize,
}

/// Why blocks cannot be divided as asked.
pub const NOT_PATHS: &str = "The blocks cannot be divided like that.";

/// Lay out `main` blocks on one path and `second` on the one beside it. The
/// second path has to fit between the split and the join, and no column can have
/// a block on both: the pedal shows only one of them. So the ones side by side
/// follow each other. Half the columns to spare go there, and the others after all
/// blocks.
pub fn arrange(columns: usize, main: usize, paths: &Paths) -> Option<Arrangement> {
    let second = paths.second.len();
    let (split, join) = if second == 0 {
        (main, main)
    } else {
        (paths.split, paths.join)
    };
    if split > join || join > main {
        return None;
    }
    let beside = join - split;
    let needed = beside + second;
    let spare = columns.checked_sub(split + needed + main - join)?;
    let width = if second == 0 {
        0
    } else {
        needed + spare - spare / 2
    };
    let column = |place: usize| match place {
        _ if place < join => place,
        _ => split + width + place - join,
    };
    Some(Arrangement {
        main: (0..main).map(column).collect(),
        second: (split + beside..split + needed).collect(),
        split,
        join: split + width,
    })
}

/// The middle of each run of empty places, which leaves room for more on both
/// sides. Where in a gap a block sits makes no difference to the sound.
pub fn gaps<T: Copy>(places: impl IntoIterator<Item = (T, bool)>) -> Vec<T> {
    let mut found = vec![];
    let mut run = vec![];
    for (place, empty) in places {
        if empty {
            run.push(place);
        } else if !run.is_empty() {
            found.push(run[(run.len() - 1) / 2]);
            run.clear();
        }
    }
    if !run.is_empty() {
        found.push(run[(run.len() - 1) / 2]);
    }
    found
}

/// An amp, cab or effect in the preset that is playing.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Block {
    pub id: u32,
    /// The amp this cab shares a block with. The pedal counts the two as one.
    pub part_of: Option<u32>,
    /// 0 is the main path, 1 the parallel one.
    pub lane: u8,
    pub position: u8,
    /// The name on the pedal's own screen.
    pub name: String,
    /// The real amp or pedal it imitates, if there is one.
    pub based_on: Option<String>,
    /// Line 6's id for it. `None` for the simulator's invented blocks.
    pub model: Option<String>,
    /// The pedal's own number for it. That also says whether it is mono or stereo, which its id does not.
    pub number: Option<u32>,
    /// File name of its picture.
    pub picture: Option<String>,
    /// The same, for the one Line 6 drew.
    pub drawing: Option<String>,
    pub category: Category,
    pub enabled: bool,
    pub params: Vec<Param>,
}

/// What kind of thing a block is. The app has a color for each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Dynamics,
    Drive,
    Amp,
    Preamp,
    Cab,
    Eq,
    Modulation,
    Delay,
    Reverb,
    Wah,
    Pitch,
    Filter,
    Ir,
    Volume,
    Send,
    Looper,
    Other,
}

/// One of a block's controls, and where it stands.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Param {
    pub id: u32,
    pub name: String,
    pub value: f32,
    pub min: f32,
    pub max: f32,
    pub step: f32,
    pub unit: String,
    /// Names for each value, when this is a choice rather than an amount.
    pub options: Vec<String>,
    /// The value as the pedal would write it. `None` to use number and unit.
    pub text: Option<String>,
}

impl Param {
    /// Refuse a value the control cannot hold, rather than bend it into one.
    pub fn check(&self, value: f32) -> Result<()> {
        if !value.is_finite() || value < self.min || value > self.max {
            return Err(format!(
                "{} must be between {} and {}",
                self.name, self.min, self.max
            ));
        }
        if !self.options.is_empty() && value.fract() != 0.0 {
            return Err(format!("{} must be one of its choices", self.name));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_make_room_for_the_one_that_moves() {
        let after = |from, to, swap| {
            let going = Move { from, to, swap };
            let mut order = [0, 1, 2, 3, 4];
            for index in 0..order.len() {
                order[going.now_in(index)] = index;
            }
            for (slot, source) in going.sources() {
                assert_eq!(order[slot], source);
            }
            order
        };
        assert_eq!(after(1, 3, false), [0, 2, 3, 1, 4]);
        assert_eq!(after(3, 1, false), [0, 3, 1, 2, 4]);
        assert_eq!(after(1, 3, true), [0, 3, 2, 1, 4]);
        assert_eq!(after(3, 2, false), after(2, 3, true), "neighbors");
        let check = |from, to| {
            Move {
                from,
                to,
                swap: false,
            }
            .check()
        };
        assert!(check(0, PRESETS - 1).is_ok());
        for (from, to) in [(0, PRESETS), (PRESETS, 0), (4, 4)] {
            assert!(check(from, to).is_err(), "{from} {to}");
        }
    }

    #[test]
    fn a_name_has_to_fit_the_pedal() {
        assert_eq!(preset_name("  Two Amps "), Ok("Two Amps"));
        assert_eq!(preset_name("0123456789abcdef"), Ok("0123456789abcdef"));
        for (bad, wanted) in [
            ("", "needs a name"),
            ("   ", "needs a name"),
            ("0123456789abcdefg", "at most 16"),
            ("Café", "plain letters"),
            ("a\nb", "plain letters"),
        ] {
            let error = preset_name(bad).unwrap_err();
            assert!(error.contains(wanted), "{bad:?}: {error}");
        }
        assert_eq!(snapshot_name(" SNAPSHOT 1 "), Ok("SNAPSHOT 1"));
        assert!(snapshot_name("SNAPSHOT 10").is_err());
    }

    #[test]
    fn every_gap_offers_its_middle() {
        let offered = |chain: &str| gaps(chain.chars().map(|c| c == '.').enumerate());
        assert_eq!(offered("........"), [3]);
        assert_eq!(offered("...b...."), [1, 5]);
        assert_eq!(offered("bb.bbb.b"), [2, 6]);
        assert_eq!(offered("bbbbbbbb"), [] as [usize; 0]);
        assert_eq!(offered(""), [] as [usize; 0]);
    }
}
