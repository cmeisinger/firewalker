//! Writing down changes that are not saved, and offering them again after the pedal was off.

use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Local;
use hx_proto::Preset;
use hx_usb::Error;

use super::Pedal;
use super::following::explain;
use super::link::Link;
use crate::device::{Device, NOTHING_LEFT, Result, UnsavedChanges};
use crate::edits::is_same;
use crate::log;
use crate::unsaved::{Bytes, Unsaved, Written};

/// How long to wait before writing changes down, as more often come right after.
const SOON: Duration = Duration::from_secs(2);
/// How long to wait before trying to write once more after it failed.
const LATER: Duration = Duration::from_secs(10);

const OTHERS_FIRST: &str =
    "The preset that is playing has unsaved changes. Save those first, or load it again.";
const NO_LONGER: &str =
    "That preset is not as it was any more. You find the changes among its earlier versions.";

const NO_ROOM: &str = "They could not be put away. Look whether the server's disk is full.";

/// What is written down, and when to do so again.
#[derive(Default)]
pub(super) struct Notebook {
    /// What the file has, or should have if it could not be written.
    written: Written,
    unwritten: bool,
    /// The changes under `now` are from before the pedal was off, as there was no way to put away
    /// the ones before them.
    is_left_over: bool,
    /// What was playing when this last looked.
    seen: Option<Arc<Preset>>,
    due: Option<Instant>,
}

impl Pedal {
    /// Keep the file as this says.
    fn write_down(&mut self, written: Written) {
        let outcome = written.write(&self.library.unsaved());
        self.notebook.unwritten = outcome.is_err();
        self.notebook.written = written;
        if let Err(error) = outcome {
            self.notebook.due = Some(Instant::now() + LATER);
            log::error(format_args!(
                "Unsaved changes could not be written down: {error}"
            ));
        }
    }

    /// The pedal is gone, and what it had may be too. Changes that were about to be written down
    /// are kept now.
    pub(super) fn keep_what_was_lost(&mut self) {
        let is_due = self.notebook.due.take().is_some();
        self.notebook.seen = None;
        self.state.unsaved = None;
        let Some(playing) = self.unsaved_sound().filter(|_| is_due) else {
            return;
        };
        let index = self.state.preset;
        // Nobody can say any more what the slot has, but it was the same a moment ago.
        let before = self.notebook.written.now.as_ref();
        let before = before.filter(|now| !self.notebook.is_left_over && now.index == index);
        if let Some(before) = before {
            let stored = before.stored.clone();
            self.note(&playing, stored);
        } else {
            self.put_away(&self.unsaved_now(&playing, None));
        }
    }

    /// See what is written down now that the pedal is here, and what of that it still has. Not
    /// earlier, as another server may have written it meanwhile.
    pub(super) fn open_notebook(&mut self) {
        if self.state.read_only {
            return;
        }
        if !self.notebook.unwritten {
            match Written::read(&self.library.unsaved()) {
                Ok(written) => self.notebook.written = written,
                Err(error) => log::error(format_args!(
                    "Unsaved changes could not be read again: {error}"
                )),
            }
        }
        self.notebook.is_left_over = false;
        let Some(now) = self.notebook.written.now.clone() else {
            return;
        };
        // The pedal was never off, so it still has them itself.
        if self.is_playing(&now) {
            return;
        }
        self.shelve();
        let mut written = self.notebook.written.clone();
        if written.earlier.is_none() {
            written.earlier = written.now.take();
            self.write_down(written);
        } else {
            self.notebook.is_left_over = true;
        }
    }

    /// What is playing, if it is not saved. While comparing, that is the version kept aside.
    fn unsaved_sound(&self) -> Option<Arc<Preset>> {
        let playing = self.aside.as_ref().or(self.loaded.as_ref());
        let playing = playing.filter(|_| self.state.edited || self.aside.is_some());
        playing.cloned()
    }

    /// Whether these changes are the ones that are playing.
    fn is_playing(&self, changes: &Unsaved) -> bool {
        changes.device == self.state.device
            && changes.index == self.state.preset
            && self
                .unsaved_sound()
                .zip(Preset::parse(&changes.changed.0))
                .is_some_and(|(playing, changed)| is_same(&changed, &playing))
    }

    /// What is playing now, as something to write down.
    fn unsaved_now(&self, playing: &Preset, stored: Option<Bytes>) -> Unsaved {
        let index = self.state.preset;
        Unsaved {
            device: self.state.device.clone(),
            index,
            name: self.names.get(index).cloned().unwrap_or_default(),
            taken: Local::now().timestamp(),
            changed: Bytes(playing.encode()),
            stored,
        }
    }

    /// Write down what is playing, if that is not known yet.
    fn note(&mut self, playing: &Preset, stored: Option<Bytes>) {
        let new = self.unsaved_now(playing, stored);
        let is_known = self.notebook.written.now.as_ref().is_some_and(|old| {
            (&old.name, &old.stored) == (&new.name, &new.stored) && self.is_playing(old)
        });
        if is_known && !self.notebook.unwritten {
            return;
        }
        if !self.make_room() {
            self.notebook.due = Some(Instant::now() + LATER);
            return;
        }
        // Those from before stay beside them, for when these are saved or let go of.
        let mut written = self.notebook.written.clone();
        written.now = Some(new);
        self.write_down(written);
    }

    /// Before others are written down, put away changes that were left over. False if that failed.
    fn make_room(&mut self) -> bool {
        if self.notebook.is_left_over
            && let Some(now) = self.notebook.written.now.clone()
        {
            if !self.put_away(&now) {
                return false;
            }
            self.notebook.written.now = None;
        }
        self.notebook.is_left_over = false;
        true
    }

    /// Put changes with the earlier versions of their preset. False if that failed.
    fn put_away(&mut self, changes: &Unsaved) -> bool {
        let is_kept = self.add_to_versions(changes);
        if is_kept {
            self.backups().version += 1;
        }
        is_kept
    }

    /// The same, without telling the app that something new is there.
    fn add_to_versions(&self, changes: &Unsaved) -> bool {
        let Unsaved { index, name, .. } = changes;
        let kept = self
            .library
            .keep_unsaved(*index, name, &changes.changed.0, changes.taken);
        if let Err(problem) = &kept {
            log::error(format_args!("Unsaved changes were not put away: {problem}"));
        }
        kept.is_ok()
    }

    /// Somebody lets go of what is not saved, but may want it back later. If it cannot be kept, they
    /// still get what they asked for: `dropped` then stays as it is, which tells the app.
    pub(super) fn keep_what_is_dropped(&mut self) {
        let index = self.state.preset;
        let playing = self.aside.clone().or_else(|| {
            // A knob may have been turned since this last looked.
            let playing = self.ask(|link| {
                let playing = link.loaded_preset()?;
                Ok((link.info()?.preset == index).then(|| Arc::new(playing)))
            });
            playing.ok().flatten().or_else(|| self.loaded.clone())
        });
        let Some(playing) = playing else {
            return;
        };
        // An earlier version that somebody only listened to is there already, unless it is one too many by now.
        let version = self.version_like(&playing);
        let is_there = version.is_some_and(|id| !self.library.is_going(&id));
        if is_there || self.add_to_versions(&self.unsaved_now(&playing, None)) {
            self.backups().dropped += 1;
        }
    }

    /// Offer the changes from before, if their slot still has what they were made to. Otherwise
    /// they go with its earlier versions.
    pub(super) fn offer_unsaved(&mut self, link: &mut Link) -> hx_usb::Result<()> {
        let earlier = self.notebook.written.earlier.as_ref();
        let earlier = earlier.filter(|e| !self.state.read_only && e.device == self.state.device);
        if let Some(index) = earlier.map(|earlier| earlier.index) {
            match link.stored_bytes(index) {
                Ok(stored) => self.offer_if_it_fits(stored),
                // It would rather not now. They stay written down.
                Err(Error::Device(_)) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    /// The same, given what the slot has.
    fn offer_if_it_fits(&mut self, stored: Option<Vec<u8>>) {
        let Some(earlier) = &self.notebook.written.earlier else {
            return;
        };
        let is_named = self.names.get(earlier.index) == Some(&earlier.name);
        if is_named && stored.map(Bytes) == earlier.stored {
            self.state.unsaved = Some(UnsavedChanges {
                index: earlier.index,
                name: earlier.name.clone(),
                taken: earlier.taken,
            });
        } else {
            self.shelve();
        }
    }

    /// Put the changes from before with the earlier versions of their preset. They stay where they
    /// are if that fails.
    fn shelve(&mut self) {
        let Some(earlier) = self.notebook.written.earlier.clone() else {
            return;
        };
        if !self.put_away(&earlier) {
            return;
        }
        let mut written = self.notebook.written.clone();
        written.earlier = None;
        self.write_down(written);
        self.state.unsaved = None;
    }

    /// Do not wait until nothing more changes: from now on only this program has what is unsaved.
    pub(super) fn write_down_at_once(&mut self) {
        self.notebook.due = Some(Instant::now());
    }

    /// Write down what is not saved, once nothing more has changed for a moment. What was saved or
    /// let go of is not kept.
    pub(super) fn keep_unsaved(&mut self, link: &mut Link) -> hx_usb::Result<()> {
        if self.state.read_only || self.stale {
            return Ok(());
        }
        let Some(playing) = self.unsaved_sound() else {
            self.notebook.due = None;
            self.notebook.seen = None;
            if self.notebook.written.now.is_some() && !self.notebook.is_left_over {
                let mut written = self.notebook.written.clone();
                written.now = None;
                self.write_down(written);
            }
            return Ok(());
        };
        let seen = self.notebook.seen.as_ref();
        if !seen.is_some_and(|seen| Arc::ptr_eq(seen, &playing)) {
            self.notebook.seen = Some(playing.clone());
            self.notebook.due.get_or_insert(Instant::now() + SOON);
        }
        if self.notebook.due.is_none_or(|due| Instant::now() < due) {
            return Ok(());
        }
        let stored = match link.stored_bytes(self.state.preset) {
            // It would rather not now.
            Err(Error::Device(_)) => {
                self.notebook.due = Some(Instant::now() + SOON);
                return Ok(());
            }
            other => other?,
        };
        self.notebook.due = None;
        self.note(&playing, stored.map(Bytes));
        Ok(())
    }

    /// Play the changes from before. If another preset is playing, theirs is loaded first. Undoing
    /// goes back to that one as it is stored.
    pub(super) fn play_unsaved(&mut self) -> Result<()> {
        let earlier = self.notebook.written.earlier.clone();
        let earlier = earlier.filter(|_| self.state.unsaved.is_some());
        let earlier = earlier.ok_or(NOTHING_LEFT)?;
        if self.state.edited || self.aside.is_some() {
            return Err(OTHERS_FIRST.into());
        }
        self.check_free()?;
        let index = earlier.index;
        let stored = self.ask(|link| link.stored_bytes(index))?;
        // Somebody may have changed something on the pedal in the same moment.
        self.hear_edits()?;
        if self.state.edited {
            return Err(OTHERS_FIRST.into());
        }
        self.offer_if_it_fits(stored);
        if self.state.unsaved.is_none() {
            return Err(NO_LONGER.into());
        }
        if !self.make_room() {
            return Err(NO_ROOM.into());
        }
        if self.state.preset != index {
            self.select_preset(index)?;
            self.settle();
        }
        let changed = Preset::parse(&earlier.changed.0).ok_or("Those changes are damaged.")?;
        let was = self.play_instead(index, &changed)?;
        self.history.begin(Some(was));
        self.history.end(true);
        // Only now, so that nothing is lost if it did not work.
        let mut written = self.notebook.written.clone();
        written.now = written.earlier.take();
        self.write_down(written);
        self.state.unsaved = None;
        Ok(())
    }

    /// Listen to what the pedal announced since it was last asked.
    pub(super) fn hear_what_is_new(&mut self) -> Result<()> {
        let mut link = self.link.take().ok_or("The pedal is not connected.")?;
        let heard = self.catch_up(&mut link);
        self.link = Some(link);
        heard.map_err(|error| explain(&error))
    }

    /// Leave the preset as it is. The changes go with its earlier versions.
    pub(super) fn leave_unsaved(&mut self) -> Result<()> {
        if self.state.unsaved.is_none() {
            return Err(NOTHING_LEFT.into());
        }
        self.shelve();
        if self.state.unsaved.is_some() {
            return Err(NO_ROOM.into());
        }
        Ok(())
    }
}
