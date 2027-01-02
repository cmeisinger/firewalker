//! Finding the pedal, reading what it plays, listening for changes, and losing it.

use std::sync::Arc;
use std::time::{Duration, Instant};

use hx_usb::Error;

use super::assigning::{footswitches_of, in_words};
use super::layout::{blocks_of, fork_of, spots_of};
use super::link::Link;
use super::{MOST_NEWS, Pedal, READ_BACK, REST, SETTLE, SNAPSHOT, settings};
use crate::device::{Block, Category, Gear, State, is_unnamed};
use crate::edits::{active_snapshot, elsewhere, is_load, is_still_unsaved, matters};
use crate::log;

impl Pedal {
    /// False if there is no pedal to connect to.
    pub(super) fn connect(&mut self) -> hx_usb::Result<bool> {
        let Some(reached) = (self.reach)()? else {
            return Ok(false);
        };
        let mut link = Link::new(reached, self.calm.clone());
        self.take_names(link.preset_names()?);
        self.state.device = link.name().into();
        self.state.firmware = link.firmware();
        // How it introduces itself is not like its other messages.
        link.forget();
        link.forget();
        if let Some(away) = self.away.take()
            && let Err(error) = away.go_back_later(&mut link)
        {
            self.away = Some(away);
            return Err(error);
        }
        self.read(&mut link, true)?;
        self.state.settings = settings::read_shown(&mut link)?;
        self.open_notebook();
        self.offer_unsaved(&mut link)?;
        self.link = Some(link);
        // It may be another pedal, or have been changed elsewhere meanwhile.
        self.inside.fill(None);
        self.look_again();
        self.responses_changed();
        self.in_use();
        self.connected_at = Instant::now();
        Ok(true)
    }

    /// Read what is playing. `first` is when nothing is known of it yet. It is also
    /// compared with its stored copy if an announcement was missed.
    pub(super) fn read(&mut self, link: &mut Link, first: bool) -> hx_usb::Result<()> {
        let was_loaded = std::mem::take(&mut self.stale);
        let first = first || self.missed;
        let info = link.info()?;
        let (preset, problem) = match link.loaded_preset() {
            Ok(preset) => (Some(preset), None),
            // The connection is fine. Only this one preset is beyond us.
            Err(Error::UnreadablePreset(_)) => (
                None,
                Some("The app cannot read this preset yet. Try another one.".into()),
            ),
            Err(error) => return Err(error),
        };
        let is_another = info.preset != self.state.preset;
        let is_again = self.loads_again.is_some_and(|end| Instant::now() < end);
        if first || (was_loaded && !is_again) || is_another || preset.is_none() {
            if self.aside.is_some() && !is_another {
                self.aside_to_undo();
            } else {
                self.forget_changes();
            }
        }
        if let Some(preset) = &preset {
            if first {
                let stored = match link.stored_preset(info.preset) {
                    Err(Error::UnreadablePreset(_)) => None,
                    other => other?,
                };
                let was_edited = self.edits.edited() && !is_another;
                self.edits.start(preset, stored.as_ref());
                // What was unsaved before the connection was lost still is, also in a snapshot that does not play.
                if let (true, Some(before), Some(stored)) = (was_edited, &self.loaded, &stored)
                    && is_still_unsaved(preset, before, stored)
                {
                    self.edits.unsaved();
                }
                let is_under = std::mem::take(&mut self.sent_under);
                if is_under && stored.is_some_and(|s| !elsewhere(preset, &s).is_empty()) {
                    self.edits.unsaved();
                }
            } else {
                let changed = self.edits.look(preset, is_another);
                if changed && !self.ours && !was_loaded {
                    let before = self.loaded.take();
                    self.changed_on_pedal(before);
                }
                if self.edits.wants_check() {
                    match link.stored_preset(info.preset) {
                        Err(Error::UnreadablePreset(_) | Error::Device(_)) => {
                            if self.edits.not_checked() {
                                self.read_at.get_or_insert(Instant::now() + READ_BACK);
                            }
                        }
                        other => self.edits.check(preset, other?.as_ref()),
                    }
                }
                if self.edits.wants_stored() {
                    let stored = match link.stored_preset(info.preset) {
                        Err(Error::UnreadablePreset(_) | Error::Device(_)) => None,
                        other => other?,
                    };
                    self.edits.take_stored(stored.as_ref());
                }
                let was_edited = self.edits.edited();
                if self.edits.doubt() {
                    self.read_at.get_or_insert(Instant::now() + READ_BACK);
                } else if was_edited && !self.edits.edited() {
                    log::info(format_args!(
                        "Nothing is unsaved: everything is as it was saved."
                    ));
                }
            }
        }
        if let Some(name) = self.names.get_mut(info.preset) {
            *name = info.name;
            // It may just have been saved with something in it, or emptied.
            if is_unnamed(name) {
                self.unknown.insert(info.preset);
            }
        }
        let blocks = preset
            .as_ref()
            .map_or_else(Vec::new, |p| blocks_of(p, &self.models));
        // The phone builds its controls once per epoch, so anything that
        // changes which controls there are has to be a new one.
        let shape = |blocks: &[Block]| -> Vec<_> {
            blocks
                .iter()
                .map(|b| (b.id, b.model.clone(), b.params.len()))
                .collect()
        };
        if is_another || shape(&blocks) != shape(&self.state.blocks) {
            self.state.epoch += 1;
        }
        self.state.preset = info.preset;
        self.state.edited = self.edits.edited();
        self.state.problem = problem;
        self.state.blocks = blocks;
        self.state.spots = preset.as_ref().map_or_else(Vec::new, spots_of);
        self.state.fork = preset.as_ref().and_then(fork_of);
        self.state.assignments = preset
            .as_ref()
            .map_or_else(Vec::new, |p| in_words(p, &self.models));
        self.state.footswitches = preset.as_ref().map_or_else(Vec::new, footswitches_of);
        if let Some(preset) = &preset {
            self.state.tempo = preset.tempo().unwrap_or(120.0);
            self.state.snapshots = preset.snapshots();
            self.state.snapshot = active_snapshot(preset);
        }
        self.state.version = preset.as_ref().and_then(|p| self.version_like(p));
        self.state.trying = preset.as_ref().and_then(|p| self.try_like(p));
        self.loaded = preset.map(Arc::new);
        self.missed = false;
        self.is_news = false;
        self.ours = false;
        Ok(())
    }

    /// Take in what the slots are called now, and plan to look into those that may have something
    /// else in them. What was known of these counts until then.
    pub(super) fn take_names(&mut self, names: Vec<String>) {
        let is_another = |(index, name): (usize, &String)| {
            let is_same = self.names.get(index) == Some(name) && !is_unnamed(name);
            (!is_same).then_some(index)
        };
        let others = names.iter().enumerate().filter_map(is_another);
        self.unknown.extend(others);
        self.inside.resize(names.len(), None);
        self.names = names;
    }

    /// Plan to look into every slot again, after many may have been written.
    pub(super) fn look_again(&mut self) {
        self.unknown = (0..self.names.len()).collect();
    }

    /// Whether a slot is known to have something in it.
    pub(super) fn has_sound(&self, index: usize) -> bool {
        let inside = self.inside.get(index).and_then(Option::as_ref);
        inside.is_some_and(|gear| !gear.is_empty())
    }

    /// Look what a slot has in it. One at a time, so that nobody waits for it. True if there is
    /// news for the list of presets. While it should be calm, only the one that plays, as it may just have been saved.
    fn look_inside(&mut self, link: &mut Link) -> hx_usb::Result<bool> {
        let index = if self.calm.is_on() {
            self.unknown.take(&self.state.preset)
        } else {
            self.unknown.pop_first()
        };
        let Some(index) = index else {
            return Ok(false);
        };
        let gear = match link.stored_preset(index) {
            Ok(preset) => preset.map_or_else(Vec::new, |preset| {
                let blocks = blocks_of(&preset, &self.models);
                blocks.iter().map(Gear::from).collect()
            }),
            // Whatever it is, it is something.
            Err(Error::UnreadablePreset(_)) => vec![Gear {
                name: "Unknown".into(),
                based_on: None,
                kind: Category::Other,
            }],
            // It would rather not now. The next time the names are read is soon enough.
            Err(Error::Device(_)) => return Ok(false),
            Err(error) => return Err(error),
        };
        let is_offered = |state: &State| state.unsaved.as_ref().is_some_and(|u| u.index == index);
        let was_offered = is_offered(&self.state);
        if was_offered {
            self.offer_unsaved(link)?;
        }
        let had_sound = self.has_sound(index);
        if let Some(inside) = self.inside.get_mut(index) {
            *inside = Some(gear);
        }
        Ok(self.has_sound(index) != had_sound || is_offered(&self.state) != was_offered)
    }

    /// Take in what the pedal announced, and plan to read it if that matters. True if anything came, as then there
    /// may be more. The pedal often only says that it is still there, and news can wait behind that.
    pub(super) fn listen(&mut self, link: &mut Link) -> hx_usb::Result<bool> {
        let heard_before = link.heard();
        let Some(announcements) = link.announcements()? else {
            // It may have been about another preset, so no edit goes out until all is read.
            self.missed = true;
            self.stale = true;
            self.read_at.get_or_insert(Instant::now() + SETTLE);
            return Ok(true);
        };
        for (event, args) in announcements {
            let edited = self.edits.edited();
            self.edits.hear(event);
            if edited && !self.edits.edited() {
                // It may have been saved.
                self.nothing_kept_is_saved();
                self.history.rest();
                self.unknown.insert(self.state.preset);
            }
            if edited && self.restoring.is_some() {
                // Another slot being written is not this one being saved.
                self.edits.made();
            }
            self.stale |= is_load(event);
            if matters(event, &args) {
                log::debug(format_args!("The pedal says {event}: {args:?}"));
                self.in_use();
                self.is_news = true;
                self.read_at.get_or_insert(Instant::now() + SETTLE);
            } else {
                log::trace(format_args!("The pedal also says {event}: {args:?}"));
            }
        }
        self.state.edited = self.edits.edited();
        Ok(link.heard() > heard_before)
    }

    /// Take in all that the pedal announced up to now, so that an edit does not go to another preset.
    pub(super) fn catch_up(&mut self, link: &mut Link) -> hx_usb::Result<()> {
        // A pedal that always has more to say must not keep an edit waiting.
        for _ in 0..MOST_NEWS {
            if self.stale || !self.listen(link)? {
                break;
            }
        }
        Ok(())
    }

    /// See how a snapshot is that has just been chosen, before the first change in it. Otherwise the app could not
    /// tell later that everything is as it was. What goes wrong here is told by the change itself.
    pub(super) fn see_new_snapshot(&mut self) {
        if !self.edits.is_new_snapshot() || self.restoring.is_some() {
            return;
        }
        let Some(mut link) = self.link.take() else {
            return;
        };
        let outcome = self.look_at_snapshot(&mut link);
        self.link = Some(link);
        if let Err(error) = outcome {
            log::debug(format_args!("The new snapshot was not seen: {error}"));
        }
    }

    fn look_at_snapshot(&mut self, link: &mut Link) -> hx_usb::Result<()> {
        self.catch_up(link)?;
        self.listen_while(link, SNAPSHOT, |pedal| pedal.edits.awaits_snapshot())?;
        let is_open = |pedal: &Self| !pedal.stale && !pedal.missed && pedal.edits.is_new_snapshot();
        if !is_open(self) {
            return Ok(());
        }
        let preset = link.loaded_preset()?;
        // It may already have a knob that was turned just then, which is only announced a moment later.
        self.listen_while(link, SETTLE, is_open)?;
        if is_open(self) {
            // The first look is about the other snapshot, and the second is certain that nothing else is new.
            self.edits.look(&preset, false);
            self.edits.look(&preset, false);
        }
        Ok(())
    }

    /// Take in what the pedal announces for so long, or until this is no longer so.
    fn listen_while(
        &mut self,
        link: &mut Link,
        longest: Duration,
        is_so: impl Fn(&Self) -> bool,
    ) -> hx_usb::Result<()> {
        let end = Instant::now() + longest;
        while is_so(self) && !self.stale && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
            self.catch_up(link)?;
        }
        Ok(())
    }

    /// Listen for changes, and read them. True if there were any.
    pub(super) fn follow(&mut self, link: &mut Link) -> hx_usb::Result<bool> {
        let now = Instant::now();
        link.forget();
        if !self.calm.is_on() || now >= self.look_at {
            let is_more = self.listen(link)?;
            self.look_at = if is_more { now } else { now + REST };
        }
        link.heartbeat()?;
        if self.read_at.is_none_or(|at| now < at) {
            let mut further = false;
            if self.restoring.is_none() {
                self.copy_if_due();
                further = self.look_at_backups();
            }
            while if self.restoring.is_some() {
                self.restore_next(link)?
            } else {
                self.copy_next(link)? || self.keep_next(link)?
            } {
                further = true;
                if now.elapsed() >= self.burst {
                    break;
                }
            }
            if self.restoring.is_none() {
                self.keep_unsaved(link)?;
            }
            return Ok(further || self.look_inside(link)?);
        }
        self.read_at = None;
        match self.read(link, false) {
            Ok(()) => Ok(true),
            // It answered no, which it does while busy loading. Ask later.
            Err(Error::Device(_)) => {
                self.read_at = Some(now + SETTLE);
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }

    /// Say what is wrong. True if that is news.
    pub(super) fn lost(&mut self, problem: String) -> bool {
        self.copying.take_if(|copying| copying.automatic);
        if self.copying.is_some() {
            self.backup_failed("The connection to the pedal was lost.", false);
        }
        if let Some(restoring) = self.restoring.take() {
            self.restore_failed(&restoring, "The connection to the pedal was lost.");
        }
        self.keeping = None;
        self.keep_what_was_lost();
        self.read_at = None;
        self.retry_at = Instant::now() + self.retry_wait;
        let problem = Some(problem);
        let changed = self.state.problem != problem;
        self.state.problem = problem;
        self.state.blocks.clear();
        self.state.spots.clear();
        changed
    }
}

/// What to tell people about an error, and what they can do.
pub(super) fn explain(error: &Error) -> String {
    match error {
        Error::Claim(_) => {
            // Windows gives the same refusal when the pedal is stuck, for
            // example after its cable was pulled out.
            "The pedal is refusing the connection. If HX Edit is open, close it. If not, the \
             pedal is stuck: unplug its power, not just USB, for 10 seconds. Unsaved changes \
             will be lost."
        }
        Error::Usb(_) => "The USB connection to the pedal was lost. Trying again…",
        _ => {
            "The pedal is not answering. Trying again… If this goes on, unplug its power \
             for a few seconds."
        }
    }
    .into()
}
