//! Taking changes back, making them again, and comparing them with what is saved. All of it
//! by playing the whole preset as it was.

use std::sync::Arc;
use std::time::Instant;

use chrono::Local;
use hx_proto::Preset;

use super::assigning::{footswitches_of, in_words};
use super::changes::{self, CHANGING};
use super::layout::{blocks_of, fork_of};
use super::link::Link;
use super::values::Knob;
use super::{LOADS_AGAIN, Pedal, RESTORING, Result};
use crate::assignments::Assignment;
use crate::device::{Block, Compared, Elsewhere, NOT_EDITED, NOTHING_SAVED, Saved, with_cab};
use crate::edits::{active_snapshot, elsewhere, is_same, recalled};
use crate::undo::{NOTHING_THERE, Turning, Way};

/// The preset as it was at one time.
#[derive(Clone)]
pub(super) struct Kept {
    pub(super) preset: Arc<Preset>,
    /// It is not what is stored. This cannot always be seen again later: a change in another
    /// snapshot looks like something that the pedal wrote in its own way.
    pub(super) unsaved: bool,
}

/// One of several tries.
pub(super) struct Try {
    preset: Arc<Preset>,
    /// It is among the earlier versions too. One that was saved is not.
    is_version: bool,
}

impl Kept {
    /// Changes that were set aside.
    fn unsaved(preset: Arc<Preset>) -> Self {
        Self {
            preset,
            unsaved: true,
        }
    }
}

impl Pedal {
    /// Keep the preset as it is now, unless more of the last change is coming.
    pub(super) fn keep_for_undo(&mut self, turning: Option<Turning>) {
        if !self.history.goes_on(turning, Instant::now()) {
            let playing = self.playing_now();
            let playing = playing.map(|preset| self.as_kept(preset));
            self.history.begin(playing);
        }
    }

    /// This block is about to be changed for another. Keep it as it is, unless it is itself only one of several
    /// that are being tried.
    pub(super) fn keep_replaced(&mut self, block: u32) {
        let Some(kept) = self.history.just_before() else {
            return;
        };
        let was = with_cab(blocks_of(&kept.preset, &self.models), block);
        let Some(first) = was.first() else {
            return;
        };
        self.replaced
            .retain(|r| r[0].id != block || r[0].model != first.model);
        // The pedal drops what moves a control. Left where that had put it, such as a volume at zero, the
        // control would be a riddle.
        let is_moved = |a: &Assignment| a.param.is_some() && was.iter().any(|b| b.id == a.block);
        if !self.state.assignments.iter().any(is_moved) {
            self.replaced.push(was);
        }
    }

    /// What is playing, or was a moment ago, to go back to.
    fn as_kept(&self, preset: Arc<Preset>) -> Kept {
        let unsaved = self.state.edited || self.edits.is_unsaved(&preset);
        Kept { preset, unsaved }
    }

    /// Something was just saved, so nothing that was kept is what is stored.
    pub(super) fn nothing_kept_is_saved(&mut self) {
        self.history.mark(|kept| kept.unsaved = true);
    }

    /// The preset as it is now. What was read last is out of date while more is to be read.
    fn playing_now(&mut self) -> Option<Arc<Preset>> {
        let last = self.loaded.clone()?;
        if self.read_at.is_none() || self.link.is_none() || self.restoring.is_some() {
            return Some(last);
        }
        // If it does not answer now, a step back that goes too far is better than none.
        self.ask(Link::loaded_preset)
            .map(Arc::new)
            .ok()
            .or(Some(last))
    }

    /// Another preset is playing, so nothing that was kept of the last one counts.
    pub(super) fn forget_changes(&mut self) {
        self.history.clear();
        self.replaced.clear();
        self.aside = None;
        self.heard.clear();
        self.tries.clear();
        self.state.trying = None;
        self.library.look_for_old();
    }

    /// The pedal was connected anew, or loaded the preset again, while the saved version was
    /// playing. So undoing brings the one with the changes back.
    pub(super) fn aside_to_undo(&mut self) {
        let yours = self.aside.take().map(Kept::unsaved);
        self.history.clear();
        self.history.begin(yours);
        self.history.end(true);
    }

    /// The preset that is playing was replaced where it is stored, and loaded again. What was `playing`
    /// before that is one step back, if it was something else.
    pub(super) fn restored_to_undo(&mut self, playing: Preset, stored: Option<&Preset>) {
        let yours = self.aside.take().unwrap_or_else(|| Arc::new(playing));
        self.nothing_kept_is_saved();
        self.history.rest();
        self.replaced.clear();
        if stored.is_none_or(|stored| !is_same(&yours, stored)) {
            self.history.begin(Some(Kept::unsaved(yours)));
            self.history.end(true);
        }
        self.loads_again = Some(Instant::now() + LOADS_AGAIN);
    }

    /// Play the version that is `saved`, or the one with the changes again.
    pub(super) fn hear(&mut self, saved: bool) -> Result<()> {
        if saved == self.aside.is_some() {
            return Ok(());
        }
        if saved {
            if !self.state.edited {
                return Err(NOT_EDITED.into());
            }
            // Kept before anything is written, so that it cannot get lost.
            self.aside = Some(Arc::new(self.change(Link::loaded_preset)?));
            self.write_down_at_once();
        }
        let outcome = self.play_version(saved);
        if saved && outcome.is_err() && self.link.is_some() {
            // Nobody knows which one is playing. Undoing brings back the one with the changes.
            let yours = self.aside.take().map(Kept::unsaved);
            self.history.begin(yours);
            self.history.end(true);
        } else if !saved && outcome.is_ok() {
            self.aside = None;
        }
        outcome
    }

    /// The version that is stored, as it would be in the snapshot that is playing.
    pub(super) fn stored_version(&mut self) -> Result<Saved> {
        if self.restoring.is_some() {
            return Err(RESTORING.into());
        }
        let preset = self.state.preset;
        let stored = self.ask(|link| link.stored_preset(preset))?;
        let stored = stored.ok_or(NOTHING_SAVED)?;
        let loaded = self.loaded.clone();
        let playing = loaded.as_deref().map(|p| (p, &self.state.blocks[..]));
        Ok(self.described(&stored, self.state.snapshot, playing))
    }

    /// An earlier version of what is in a slot, and what the slot has now.
    pub(super) fn compare_with_now(&mut self, index: usize, backup: &str) -> Result<Compared> {
        if self.restoring.is_some() {
            return Err(RESTORING.into());
        }
        let then = match self.library.read_copy(backup, index, &self.names)? {
            Some(copy) => copy.bytes,
            None => self.library.peek(backup, &self.state.device, index)?,
        };
        let then = then.and_then(|bytes| Preset::parse(&bytes));
        let then = then.ok_or("That version is damaged.")?;
        let now = self.ask(|link| link.stored_preset(index))?;
        let now = now.ok_or(NOTHING_SAVED)?;
        Ok(self.both(&now, &then))
    }

    /// Two versions of a preset, each with its blocks switched as in the snapshot that `then` has.
    fn both(&self, now: &Preset, then: &Preset) -> Compared {
        let snapshot = active_snapshot(then);
        let then_blocks = blocks_of(then, &self.models);
        Compared {
            now: self.described(now, snapshot, Some((then, &then_blocks))),
            then: self.described(then, snapshot, None),
        }
    }

    /// A version, with its blocks switched as in this snapshot, and what is different `elsewhere` in
    /// another version, which has these blocks.
    fn described(
        &self,
        version: &Preset,
        snapshot: usize,
        other: Option<(&Preset, &[Block])>,
    ) -> Saved {
        let mut blocks = blocks_of(version, &self.models);
        if let Some(recalled) = recalled(version, snapshot) {
            for block in &mut blocks {
                let slot = Knob::new(block.id, 0).slot;
                let switch = recalled.get(slot).copied();
                block.enabled = switch.flatten().unwrap_or(block.enabled);
            }
        }
        let id_at = |place: usize| {
            let others = other.map_or(&[][..], |(_, blocks)| blocks);
            let mut others = others.iter().filter(|b| b.part_of.is_none());
            let block = others.find(|b| Knob::new(b.id, 0).slot == place);
            block.map(|b| b.id)
        };
        let differences = other.map_or_else(Vec::new, |(other, _)| elsewhere(other, version));
        let elsewhere = differences.into_iter().map(|found| Elsewhere {
            snapshot: found.snapshot,
            has_more: found.has_more,
            switched: found
                .switched
                .into_iter()
                .filter_map(|(place, on)| Some((id_at(place)?, on)))
                .collect(),
        });
        Saved {
            tempo: version.tempo().unwrap_or(120.0),
            snapshot: active_snapshot(version),
            snapshots: version.snapshots(),
            blocks,
            fork: fork_of(version),
            assignments: in_words(version, &self.models),
            footswitches: footswitches_of(version),
            elsewhere: elsewhere.collect(),
        }
    }

    /// Have the pedal change to that version.
    fn play_version(&mut self, saved: bool) -> Result<()> {
        let yours = self.aside.clone().filter(|_| !saved);
        let (preset, snapshot) = (self.state.preset, self.state.snapshot);
        let outcome =
            self.change(|link| changes::swap_version(link, preset, yours.as_deref(), snapshot))?;
        self.state.epoch += 1;
        self.read_at = Some(Instant::now());
        let done = outcome?;
        self.edits.start(&done.now, done.stored.as_ref());
        if !saved {
            // The changes may be in another snapshot only.
            self.edits.unsaved();
        }
        self.state.edited = self.edits.edited();
        Ok(())
    }

    /// Keep the preset as it was `before` somebody changed it on the pedal itself. If that was
    /// the saved version, the one with the changes is kept instead.
    pub(super) fn changed_on_pedal(&mut self, before: Option<Arc<Preset>>) {
        let turning = Some(Turning::OnThePedal);
        let yours = self.aside.take().map(Kept::unsaved);
        // An announcement has said already that something is unsaved, but not since when.
        let before = before.map(|preset| Kept {
            unsaved: self.edits.is_unsaved(&preset),
            preset,
        });
        let goes_on = self.history.goes_on(turning, Instant::now());
        if yours.is_some() || !goes_on {
            self.history.begin(yours.or(before));
            self.history.end(true);
        }
    }

    /// Play another version of the preset, as it was stored somewhere, without saving it. Gives what was playing, for
    /// undoing.
    pub(super) fn play_instead(&mut self, preset: usize, wanted: &Preset) -> Result<Kept> {
        let outcome = self.change(|link| changes::put_back(link, preset, wanted, false))?;
        // Whatever happened, edits made for what is on screen must not land on this.
        self.state.epoch += 1;
        self.read_at = Some(Instant::now());
        let done = outcome?;
        let was = self.as_kept(Arc::new(done.was));
        self.edits.start(&done.now, done.stored.as_ref());
        // It may differ in another snapshot only.
        if done.stored.is_none_or(|stored| !is_same(wanted, &stored)) {
            self.edits.unsaved();
        }
        self.state.edited = self.edits.edited();
        Ok(was)
    }

    /// Play a version that the preset had earlier. What is playing is kept among those first, if
    /// it is saved nowhere: many versions may be tried before somebody wants it back.
    pub(super) fn play_version_of(&mut self, backup: &str) -> Result<()> {
        self.check_free()?;
        let index = self.state.preset;
        let kept = match self.library.read_copy(backup, index, &self.names)? {
            Some(copy) => Some(copy),
            None => self
                .library
                .read(backup, &self.state.device, Some(index))?
                .pop(),
        };
        let wanted = kept.and_then(|kept| Preset::parse(&kept.bytes?));
        let wanted = wanted.ok_or("That version is damaged. Nothing was changed.")?;
        self.play_another(&wanted)?;
        self.heard.retain(|(id, _)| id != backup);
        self.heard.push((backup.into(), wanted));
        Ok(())
    }

    /// What is playing right now, and whether it is saved nowhere. Somebody may have turned a knob on the
    /// pedal, or loaded another preset, in the same moment.
    fn playing_right_now(&mut self) -> Result<(Preset, bool)> {
        let index = self.state.preset;
        self.hear_what_is_new()?;
        let playing = self.ask(|link| {
            let playing = link.loaded_preset()?;
            Ok((link.info()?.preset == index).then_some(playing))
        })?;
        let playing = playing.ok_or(CHANGING)?;
        let is_new = |last: &Arc<Preset>| !is_same(last, &playing);
        let is_unsaved = self.state.edited || self.loaded.as_ref().is_some_and(is_new);
        Ok((playing, is_unsaved))
    }

    /// Put this among the earlier versions of the preset.
    fn keep_as_version(&mut self, playing: &Preset) -> Result<()> {
        let index = self.state.preset;
        let name = self.names.get(index).ok_or("There is no such slot.")?;
        let now = Local::now().timestamp();
        self.library
            .keep_unsaved(index, name, &playing.encode(), now)?;
        self.backups().version += 1;
        Ok(())
    }

    /// Play this instead of what is playing, which is kept first if it is nowhere yet.
    fn play_another(&mut self, wanted: &Preset) -> Result<()> {
        let (playing, is_unsaved) = self.playing_right_now()?;
        let is_kept = {
            let mut tries = self.tries.iter_mut();
            tries.any(|t| t.is_version && is_same(&t.preset, &playing))
        };
        if is_unsaved && !is_kept && self.version_like(&playing).is_none() {
            self.keep_as_version(&playing)?;
            // It may be a try that was saved when it was kept, and is not any more.
            for t in self.tries.iter_mut() {
                t.is_version |= is_same(&t.preset, &playing);
            }
        }
        self.replaced.clear();
        let mut was = self.play_instead(self.state.preset, wanted)?;
        was.unsaved |= is_unsaved;
        self.history.begin(Some(was));
        Ok(())
    }

    /// Keep what is playing as a try, and among the earlier versions too. The tries themselves are gone with
    /// the next preset.
    pub(super) fn keep_playing_as_try(&mut self) -> Result<()> {
        self.check_free()?;
        let (playing, is_unsaved) = self.playing_right_now()?;
        let preset = Arc::new(playing);
        let playing = preset.clone();
        let was_version = self.version_like(&playing).is_some();
        let new = Try {
            preset,
            is_version: is_unsaved || was_version,
        };
        let number = self.tries.add(new, |t| is_same(&t.preset, &playing))?;
        if is_unsaved
            && !was_version
            && let Err(problem) = self.keep_as_version(&playing)
        {
            self.tries.remove(number);
            return Err(problem);
        }
        self.state.trying = Some(number);
        Ok(())
    }

    pub(super) fn play_try(&mut self, number: u32) -> Result<()> {
        self.check_free()?;
        let wanted = self.tries.get(number)?.preset.clone();
        self.play_another(&wanted)?;
        self.state.trying = Some(number);
        Ok(())
    }

    /// What is playing, and a try.
    pub(super) fn compare_with_try(&mut self, number: u32) -> Result<Compared> {
        let then = &self.tries.get(number)?.preset;
        let now = self.loaded.as_ref().ok_or(CHANGING)?;
        Ok(self.both(now, then))
    }

    /// Which of the tries this is.
    pub(super) fn try_like(&self, playing: &Preset) -> Option<u32> {
        self.tries.number_of(|t| is_same(&t.preset, playing))
    }

    /// Which of the versions that were heard this is.
    pub(super) fn version_like(&self, playing: &Preset) -> Option<String> {
        let mut heard = self.heard.iter().rev();
        let heard = heard.find(|(_, version)| is_same(version, playing));
        heard.map(|(id, _)| id.clone())
    }

    /// Play the preset as it was before the last change, or after the one taken back.
    pub(super) fn take_step(&mut self, way: Way) -> Result<()> {
        let wanted = self.history.next(way).cloned().ok_or(NOTHING_THERE)?;
        let preset = self.state.preset;
        let outcome = self.change(|link| changes::put_back(link, preset, &wanted.preset, true))?;
        // Whatever happened, edits made for what is on screen must not land on this.
        self.state.epoch += 1;
        self.read_at = Some(Instant::now());
        let done = outcome?;
        let was = self.as_kept(Arc::new(done.was));
        self.history.went(way, was);
        self.edits.start(&done.now, done.stored.as_ref());
        if wanted.unsaved {
            self.edits.unsaved();
        }
        self.state.edited = self.edits.edited();
        Ok(())
    }
}
