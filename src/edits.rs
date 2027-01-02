//! Whether the loaded preset has changes that are not saved.
//!
//! The pedal does not say. Its preset info has a flag that other pedals are
//! thought to use for this, but on a real XL (firmware 3.80) it stayed false
//! through every edit. So this follows what the pedal announces instead, and then
//! looks whether anything is really different.

use hx_proto::msgpack::{Key, Value};
use hx_proto::{Preset, rpc};

use crate::pedal::{assignments_of, footswitches_of};
use crate::xl::VOLUME_KNOB;
use crate::xl::announced::{
    BLOCK, KNOB, LOADED, LOADING, SAVED, SNAPSHOT_CHANGED, SNAPSHOT_CHANGING,
};

/// Keeps track of unsaved changes.
#[derive(Default)]
pub struct Edits {
    edited: bool,
    /// Between the start and end of loading a preset or changing snapshot,
    /// blocks change without anyone editing them.
    switching: bool,
    /// Something announced since the last look accounts for a difference.
    explained: bool,
    last: Option<Heard>,
    /// The app changed something itself, or it was unsaved from the start. So it takes more looks to believe that
    /// nothing is different.
    by_app: bool,
    /// The preset when it had no unsaved changes, as it was playing. Only if nothing else can have
    /// changed just then.
    clean: Option<Heard>,
    stored: Stored,
    /// How many times in a row it was found to be like one of these two.
    alike: u8,
    /// How many looks there were since the app had a preset loaded, until the pedal says that it is done.
    loading: Option<u8>,
    snapshot: Snapshot,
    fresh: Fresh,
    /// A knob or a block was announced while a preset was being loaded. That can be a part of loading it, or somebody
    /// who was quick. Only the stored copy tells.
    suspected: bool,
    /// How many times the stored copy could not be read for that.
    unanswered: u8,
    /// Whether there were unsaved changes at the last look and at the one before, though it was never seen how the
    /// preset is without them.
    unseen: bool,
    was_unseen: bool,
}

/// What a preset was like right after the pedal loaded it. The pedal rewrites some that older firmware saved, so the
/// stored copy can differ though nobody changed anything.
#[derive(Default)]
enum Fresh {
    /// Nobody saw it being loaded, or it was changed or saved before it was seen.
    #[default]
    Unknown,
    /// It was loaded just now. The next look that is certain sees it.
    Awaited,
    Seen(Box<Preset>),
}

impl Fresh {
    fn as_it_is(preset: &Preset) -> Self {
        let copy = Preset::parse(&preset.encode());
        copy.map_or(Self::Unknown, |copy| Self::Seen(Box::new(copy)))
    }
}

/// How much is known of the snapshot that plays.
#[derive(Default, PartialEq, Eq)]
enum Snapshot {
    #[default]
    Known,
    /// Another one was chosen, and the pedal did not say yet that it is done.
    Chosen,
    /// It plays, but how it is without changes was not seen yet.
    New,
}

/// How many looks after the app had a preset loaded it is done, even if the pedal did not say so: that can get lost
/// while the connection waits for the preset.
const LOOKS_FOR_LOADING: u8 = 2;

/// How many looks in a row have to find nothing different after what the pedal announced, and after a
/// change by the app. The pedal can describe the old value for a moment after that one.
const LOOKS: u8 = 2;
const LOOKS_AFTER_OURS: u8 = 3;

/// How many times the pedal is asked for the stored copy, if it does not give it.
const MOST_UNANSWERED: u8 = 3;

/// The stored copy of what is playing. It is only read if there is a reason.
#[derive(Default)]
enum Stored {
    #[default]
    Unread,
    Read(Option<Heard>),
}

/// What a preset has, and the snapshot it plays. The pedal may only take a change into the list of
/// snapshots when it leaves one, so two presets are the same only if both are.
type Heard = (Value, usize);

fn heard(preset: &Preset) -> Heard {
    (contents(preset), active_snapshot(preset))
}

impl Edits {
    /// Whether there are unsaved changes.
    pub fn edited(&self) -> bool {
        self.edited
    }

    /// Whether this is known to be something else than what is saved.
    pub fn is_unsaved(&self, preset: &Preset) -> bool {
        let clean = self.clean.as_ref();
        clean.map_or(self.by_app || self.was_unseen || self.suspected, |clean| {
            *clean != heard(preset)
        })
    }

    /// Start on a preset that is already loaded, given its stored copy.
    pub fn start(&mut self, loaded: &Preset, stored: Option<&Preset>) {
        let edited = stored.is_none_or(|stored| differs(loaded, stored));
        let now = heard(loaded);
        *self = Self {
            edited,
            by_app: edited,
            clean: (!edited).then(|| now.clone()),
            last: Some(now),
            stored: Stored::Read(stored.map(heard)),
            ..Self::default()
        };
    }

    /// The app had a preset loaded, or the same one again. What the pedal announces from
    /// here until it says that it is done is not an edit.
    pub fn loaded(&mut self) {
        self.forget();
        self.fresh = Fresh::Awaited;
        self.switching = true;
        self.explained = true;
        self.loading = Some(0);
    }

    /// The app had a preset loaded, and read it once the pedal was done. What is different from now on is an edit, also
    /// if its announcement is lost while the app goes on writing.
    pub fn loaded_as(&mut self, preset: &Preset) {
        self.forget();
        self.switching = false;
        self.explained = false;
        self.loading = None;
        let now = heard(preset);
        self.clean = Some(now.clone());
        self.last = Some(now);
        self.fresh = Fresh::as_it_is(preset);
    }

    /// The app saved the preset.
    pub fn saved(&mut self) {
        self.forget();
        self.explained = true;
    }

    /// The app changed something.
    pub fn made(&mut self) {
        self.edited = true;
        self.by_app = true;
        self.alike = 0;
    }

    /// The app played a version that is known to be unsaved, though it may differ in another snapshot only. That
    /// cannot always be seen in `start`, so it is not taken for a clean one.
    pub fn unsaved(&mut self) {
        self.made();
        self.clean = None;
        self.stored = Stored::Unread;
    }

    /// The app chose another snapshot. The pedal says so too, but only a moment later.
    pub fn chose_snapshot(&mut self) {
        self.snapshot = Snapshot::Chosen;
    }

    /// Whether another snapshot is still on its way.
    pub fn awaits_snapshot(&self) -> bool {
        self.snapshot == Snapshot::Chosen
    }

    /// Whether it has to be seen how the snapshot is without changes, before the first one. Afterwards nobody could
    /// tell anymore, as the stored copy may play another one.
    pub fn is_new_snapshot(&self) -> bool {
        !self.edited && self.snapshot != Snapshot::Known
    }

    /// There is nothing unsaved, and what it was compared with is out of date.
    fn forget(&mut self) {
        self.edited = false;
        self.by_app = false;
        self.clean = None;
        self.stored = Stored::Unread;
        self.alike = 0;
        self.snapshot = Snapshot::Known;
        self.fresh = Fresh::Unknown;
        self.suspected = false;
        self.unanswered = 0;
        self.unseen = false;
        self.was_unseen = false;
    }

    /// Take in one of the pedal's announcements.
    pub fn hear(&mut self, event: i64) {
        match event {
            LOADING => {
                self.forget();
                self.fresh = Fresh::Awaited;
                self.switching = true;
            }
            SNAPSHOT_CHANGING => {
                self.switching = true;
                self.snapshot = Snapshot::Chosen;
            }
            LOADED | SNAPSHOT_CHANGED => {
                if event == SNAPSHOT_CHANGED {
                    self.snapshot = Snapshot::New;
                }
                self.switching = false;
                self.explained = true;
                self.loading = None;
            }
            SAVED => {
                self.forget();
                self.explained = true;
            }
            KNOB | BLOCK if !self.switching => {
                self.edited = true;
                self.alike = 0;
            }
            KNOB | BLOCK if matches!(self.fresh, Fresh::Awaited) => self.suspected = true,
            _ => {}
        }
    }

    /// The preset as it is now. Catches edits that were announced in a way
    /// nobody has recorded yet. True if it was edited since the last look.
    pub fn look(&mut self, loaded: &Preset, another_preset: bool) -> bool {
        let now = heard(loaded);
        self.was_unseen = self.unseen;
        self.loading = self.loading.map(|looks| looks + 1);
        if self.loading == Some(LOOKS_FOR_LOADING) {
            self.loading = None;
            self.switching = false;
        }
        // Another snapshot plays, whether that was announced or not.
        self.explained |= self.last.as_ref().is_some_and(|last| last.1 != now.1);
        let mut changed = false;
        if another_preset {
            // Its announcement may still be on the way. What came since the app had it loaded is about this one.
            let suspected = self.suspected;
            self.forget();
            self.suspected = suspected;
            self.fresh = Fresh::Awaited;
        } else if !self.explained && !self.switching {
            changed = self.last.as_ref().is_some_and(|last| last.0 != now.0);
            self.edited |= changed;
        }
        // Somebody may have turned a knob in the same moment, and its announcement is on the way.
        let is_certain = !self.explained && !self.switching && !another_preset;
        self.explained = false;
        if !self.edited {
            self.clean = is_certain.then(|| now.clone());
        }
        self.unseen = self.edited && self.clean.is_none();
        if matches!(self.fresh, Fresh::Awaited) {
            if self.edited || self.suspected {
                self.fresh = Fresh::Unknown;
            } else if is_certain {
                self.fresh = Fresh::as_it_is(loaded);
            }
        }
        if is_certain {
            self.snapshot = Snapshot::Known;
        }
        self.last = Some(now);
        changed
    }

    /// Whether snapshots that do not play now have changes that are not saved. Nobody may know of those, if they were
    /// made before the server started. What is different only because the pedal loaded it does not count.
    pub fn is_unsaved_elsewhere(&self, loaded: &Preset, stored: &Preset) -> bool {
        let fresh = match &self.fresh {
            Fresh::Seen(fresh) => Some(fresh),
            _ => None,
        };
        let since = fresh.map(|fresh| elsewhere(loaded, fresh));
        let is_by_loading = |found: &Difference| {
            let (Some(fresh), Some(since)) = (fresh, &since) else {
                return false;
            };
            // The one that played then keeps its knobs in the blocks, where they are not compared.
            let details = fresh.snapshot_details();
            let can_tell = details.get(found.snapshot).is_some_and(|s| s.valid)
                && !(found.has_more && found.snapshot == active_snapshot(fresh));
            can_tell && since.iter().all(|other| other.snapshot != found.snapshot)
        };
        !elsewhere(loaded, stored).iter().all(is_by_loading)
    }

    /// Whether the stored copy has to tell if somebody changed something while the preset was being loaded.
    pub fn wants_check(&self) -> bool {
        self.suspected
            && self.unanswered < MOST_UNANSWERED
            && self.loading.is_none()
            && !self.switching
            && self.clean.is_some()
    }

    /// The pedal did not give the stored copy, or one that makes no sense. True if it should be asked again.
    pub fn not_checked(&mut self) -> bool {
        self.unanswered += 1;
        self.unanswered < MOST_UNANSWERED
    }

    /// Compare what was loaded with the stored copy. An empty slot has none, and nothing to lose. Snapshots that do not
    /// play are left out, as the pedal rewrites those of older firmware while it loads them.
    pub fn check(&mut self, loaded: &Preset, stored: Option<&Preset>) {
        self.suspected = false;
        let Some(stored) = stored else {
            return;
        };
        if differs(loaded, stored) {
            self.edited = true;
            self.clean = None;
            self.unseen = true;
            self.stored = Stored::Read(Some(heard(stored)));
        }
    }

    /// Whether to look into the stored copy: there was an edit, but nothing may be different by now.
    pub fn wants_stored(&self) -> bool {
        self.edited && matches!(self.stored, Stored::Unread) && self.last != self.clean
    }

    /// The stored copy, if there is one that can be read.
    pub fn take_stored(&mut self, stored: Option<&Preset>) {
        self.stored = Stored::Read(stored.map(heard));
    }

    /// There is nothing unsaved after all, if nothing is different: a knob may have been turned back, or the pedal
    /// spoke of a block while it was still loading. True if that needs another look, or if it takes one to know how
    /// the preset is without changes.
    pub fn doubt(&mut self) -> bool {
        if self.loading.is_some() || (!self.edited && !self.switching && self.clean.is_none()) {
            return true;
        }
        if !self.edited || self.switching {
            return false;
        }
        let is_like = |other: &Option<Heard>| other.is_some() && *other == self.last;
        let is_stored = matches!(&self.stored, Stored::Read(stored) if is_like(stored));
        if !is_like(&self.clean) && !is_stored {
            self.alike = 0;
            return false;
        }
        self.alike += 1;
        let needed = if self.by_app { LOOKS_AFTER_OURS } else { LOOKS };
        if self.alike < needed {
            return true;
        }
        self.edited = false;
        self.by_app = false;
        self.alike = 0;
        self.clean.clone_from(&self.last);
        false
    }
}

/// Whether two presets sound the same and play the same snapshot.
pub fn is_same(one: &Preset, other: &Preset) -> bool {
    heard(one) == heard(other)
}

/// A preset without the parts that change just by using it: which block is
/// highlighted, and which snapshot is chosen.
fn contents(preset: &Preset) -> Value {
    const HIGHLIGHTED: Key = Key::Int(6);
    const SNAPSHOTS: Key = Key::Int(10);
    const CHOSEN: Key = Key::Int(6);
    let without = |value: &Value, key: Key| match value {
        Value::Map(entries) => {
            Value::Map(entries.iter().filter(|(k, _)| *k != key).cloned().collect())
        }
        other => other.clone(),
    };
    match without(&preset.tone, HIGHLIGHTED) {
        Value::Map(entries) => Value::Map(
            entries
                .into_iter()
                .map(|(key, value)| {
                    let value = if key == SNAPSHOTS {
                        without(&value, CHOSEN)
                    } else {
                        value
                    };
                    (key, value)
                })
                .collect(),
        ),
        other => other,
    }
}

/// Whether an announcement means another preset is taking over.
pub fn is_load(event: i64) -> bool {
    matches!(event, LOADING | LOADED)
}

/// Which snapshot a preset has chosen.
pub fn active_snapshot(preset: &Preset) -> usize {
    const SECTION: i64 = 10;
    const ACTIVE: i64 = 6;
    preset
        .tone
        .get(SECTION)
        .and_then(|section| section.get(ACTIVE))
        .and_then(Value::as_i64)
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(0)
}

/// Which slots a snapshot switches on when it is played after the one that the preset has chosen. `None` if that
/// is the same one, or if it holds nothing yet.
///
/// A real XL was seen to leave everything as it is when a snapshot plays for the first time. That such a one is
/// marked as holding nothing is only known from sample presets. In those, its blocks all look on.
pub fn recalled(preset: &Preset, snapshot: usize) -> Option<Vec<Option<bool>>> {
    let details = preset.snapshot_details().into_iter().nth(snapshot)?;
    (details.valid && snapshot != active_snapshot(preset)).then_some(details.enabled)
}

/// What is different in one snapshot.
#[derive(Debug, PartialEq, Eq)]
pub struct Difference {
    pub snapshot: usize,
    /// The places of the blocks that are switched otherwise, and whether they are on now.
    pub switched: Vec<(usize, bool)>,
    /// Something else is different too, such as a knob that the snapshot moves.
    pub has_more: bool,
}

/// What is different in the snapshots that do not play now. Only blocks that both have in the same place can be
/// compared, by their place. What a snapshot holds that never played yet is not known.
pub fn elsewhere(loaded: &Preset, stored: &Preset) -> Vec<Difference> {
    let playing = active_snapshot(loaded);
    let saved_in = active_snapshot(stored);
    let models = |preset: &Preset| -> Vec<_> {
        let slots = preset.slots.iter();
        slots.map(|slot| (slot.model, slot.paired)).collect()
    };
    let (now_there, then_there) = (models(loaded), models(stored));
    let details = loaded.snapshot_details().into_iter();
    let pairs = details.zip(stored.snapshot_details()).enumerate();
    let others = pairs.filter(|(index, (now, then))| *index != playing && now.valid && then.valid);
    let differences = others.map(|(index, (now, then))| {
        let switched = now.enabled.iter().enumerate().filter_map(|(slot, on)| {
            // The one that played when it was saved may only have them in the blocks themselves.
            let was = if index == saved_in {
                stored.slots.get(slot).map(|slot| slot.enabled)
            } else {
                then.enabled.get(slot).copied().flatten()
            };
            let place = now_there.get(slot)?;
            let is_block = place.0.is_some() && then_there.get(slot) == Some(place);
            (is_block && was.is_some() && *on != was).then_some((slot, (*on)?))
        });
        let has_more = index != saved_in
            && now_there == then_there
            && has_other_settings(loaded, stored, index);
        Difference {
            snapshot: index,
            switched: switched.collect(),
            has_more,
        }
    });
    differences
        .filter(|found| !found.switched.is_empty() || found.has_more)
        .collect()
}

/// Whether a snapshot holds something else besides its name, its switches and whether it ever played: the knobs
/// that it moves, what it sends, its tempo and its color. Only what both have is compared, as older firmware saved
/// less.
fn has_other_settings(loaded: &Preset, stored: &Preset, snapshot: usize) -> bool {
    const PLAYED: Key = Key::Int(0);
    const SWITCHES: Key = Key::Int(3);
    const NAME: Key = Key::Int(4);
    const IS_NAMED: Key = Key::Int(14);
    let entries = |preset: &Preset| match preset.copy_snapshot(snapshot) {
        Some(Value::Map(entries)) => entries,
        _ => vec![],
    };
    let then = entries(stored);
    entries(loaded).iter().any(|(key, value)| {
        ![PLAYED, SWITCHES, NAME, IS_NAMED].contains(key)
            && then.iter().any(|(other, was)| other == key && was != value)
    })
}

/// Whether a loaded preset sounds different from its stored copy.
///
/// Only what is heard, what is assigned and the names of snapshots are compared, because
/// the pedal rewrites the rest of a preset that was saved by older firmware. Knobs that a
/// snapshot moves count as edits here: better one warning too many than lost work.
pub fn differs(loaded: &Preset, stored: &Preset) -> bool {
    let recalled = recalled(stored, active_snapshot(loaded));
    loaded.tempo() != stored.tempo()
        || assignments_of(loaded) != assignments_of(stored)
        || footswitches_of(loaded) != footswitches_of(stored)
        || loaded.snapshots() != stored.snapshots()
        || loaded.slots.len() != stored.slots.len()
        || loaded
            .slots
            .iter()
            .zip(&stored.slots)
            .enumerate()
            .any(|(index, (now, then))| {
                let on = recalled
                    .as_ref()
                    .and_then(|s| s.get(index).copied().flatten())
                    .unwrap_or(then.enabled);
                (now.model, now.paired) != (then.model, then.paired)
                    || now.values != then.values
                    || now.paired_values != then.paired_values
                    || (now.model.is_some() && now.enabled != on)
            })
}

/// Whether a snapshot that does not play now still has changes that it had `before`. One that was loaded anew
/// meanwhile, such as by a pedal that was off, has other ones or none.
pub fn is_still_unsaved(loaded: &Preset, before: &Preset, stored: &Preset) -> bool {
    let since = elsewhere(loaded, before);
    let differences = elsewhere(loaded, stored);
    differences
        .iter()
        .any(|found| since.iter().all(|other| other.snapshot != found.snapshot))
}

/// Whether all of a preset came out as `wanted`, also in the snapshots that do not play. What the pedal rewrites by
/// itself does not count.
pub fn has_all(stored: &Preset, wanted: &Preset) -> bool {
    !differs(wanted, stored) && elsewhere(wanted, stored).is_empty()
}

/// Which setting an announcement is about.
const SETTING: i64 = 118;

/// Whether an announcement means the preset should be read again: everything
/// except finished requests, a block being highlighted, a steady tick with
/// nothing in it, and where the volume knob stands, which no preset has.
pub fn matters(event: i64, args: &Value) -> bool {
    match event {
        20 | 21 | 39 => false,
        22 => match args.get(rpc::key::EVENT_ARGS) {
            None | Some(Value::Nil) => false,
            Some(about) => about.get(SETTING).and_then(Value::as_i64) != Some(VOLUME_KNOB),
        },
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hx_proto::msgmap;

    fn after(events: &[i64]) -> bool {
        let mut edits = Edits::default();
        for &event in events {
            edits.hear(event);
        }
        edits.edited()
    }

    /// A knob that is back where it was is no change, once that was seen twice.
    #[test]
    fn what_makes_no_difference_is_no_edit() {
        let read = || Preset::parse(include_bytes!("../tests/fixtures/full-rig.hxpreset")).unwrap();
        let (preset, mut other) = (read(), read());
        other.set_tempo(77.0);
        let mut edits = Edits::default();
        edits.start(&preset, Some(&preset));
        edits.hear(KNOB);
        edits.look(&other, false);
        assert!(!edits.doubt() && edits.edited(), "it differs");
        edits.look(&preset, false);
        assert!(edits.doubt() && edits.edited(), "it may be out of date");
        edits.look(&preset, false);
        assert!(!edits.doubt() && !edits.edited());
    }

    /// So is what the app changed and changed back. The pedal may still describe the old value, so it takes
    /// one look more.
    #[test]
    fn what_the_app_changed_back_is_no_edit() {
        let read = || Preset::parse(include_bytes!("../tests/fixtures/full-rig.hxpreset")).unwrap();
        let (preset, mut other) = (read(), read());
        other.set_tempo(77.0);
        let mut edits = Edits::default();
        edits.start(&preset, Some(&preset));
        let look = |edits: &mut Edits, preset: &Preset| {
            edits.look(preset, false);
            (edits.doubt(), edits.edited())
        };
        edits.made();
        assert_eq!(look(&mut edits, &preset), (true, true), "it may be late");
        assert_eq!(look(&mut edits, &preset), (true, true));
        assert_eq!(look(&mut edits, &other), (false, true), "it was");
        assert_eq!(look(&mut edits, &preset), (true, true), "counted anew");
        assert_eq!(look(&mut edits, &preset), (true, true));
        edits.made();
        assert_eq!(look(&mut edits, &preset), (true, true), "another change");
        assert_eq!(look(&mut edits, &preset), (true, true));
        assert_eq!(look(&mut edits, &preset), (false, false));
        // Without knowing how it was before, its stored copy says it.
        edits.saved();
        edits.made();
        edits.look(&preset, false);
        assert!(edits.wants_stored());
        edits.take_stored(Some(&other));
        assert!(!edits.doubt() && edits.edited());
    }

    #[test]
    fn what_differs_in_other_snapshots_is_found() {
        let read = || Preset::parse(include_bytes!("../tests/fixtures/full-rig.hxpreset")).unwrap();
        let with = |on, knob: f32| {
            let mut preset = read();
            let Some(Value::Map(section)) = preset.tone.get_mut(10) else {
                panic!("it has snapshots");
            };
            for (key, value) in section {
                if let (Key::Int(10), Value::Array(all)) = (key, value) {
                    let Some(Value::Array(switches)) = all[1].at_mut(&[3]) else {
                        panic!("it switches blocks");
                    };
                    for switch in switches {
                        *switch = Value::Array(vec![Value::Nil, Value::Bool(on)]);
                    }
                    // It has played. Its tempo stands for anything else that it keeps.
                    *all[1].at_mut(&[0]).unwrap() = Value::Bool(true);
                    *all[1].at_mut(&[5]).unwrap() = Value::F32(knob * 200.0);
                }
            }
            preset
        };
        let saved = with(true, 0.5);
        assert_eq!(elsewhere(&saved, &saved), []);
        assert_eq!(elsewhere(&read(), &saved), [], "it never played there");
        let knob = Difference {
            snapshot: 1,
            switched: vec![],
            has_more: true,
        };
        assert_eq!(elsewhere(&with(true, 0.6), &saved), [knob]);
        let found = elsewhere(&with(false, 0.5), &saved);
        let blocks = read().slots.iter().filter(|s| s.model.is_some()).count();
        assert_eq!(
            (found.len(), found[0].snapshot, found[0].has_more),
            (1, 1, false)
        );
        assert_eq!(found[0].switched.len(), blocks, "empty places do not count");
        assert!(found[0].switched.iter().all(|(_, on)| !on));

        // The pedal wrote it in another way as it loaded it, which is no change.
        let (loaded, later) = (with(true, 0.6), with(true, 0.7));
        let mut edits = Edits::default();
        edits.start(&loaded, Some(&saved));
        assert!(edits.is_unsaved_elsewhere(&loaded, &saved), "nobody saw it");
        let load = |edits: &mut Edits| {
            edits.hear(LOADING);
            edits.hear(LOADED);
            edits.look(&loaded, false);
        };
        load(&mut edits);
        assert!(
            edits.is_unsaved_elsewhere(&loaded, &saved),
            "not certain yet"
        );
        edits.look(&loaded, false);
        assert!(!edits.is_unsaved_elsewhere(&loaded, &saved));
        // What somebody changed since is one, also after another look.
        assert!(edits.is_unsaved_elsewhere(&later, &saved));
        edits.look(&later, false);
        assert!(edits.is_unsaved_elsewhere(&later, &saved));
        // Once it is saved, the stored copy is what counts.
        edits.hear(SAVED);
        assert!(edits.is_unsaved_elsewhere(&loaded, &later));
        // A change before anybody saw it could be part of what was seen.
        load(&mut edits);
        edits.hear(KNOB);
        edits.look(&later, false);
        assert!(edits.is_unsaved_elsewhere(&later, &saved));
    }

    /// A knob is turned right after a load. What is read then already has it, and only after that
    /// comes its announcement.
    #[test]
    fn a_change_in_the_moment_of_loading_stays() {
        let read = || Preset::parse(include_bytes!("../tests/fixtures/full-rig.hxpreset")).unwrap();
        let (stored, mut turned) = (read(), read());
        turned.set_tempo(77.0);
        for reason in [LOADED, SAVED, SNAPSHOT_CHANGED] {
            let mut edits = Edits::default();
            edits.start(&stored, Some(&stored));
            edits.hear(reason);
            edits.look(&turned, false);
            edits.hear(KNOB);
            edits.look(&turned, false);
            edits.take_stored(Some(&stored));
            assert!(!edits.doubt() && edits.edited(), "after {reason}");
            edits.look(&turned, false);
            assert!(!edits.doubt() && edits.edited(), "after {reason}");
        }
    }

    /// The orders a real XL sent these in.
    #[test]
    fn the_pedals_announcements_are_understood() {
        assert!(after(&[30, 30, 30]), "a knob");
        assert!(after(&[49, 49, 39]), "a model");
        assert!(
            !after(&[42, 23, 49, 46]),
            "a snapshot that switches a block"
        );
        assert!(after(&[30, 42, 23, 49, 46]), "an edit, then a snapshot");
        assert!(!after(&[30, 5, 6]), "saved");
        assert!(after(&[30, 5, 6, 30]), "saved, then edited again");
        assert!(!after(&[30, 8, 22, 22, 39, 22, 4]), "another preset");
        assert!(after(&[8, 22, 22, 39, 22, 4, 49]), "a block, after loading");
    }

    /// A slot that was just emptied, loaded by the app: nothing said that it began.
    #[test]
    fn what_is_announced_while_the_app_loads_is_no_edit() {
        let mut edits = Edits::default();
        edits.loaded();
        for event in [23, 25, 39, 27, 49, 22, 39, 4] {
            edits.hear(event);
        }
        assert!(!edits.edited());
        edits.hear(49);
        assert!(edits.edited(), "a block, after loading");
    }

    #[test]
    fn only_real_changes_are_read_again() {
        let change = |args| msgmap! { 82 => Value::Int(0), rpc::key::EVENT_ARGS => args };
        let tempo = msgmap! { 118 => Value::Int(16), 119 => Value::F32(90.0) };
        assert!(matters(22, &change(tempo)));
        // As a real one said it again and again, with nobody near it.
        let volume = msgmap! { 118 => Value::Int(157), 119 => Value::F32(0.66005) };
        assert!(!matters(22, &change(volume)), "the volume knob");
        assert!(!matters(22, &change(Value::Nil)), "the steady tick");
        assert!(!matters(20, &Value::Nil));
        assert!(matters(30, &change(Value::Nil)), "a knob");
        assert!(matters(49, &change(Value::Nil)), "a block switch");
        assert!(matters(42, &Value::Nil), "a snapshot");
        assert!(matters(999, &Value::Nil), "anything never seen before");
    }
}
