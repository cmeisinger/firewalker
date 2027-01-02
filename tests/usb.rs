//! The code that drives a real pedal, run against a pretend one.

mod fake;

use std::fs;
use std::time::{Duration, Instant};

use fake::{PRESETS, Rig, fixture};
use firewalker::assignments::{Assignment, Controller, End, Footswitch, Travel};
use firewalker::backup::Kind;
use firewalker::device::{Block, Device, Fork, Move, Part, Paths, State};
use firewalker::edits::differs;
use firewalker::engine::{Command, Engine};
use firewalker::files::{Chosen, Incoming, Placed, Recipe, Sound};
use firewalker::pedal::fork_of;
use firewalker::responses::NewResponse;
use firewalker::settings;
use firewalker::undo::{Turning, Way};
use hx_proto::Preset;
use hx_proto::msgpack::Value;
use hx_proto::rpc::{key, op};
use serde_json::json;

/// Requests that change something on the pedal.
const CHANGES: [i64; 28] = [
    op::SELECT_PRESET,
    op::SELECT_SNAPSHOT,
    op::SET_ENABLED,
    op::SET_PARAM,
    op::SET_OBJECT,
    op::SELECT_BLOCK,
    op::SET_MODEL,
    op::CLEAR_BLOCK,
    op::SAVE_PRESET,
    op::WRITE_SLOT_NAMED,
    op::CLEAR_SLOT,
    op::UPLOAD_IR,
    op::CLEAR_IR,
    op::RENAME_IR,
    op::WRITE_FAVOURITE,
    op::WRITE_PRESET,
    op::RENAME_PRESET,
    op::ASSIGN_CONTROLLER,
    op::ASSIGN_FOOTSWITCH,
    op::UNASSIGN_FOOTSWITCH,
    op::SET_ASSIGN_CC,
    op::ASSIGN_MIN_OP,
    op::ASSIGN_MAX_OP,
    op::SWITCH_TYPE,
    op::SWITCH_LABEL,
    op::SWITCH_LABEL_CLEAR,
    op::SWITCH_COLOUR,
    op::SWITCH_COLOUR_AUTO,
];

const PRESETS_ONLY: [Part; 1] = [Part::Presets];
const EVERYTHING: [Part; 4] = [
    Part::Presets,
    Part::Settings,
    Part::Responses,
    Part::Favorites,
];

/// Announcements, as a real XL numbers them.
const LOADED: i64 = 4;
const LOADING: i64 = 8;
const KNOB: i64 = 30;
const SNAPSHOT_CHANGING: i64 = 42;
const SNAPSHOT_CHANGED: i64 = 46;
const BLOCK: i64 = 49;

fn model(name: &str) -> (u32, Option<u32>) {
    let models = fake::models();
    let listed = models.list().iter().find(|m| m.name == name).unwrap();
    (listed.choices[0].model, listed.choices[0].cab)
}

#[test]
fn what_is_playing_is_shown() {
    let rig = Rig::new("shown");
    let state = rig.pedal.state();
    assert_eq!(state.problem, None);
    assert_eq!(state.device, "HX Stomp XL");
    assert!(!state.simulated && !state.edited);
    assert_eq!((state.preset, state.snapshot, state.tempo), (0, 0, 120.0));
    assert_eq!(state.snapshots.len(), 3);
    let names: Vec<_> = state.blocks.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(
        names.join(", "),
        "Minotaur, US Double Vib, 2x12 Double C12N, Low/High Shelf, Bucket Brigade, Dynamic Plate"
    );
    assert_eq!(state.blocks[0].based_on.as_deref(), Some("Klon Centaur"));
    let presets = rig.pedal.presets();
    assert_eq!(presets.len(), PRESETS);
    assert_eq!((&*presets[1].label, &*presets[1].name), ("01B", "Bypassed"));
    // Looking is all it did.
    for change in CHANGES {
        assert_eq!(rig.xl().asked(change), 0, "{change}");
    }
}

#[test]
fn a_pedal_is_found_whenever_it_is_plugged_in() {
    let mut rig = Rig::unconnected("found", false, |xl| xl.unplugged = true);
    let first = rig.pedal.state().problem.unwrap();
    assert!(first.starts_with("Looking for the pedal"));
    assert!(rig.pedal.poll().unwrap());
    let problem = rig.pedal.state().problem.unwrap();
    assert!(problem.starts_with("Switch the pedal on"), "{problem}");
    assert!(
        !rig.pedal.poll().unwrap(),
        "no news, and not asked again yet"
    );
    assert!(rig.pedal.set_tempo(90.0).is_err());
    assert!(rig.pedal.back_up(false).is_err());
    rig.xl().unplugged = false;
    let state = rig.until("found", |s| s.problem.is_none());
    assert_eq!(state.blocks.len(), 6);
}

#[test]
fn a_pedal_in_use_elsewhere_is_explained() {
    let mut rig = Rig::unconnected("taken", false, |xl| xl.taken = true);
    rig.pedal.poll().unwrap();
    let problem = rig.pedal.state().problem.unwrap();
    assert!(
        problem.contains("If HX Edit is open, close it"),
        "{problem}"
    );
    rig.xl().taken = false;
    rig.until("free again", |s| s.problem.is_none());
}

#[test]
fn a_pulled_cable_is_noticed_and_mended() {
    let mut rig = Rig::new("pulled");
    rig.xl().unplugged = true;
    let state = rig.until("gone", |s| s.problem.is_some());
    assert!(state.problem.unwrap().contains("USB connection"));
    assert!(state.blocks.is_empty() && state.spots.is_empty());
    assert!(rig.pedal.select_preset(1).is_err());
    rig.xl().unplugged = false;
    let state = rig.until("back", |s| s.problem.is_none());
    assert_eq!(state.blocks.len(), 6);

    // Found out by a change, not by listening.
    rig.xl().unplugged = true;
    let error = rig.pedal.set_enabled(1, false).unwrap_err();
    assert!(
        error.contains("connection to the pedal was lost"),
        "{error}"
    );
    assert!(rig.pedal.state().problem.is_some());
}

#[test]
fn each_change_reaches_the_pedal() {
    let mut rig = Rig::new("changes");
    rig.pedal.set_enabled(1, false).unwrap();
    assert!(!rig.xl().sound().slots[1].enabled);
    assert!(rig.pedal.state().edited && !rig.pedal.state().blocks[0].enabled);

    rig.pedal.set_param(1, 0, 0.75).unwrap();
    assert_eq!(rig.xl().sound().slots[1].values[0], 0.75);
    let knob = rig.pedal.state().blocks[0].params[0].clone();
    assert_eq!((knob.value, knob.text.as_deref()), (0.75, Some("7.5")));

    rig.pedal.set_tempo(90.5).unwrap();
    assert_eq!(rig.xl().sound().tempo(), Some(90.5));

    // Reading it back changes nothing, because it all arrived.
    let shown = rig.pedal.state();
    assert_eq!(rig.settle(), shown);

    // Each snapshot has its own blocks on.
    rig.pedal.select_snapshot(2).unwrap();
    assert_eq!(rig.pedal.state().snapshot, 2);
    assert!(
        !rig.settle().blocks[0].enabled,
        "the third never played, so it takes this over"
    );
    rig.pedal.set_enabled(1, true).unwrap();
    rig.pedal.select_snapshot(0).unwrap();
    rig.until("the first has it off", |s| !s.blocks[0].enabled);

    let epoch = shown.epoch;
    rig.pedal.select_preset(1).unwrap();
    assert!(
        rig.pedal.state().epoch > epoch,
        "older edits cannot land here"
    );
    let state = rig.until("loaded", |s| s.preset == 1);
    assert!(!state.edited);
    assert_eq!(state.blocks.len(), 4);
    assert!(!state.blocks[0].enabled && state.blocks[1].enabled);
}

/// Nobody is asked to save a preset that is as it was saved.
#[test]
fn what_the_app_changed_back_is_not_unsaved() {
    let mut rig = Rig::new("changed-back");
    rig.pedal.set_enabled(1, false).unwrap();
    assert!(rig.settle().edited);
    rig.pedal.set_enabled(1, true).unwrap();
    assert!(rig.pedal.state().edited, "until it was read again");
    rig.until("switched back", |s| !s.edited);

    let tempo = rig.pedal.state().tempo;
    rig.pedal.set_tempo(tempo + 9.0).unwrap();
    rig.pedal.set_tempo(tempo).unwrap();
    rig.until("the old tempo", |s| !s.edited);
    rig.pedal.set_tempo(tempo + 9.0).unwrap();
    assert!(rig.settle_long().edited, "a real change stays");
}

/// What was changed in one snapshot is listed in the others too.
#[test]
fn changes_in_other_snapshots_are_told() {
    let mut rig = Rig::new("elsewhere");
    for snapshot in [1, 2, 0] {
        rig.pedal.select_snapshot(snapshot).unwrap();
        rig.until("it plays", |s| s.snapshot == snapshot);
    }
    rig.pedal.save().unwrap();
    rig.settle();
    assert_eq!(rig.pedal.saved().unwrap().elsewhere, []);
    rig.pedal.select_snapshot(2).unwrap();
    let on = rig.until("it plays", |s| s.snapshot == 2).blocks[0].enabled;
    rig.pedal.set_enabled(1, !on).unwrap();
    rig.pedal.select_snapshot(0).unwrap();
    rig.until("the first plays", |s| s.snapshot == 0);
    assert!(rig.settle().edited);
    let elsewhere = rig.pedal.saved().unwrap().elsewhere;
    assert_eq!(elsewhere.len(), 1);
    assert_eq!(
        (elsewhere[0].snapshot, &elsewhere[0].switched[..]),
        (2, &[(1, !on)][..])
    );

    // It stays unsaved, though the snapshot that plays is as it was saved.
    assert!(rig.settle_long().edited);
    rig.pedal.compare(true).unwrap();
    rig.settle();
    rig.pedal.compare(false).unwrap();
    assert!(rig.settle_long().edited, "after hearing the saved version");
    rig.pedal.before_change(None);
    rig.pedal.set_tempo(90.0).unwrap();
    rig.pedal.after_change(true);
    rig.settle();
    rig.pedal.step(Way::Back).unwrap();
    assert!(rig.settle_long().edited, "after an undo");
}

/// The app had the preset loaded itself. That the pedal is done may never have been heard then.
#[test]
fn changes_are_followed_after_the_app_loaded_a_preset() {
    let mut rig = Rig::new("followed-after-loading");
    rig.pedal.select_preset(1).unwrap();
    assert!(!rig.settle_long().edited);
    let on = rig.pedal.state().blocks[0].enabled;
    rig.pedal.set_enabled(1, !on).unwrap();
    assert!(rig.settle_long().edited);
    rig.pedal.set_enabled(1, on).unwrap();
    rig.until("switched back", |s| !s.edited);

    // On the pedal itself.
    rig.xl().turn(1, false, 0, Value::F32(0.33));
    rig.xl().announce(30);
    rig.until("turned", |s| s.edited);
    assert!(rig.settle_long().edited);
}

/// One that never played counts as played from then on, so it is never like the stored copy again.
#[test]
fn what_is_changed_back_in_a_new_snapshot_is_not_unsaved() {
    let mut rig = Rig::new("back-in-a-new-snapshot");
    rig.pedal.select_snapshot(1).unwrap();
    let on = rig.settle_long().blocks[0].enabled;
    rig.pedal.set_enabled(1, !on).unwrap();
    assert!(rig.settle_long().edited);
    rig.pedal.set_enabled(1, on).unwrap();
    rig.until("switched back", |s| !s.edited);
    rig.pedal.select_snapshot(0).unwrap();
    assert!(!rig.settle_long().edited);
}

/// Somebody taps a snapshot and a block right after it, before the app has read anything.
#[test]
fn what_is_changed_back_right_after_choosing_a_snapshot_is_not_unsaved() {
    let mut rig = Rig::new("back-right-after-a-snapshot");
    let on = rig.settle_long().blocks[0].enabled;
    rig.pedal.select_snapshot(1).unwrap();
    change(&mut rig, None, |p| p.set_enabled(1, !on));
    assert!(rig.settle_long().edited);
    change(&mut rig, None, |p| p.set_enabled(1, on));
    rig.until("switched back", |s| !s.edited);

    // A knob that was turned on the pedal just before is still a change.
    rig.pedal.select_snapshot(2).unwrap();
    rig.xl().turn(1, false, 0, Value::F32(0.33));
    rig.xl().announce(30);
    change(&mut rig, None, |p| p.set_enabled(1, !on));
    change(&mut rig, None, |p| p.set_enabled(1, on));
    assert!(rig.settle_long().edited);
}

/// The pedal can be late to say that a knob was turned. By then it has already been read.
#[test]
fn a_knob_that_is_announced_late_in_a_new_snapshot_stays_unsaved() {
    for late in [5, 100, 180] {
        let mut rig = Rig::new(&format!("late-knob-{late}"));
        let on = rig.settle_long().blocks[0].enabled;
        rig.pedal.select_snapshot(1).unwrap();
        rig.xl().turn(1, false, 0, Value::F32(0.33));
        let xl = rig.xl.clone();
        let knob = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(late));
            xl.lock().unwrap().announce(30);
        });
        change(&mut rig, None, |p| p.set_enabled(1, !on));
        knob.join().unwrap();
        change(&mut rig, None, |p| p.set_enabled(1, on));
        assert!(rig.settle_long().edited, "{late} ms late");
    }
}

/// What is taken back is only the knob, and not what was changed in another snapshot before.
#[test]
fn undoing_a_knob_of_the_pedal_keeps_changes_elsewhere() {
    for has_compared in [false, true] {
        let mut rig = Rig::new(&format!("elsewhere-{has_compared}"));
        for snapshot in [1, 0] {
            rig.pedal.select_snapshot(snapshot).unwrap();
            rig.settle();
        }
        rig.pedal.save().unwrap();
        rig.settle();
        rig.pedal.select_snapshot(1).unwrap();
        let on = rig.settle().blocks[0].enabled;
        change(&mut rig, None, |p| p.set_enabled(1, !on));
        rig.settle();
        rig.pedal.select_snapshot(0).unwrap();
        rig.settle();
        if has_compared {
            rig.pedal.compare(true).unwrap();
            rig.settle();
            rig.pedal.compare(false).unwrap();
            rig.settle();
        }
        rig.xl().turn(1, false, 0, Value::F32(0.33));
        rig.xl().announce(30);
        rig.settle_long();
        rig.pedal.step(Way::Back).unwrap();
        assert!(rig.settle_long().edited, "compared: {has_compared}");
    }
}

/// Somebody may be quicker at the pedal than it takes to say that a preset is loaded.
#[test]
fn a_change_on_the_pedal_right_after_the_app_loaded_a_preset_is_unsaved() {
    for late in [0, 50, 150, 250] {
        let mut rig = Rig::new(&format!("quick-{late}"));
        rig.pedal.select_preset(1).unwrap();
        let end = Instant::now() + Duration::from_millis(late);
        rig.until("somebody is quick", |_| Instant::now() >= end);
        rig.xl().turn(1, false, 0, Value::F32(0.33));
        rig.xl().announce(30);
        assert!(rig.settle_long().edited, "{late} ms late");
    }
    // The pedal may not give the stored copy at once.
    let mut rig = Rig::new("quick-and-busy");
    rig.settle_long();
    rig.pedal.select_preset(1).unwrap();
    rig.xl().busy.insert(op::FETCH_PRESET, 1);
    rig.xl().turn(1, false, 0, Value::F32(0.33));
    rig.xl().announce(30);
    assert!(rig.settle_long().edited);
}

/// What the pedal says of a block because it loads it is no change. Nor is what it rewrites in a preset that older
/// firmware saved.
#[test]
fn what_the_pedal_says_while_the_app_loads_a_preset_is_no_change() {
    for rewrites in [false, true] {
        for (late, event) in [(0, 49), (100, 49), (250, 49), (100, 30)] {
            let mut rig = Rig::new(&format!("not-quick-{rewrites}-{late}-{event}"));
            rig.xl().rewrites = rewrites;
            rig.pedal.select_preset(1).unwrap();
            let end = Instant::now() + Duration::from_millis(late);
            rig.until("it says something", |_| Instant::now() >= end);
            rig.xl().announce(event);
            let state = rig.settle_long();
            assert!(!state.edited, "{event}, {late} ms late: {rewrites}");
        }
    }
}

/// Switch the first block on the pedal itself.
fn switch_on_pedal(rig: &mut Rig) {
    let mut xl = rig.xl();
    let on = xl.sound().slots[1].enabled;
    xl.switch(1, !on);
    xl.announce(49);
}

/// Nobody saw the preset without changes after it was saved, as the first one came too soon.
#[test]
fn undoing_keeps_a_change_that_was_made_right_after_saving() {
    let mut rig = Rig::new("right-after-saving");
    for snapshot in [1, 0] {
        rig.pedal.select_snapshot(snapshot).unwrap();
        rig.settle();
    }
    rig.pedal.save().unwrap();
    switch_on_pedal(&mut rig);
    assert!(rig.settle().edited);
    rig.pedal.select_snapshot(1).unwrap();
    rig.settle();
    switch_on_pedal(&mut rig);
    assert!(rig.settle().edited);
    rig.pedal.step(Way::Back).unwrap();
    assert!(rig.settle_long().edited, "the first change is still there");
}

/// The cable was out for a moment. The snapshot that plays is as it was saved, and another one is not.
#[test]
fn a_change_in_another_snapshot_is_still_unsaved_after_the_connection_was_lost() {
    for was_off in [false, true] {
        let mut rig = Rig::new(&format!("lost-with-changes-{was_off}"));
        for snapshot in [1, 0] {
            rig.pedal.select_snapshot(snapshot).unwrap();
            rig.settle();
        }
        rig.pedal.save().unwrap();
        rig.settle();
        rig.pedal.select_snapshot(1).unwrap();
        let on = rig.settle().blocks[0].enabled;
        change(&mut rig, None, |p| p.set_enabled(1, !on));
        rig.pedal.select_snapshot(0).unwrap();
        assert!(rig.settle().edited);
        if was_off {
            off_and_on(&mut rig, 0);
        } else {
            rig.xl().unplugged = true;
            rig.until("lost", |s| s.problem.is_some());
            rig.xl().unplugged = false;
            rig.until("found", |s| s.problem.is_none());
        }
        assert_eq!(rig.settle_long().edited, !was_off, "off: {was_off}");
    }
}

#[test]
fn a_tempo_change_alone_is_unsaved_at_once() {
    let mut rig = Rig::new("tempo");
    rig.pedal.set_tempo(90.0).unwrap();
    assert!(rig.pedal.state().edited);
    // And before the preset has been read back.
    rig.pedal.poll().unwrap();
    assert!(rig.pedal.state().edited);
}

#[test]
fn a_change_that_makes_no_sense_is_not_sent() {
    let mut rig = Rig::new("nonsense");
    let before = rig.pedal.state();
    assert!(rig.pedal.select_preset(PRESETS).is_err());
    assert!(rig.pedal.select_snapshot(3).is_err());
    assert!(rig.pedal.set_enabled(77, true).is_err());
    assert!(rig.pedal.set_param(77, 0, 0.5).is_err());
    assert!(rig.pedal.set_param(1, 77, 0.5).is_err());
    assert!(rig.pedal.set_param(1, 0, 1.5).is_err());
    assert!(rig.pedal.set_param(1, 0, f32::NAN).is_err());
    assert!(rig.pedal.set_tempo(19.0).is_err());
    assert!(rig.pedal.set_tempo(241.0).is_err());
    assert!(rig.pedal.remove_block(77).is_err());
    let (drive, _) = model("Minotaur");
    assert!(rig.pedal.add_block(1, drive, None).is_err(), "taken");
    let spot = before.spots[0].id;
    assert!(rig.pedal.add_block(spot, 99999, None).is_err());
    for (block, to) in [(1, 1), (1, 77), (77, 1)] {
        assert!(rig.pedal.move_block(block, to).is_err());
    }
    assert!(rig.pedal.rename("  ").is_err());
    assert_eq!(rig.pedal.state(), before);
    for change in CHANGES {
        assert_eq!(rig.xl().asked(change), 0, "{change}");
    }
}

#[test]
fn viewing_only_changes_nothing() {
    let mut rig = Rig::with("viewing", true, |_| {});
    let state = rig.pedal.state();
    assert!(state.read_only);
    let (drive, _) = model("Minotaur");
    let spot = state.spots[0].id;
    for refused in [
        rig.pedal.select_preset(1),
        rig.pedal.select_snapshot(1),
        rig.pedal.set_enabled(1, false),
        rig.pedal.set_param(1, 0, 0.5),
        rig.pedal.set_tempo(90.0),
        rig.pedal.add_block(spot, drive, None),
        rig.pedal.change_block(1, drive, None),
        rig.pedal.delete_preset(1, "Bypassed"),
        rig.pedal.move_preset(to(1, 2), "Bypassed"),
        rig.pedal.remove_block(1),
        rig.pedal.move_block(1, spot),
        rig.pedal.set_paths(&Paths::default()),
        rig.pedal.rename("Other"),
        rig.pedal.save(),
        rig.pedal.save_as(PRESETS - 1, "Other"),
        rig.pedal.restore("any", &PRESETS_ONLY, None),
    ] {
        assert!(refused.unwrap_err().contains("look at the pedal"));
    }
    for change in CHANGES {
        assert_eq!(rig.xl().asked(change), 0, "{change}");
    }
}

#[test]
fn an_amp_and_its_cab_are_added_and_removed_as_one() {
    let mut rig = Rig::new("pair");
    let (amp, cab) = model("Brit Plexi Nrm");
    let spot = rig.pedal.state().spots[0].id;
    let epoch = rig.pedal.state().epoch;
    rig.pedal.add_block(spot, amp, cab).unwrap();
    assert!(rig.pedal.state().epoch > epoch && rig.pedal.state().edited);
    let state = rig.until("added", |s| s.blocks.len() == 8);
    let half = state
        .blocks
        .iter()
        .find(|b| b.part_of == Some(spot))
        .unwrap();
    let half = half.clone();
    assert_eq!(rig.xl().sound().slots[spot as usize].paired, cab);

    // The cab's knobs go by the same numbers as the amp's.
    let whole = rig.xl().sound().slots[spot as usize].values.clone();
    let knob = &half.params[1];
    rig.pedal.set_param(half.id, knob.id, knob.min).unwrap();
    let after = rig.xl().sound().slots[spot as usize].clone();
    assert_eq!(after.values, whole, "the amp is as it was");
    assert_eq!(after.paired_values[1], knob.min);
    let sent = rig.xl().requests.last().unwrap().clone();
    assert_eq!(sent.0, op::SET_PARAM);
    assert_eq!(sent.1.get(key::PATH).and_then(Value::as_i64), Some(1));

    assert!(rig.pedal.set_enabled(half.id, false).is_err());
    assert!(rig.pedal.remove_block(half.id).is_err());
    rig.pedal.set_enabled(spot, false).unwrap();
    let both = rig.pedal.state().blocks;
    let mut both = both.iter().filter(|b| b.id % 0x100 == spot);
    assert!(both.all(|b| !b.enabled), "the cab goes off with it");

    rig.pedal.remove_block(spot).unwrap();
    rig.until("removed", |s| s.blocks.len() == 6);
}

/// The models that are playing, in slot order.
fn chain(rig: &Rig) -> Vec<(usize, Option<u32>, Option<u32>, bool)> {
    let preset = rig.xl().sound();
    let slots = preset.slots.iter().enumerate();
    slots
        .filter(|(_, s)| s.model.is_some())
        .map(|(n, s)| (n, s.model, s.paired, s.enabled))
        .collect()
}

#[test]
fn a_block_is_moved_with_everything_it_has() {
    let mut rig = Rig::new("move");
    let state = rig.pedal.state();
    let before = chain(&rig);
    let whole: Vec<_> = state
        .blocks
        .iter()
        .filter(|b| b.part_of.is_none())
        .collect();
    // Two that are side by side on the main path.
    let (first, second) = (whole[0].clone(), whole[1].clone());
    assert_eq!((first.lane, second.lane), (0, 0));
    rig.pedal.set_tempo(90.0).unwrap();
    rig.pedal.move_block(first.id, second.id).unwrap();
    assert!(rig.pedal.state().epoch > state.epoch && rig.pedal.state().edited);
    let after = rig.settle();
    assert!(after.edited, "it is not a preset someone loaded");
    let mut expected = before.clone();
    let numbers = (expected[0].0, expected[1].0);
    expected.swap(0, 1);
    (expected[0].0, expected[1].0) = if numbers.1 == numbers.0 + 1 {
        numbers
    } else {
        (numbers.1 - 1, numbers.1)
    };
    assert_eq!(chain(&rig), expected);
    let find = |name: &str| after.blocks.iter().find(|b| b.name == name).unwrap();
    assert_eq!(find(&first.name).params, first.params);
    assert_eq!(find(&first.name).enabled, first.enabled);
    assert_eq!(rig.xl().stored[0].1, Some(fixture("full-rig")), "not saved");

    // And back again.
    let now = find(&first.name).id;
    let other = find(&second.name).id;
    rig.pedal.move_block(now, other).unwrap();
    rig.settle();
    let models = |list: Vec<(usize, Option<u32>, Option<u32>, bool)>| -> Vec<_> {
        list.into_iter().map(|(_, a, b, on)| (a, b, on)).collect()
    };
    assert_eq!(models(chain(&rig)), models(before));
}

#[test]
fn blocks_are_divided_over_two_paths_and_back() {
    let mut rig = Rig::new("paths");
    rig.pedal.set_paths(&Paths::default()).unwrap();
    let before = rig.settle();
    assert_eq!(before.fork, None);
    let whole: Vec<_> = before
        .blocks
        .iter()
        .filter(|b| b.part_of.is_none())
        .collect();
    let second = whole[2].clone();
    let paths = Paths {
        second: vec![second.id],
        split: 1,
        join: 2,
    };
    rig.pedal.set_paths(&paths).unwrap();
    let after = rig.settle();
    assert!(after.edited && after.epoch > before.epoch);
    let fork = after.fork.unwrap();
    let find = |name: &str| after.blocks.iter().find(|b| b.name == name).unwrap();
    let moved = find(&second.name);
    // In the column after the one beside it: a column holds one block.
    assert_eq!((moved.lane, moved.position), (1, fork.split + 2));
    assert_eq!(
        (&moved.params, moved.enabled),
        (&second.params, second.enabled)
    );
    assert_eq!(find(&whole[0].name).lane, 0);
    assert!(find(&whole[0].name).position < fork.split);
    assert_eq!(find(&whole[1].name).position, fork.split);
    assert!(find(&whole[3].name).position >= fork.join);
    let sound = rig.xl().sound();
    let layout = sound.layout();
    let ends = [layout.paths[0].split, layout.paths[0].join].map(Option::unwrap);
    // The pedal has a mark for this in both, by which a snapshot keeps it.
    assert!(ends.iter().all(|end| sound.junction_switchable(*end)));

    // The last one leaves the second path, so there is none any more.
    rig.pedal.set_paths(&Paths::default()).unwrap();
    let back = rig.settle();
    assert_eq!(back.fork, None);
    let names =
        |state: &State| -> Vec<String> { state.blocks.iter().map(|b| b.name.clone()).collect() };
    assert_eq!(names(&back), names(&before));
    let sound = rig.xl().sound();
    for end in ends {
        assert_eq!(sound.local_attach_of(end), Some(0));
        assert!(!sound.junction_switchable(end));
    }
}

/// The second path here has a block below the middle of the first.
#[test]
fn blocks_go_past_columns_the_other_path_uses() {
    let mut rig = Rig::new("paths-past");
    let whole = |state: &State, lane: u8| -> Vec<(u8, String)> {
        let blocks = state.blocks.iter();
        let mut blocks: Vec<_> = blocks
            .filter(|b| b.part_of.is_none() && b.lane == lane)
            .map(|b| (b.position, b.name.clone()))
            .collect();
        blocks.sort();
        blocks
    };
    rig.pedal.set_paths(&Paths::default()).unwrap();
    let state = rig.settle();
    let all = whole(&state, 0);
    // Both paths have one, and everything else comes after the join.
    let second = state.blocks.iter().find(|b| b.name == all[1].1).unwrap().id;
    let paths = Paths {
        second: vec![second],
        split: 0,
        join: 1,
    };
    rig.pedal.set_paths(&paths).unwrap();
    let state = rig.settle();
    let below = whole(&state, 1);
    assert_eq!(below[0].1, all[1].1);
    for spot in &state.spots {
        let here = state.blocks.iter().filter(|b| b.position == spot.position);
        assert_eq!(here.count(), 0, "{spot:?} is in a column of its own");
    }
    // Along the first path, from its start to the free place before the join.
    let first = state.blocks.iter().find(|b| b.name == all[0].1).unwrap();
    let fork = state.fork.unwrap();
    let mut spots = state.spots.iter();
    let spot = spots.find(|s| s.lane == 0 && s.position < fork.join && s.position > below[0].0);
    let spot = spot.expect("room between the split and the join").clone();
    rig.pedal.move_block(first.id, spot.id).unwrap();
    let after = rig.settle();
    assert_eq!(whole(&after, 1), below, "the other path stays as it is");
    assert_eq!(whole(&after, 0)[0], (spot.position, all[0].1.clone()));
    // And back.
    let start = after
        .spots
        .iter()
        .find(|s| s.lane == 0 && s.position < fork.join);
    rig.pedal.move_block(spot.id, start.unwrap().id).unwrap();
    assert_eq!(whole(&rig.settle(), 1), below);
}

#[test]
fn paths_that_cannot_be_are_not_made() {
    let mut rig = Rig::new("paths-refused");
    let state = rig.pedal.state();
    let id = state.blocks[0].id;
    for (second, split, join) in [(vec![id], 2, 1), (vec![id], 0, 8), (vec![77], 0, 1)] {
        let paths = Paths {
            second,
            split,
            join,
        };
        let error = rig.pedal.set_paths(&paths).unwrap_err();
        assert!(error.contains("cannot be divided"), "{error}");
    }
    assert_eq!(rig.xl().asked(op::WRITE_PRESET), 0);
    // Somebody changes the preset on the pedal at that moment.
    rig.xl().load(1);
    let error = rig.pedal.set_paths(&Paths::default()).unwrap_err();
    assert!(error.contains("was changing"), "{error}");
    assert_eq!(rig.xl().asked(op::WRITE_PRESET), 0);
}

#[test]
fn a_block_can_go_to_a_free_place() {
    let mut rig = Rig::new("move-free");
    let state = rig.pedal.state();
    let count = chain(&rig).len();
    let block = state.blocks[0].clone();
    for spot in &state.spots {
        let at = rig
            .pedal
            .state()
            .blocks
            .iter()
            .find(|b| b.name == block.name)
            .unwrap()
            .id;
        if !rig.pedal.state().spots.iter().any(|s| s.id == spot.id) {
            continue;
        }
        rig.pedal.move_block(at, spot.id).unwrap();
        let now = rig.settle();
        let moved = now.blocks.iter().find(|b| b.name == block.name).unwrap();
        assert_eq!((moved.id, &moved.params), (spot.id, &block.params));
        assert_eq!(chain(&rig).len(), count);
    }
}

#[test]
fn a_move_that_cannot_go_well_is_not_made() {
    let mut rig = Rig::new("move-refused");
    let state = rig.pedal.state();
    if let Some(cab) = state.blocks.iter().find(|b| b.part_of.is_some()) {
        assert!(
            rig.pedal
                .move_block(cab.id, 1)
                .unwrap_err()
                .contains("with its amp")
        );
    }
    let (first, second) = (state.blocks[0].id, state.blocks[1].id);
    // Somebody took a block out on the pedal, and it was not heard yet.
    rig.xl().place(first as usize, 1, -1);
    let refused = rig.pedal.move_block(first, second).unwrap_err();
    assert!(refused.contains("changing just then"), "{refused}");
    assert_eq!(rig.xl().asked(op::WRITE_PRESET), 0);
}

#[test]
fn a_preset_is_renamed_where_it_is_stored() {
    let mut rig = Rig::new("rename");
    rig.pedal.set_tempo(90.0).unwrap();
    rig.pedal.rename(" Bigger Rig ").unwrap();
    assert_eq!(rig.pedal.presets()[0].name, "Bigger Rig");
    assert_eq!(
        rig.xl().stored[0],
        ("Bigger Rig".into(), Some(fixture("full-rig")))
    );
    let state = rig.settle();
    assert!(state.edited, "the sound was not saved with it");
    assert_eq!(rig.pedal.presets()[0].name, "Bigger Rig");
    // Saving keeps the new name.
    rig.pedal.save().unwrap();
    assert_eq!(rig.xl().stored[0].0, "Bigger Rig");
}

#[test]
fn a_rename_that_did_not_take_is_noticed() {
    let mut rig = Rig::with("rename-lost", false, |xl| {
        xl.ignore.insert(op::RENAME_PRESET);
    });
    assert!(
        rig.pedal
            .rename("Other")
            .unwrap_err()
            .contains("did not take")
    );
    assert_eq!(rig.pedal.presets()[0].name, "Full Rig");
    // Nothing is kept in this one, so there is nothing to name.
    rig.pedal.select_preset(5).unwrap();
    rig.settle();
    assert!(
        rig.pedal
            .rename("Other")
            .unwrap_err()
            .contains("Save it first")
    );
    assert_eq!(rig.xl().asked(op::RENAME_PRESET), 1);
    rig.pedal.back_up(false).unwrap();
    assert!(
        rig.pedal
            .rename("Other")
            .unwrap_err()
            .contains("backup is being made")
    );
}

/// What is assigned to a block, or to one of its controls.
fn assigned(state: &State, block: u32, param: Option<u32>) -> Vec<Controller> {
    let about = |a: &&Assignment| (a.block, a.param) == (block, param);
    let found = state.assignments.iter().filter(about);
    found.map(|a| a.controller).collect()
}

/// The last time it was asked for this: these details of it.
fn last_asked<const N: usize>(rig: &Rig, opcode: i64, keys: [i64; N]) -> [Option<i64>; N] {
    let xl = rig.xl();
    let (_, args) = xl.requests.iter().rfind(|(o, _)| *o == opcode).unwrap();
    keys.map(|key| args.get(key).and_then(Value::as_i64))
}

#[test]
fn a_footswitch_or_midi_switches_a_block() {
    let mut rig = Rig::with("switch", false, fake::Xl::like_an_xl);
    let before = rig.pedal.state();
    assert_eq!(
        (before.assignments.len(), before.footswitches.len()),
        (0, 0)
    );
    let block = before.blocks[0].id;
    rig.pedal.assign_switch(block, Some(8)).unwrap();
    let state = rig.pedal.state();
    assert_eq!(assigned(&state, block, None), [Controller::Footswitch(8)]);
    assert_eq!(state.footswitches, [Footswitch::new(8)]);
    assert!(
        state.edited && state.epoch == before.epoch,
        "the same blocks"
    );
    // The pedal counts from 0 here.
    let asked = last_asked(&rig, op::ASSIGN_FOOTSWITCH, [key::BLOCK, key::SWITCH]);
    assert_eq!(asked, [Some(block.into()), Some(7)]);

    rig.pedal.assign_midi(block, Some(20)).unwrap();
    rig.pedal.assign_switch(block, Some(2)).unwrap();
    let state = rig.settle();
    let both = [Controller::Footswitch(2), Controller::Midi(20)];
    assert_eq!(assigned(&state, block, None), both);
    // The same again takes nothing off.
    rig.pedal.assign_switch(block, Some(2)).unwrap();
    assert_eq!(rig.xl().asked(op::UNASSIGN_FOOTSWITCH), 1);
    assert_eq!(rig.xl().asked(op::ASSIGN_FOOTSWITCH), 2);

    // Saved, it is no longer a change. It would be one after a restart otherwise.
    rig.restart();
    assert!(rig.pedal.state().edited);
    rig.pedal.save().unwrap();
    rig.restart();
    let state = rig.pedal.state();
    assert!(!state.edited);
    assert_eq!(assigned(&state, block, None), both);

    rig.pedal.assign_switch(block, None).unwrap();
    rig.pedal.assign_midi(block, None).unwrap();
    assert_eq!(rig.settle().assignments, []);
}

#[test]
fn a_control_is_moved_by_what_was_chosen() {
    let mut rig = Rig::with("control", false, fake::Xl::like_an_xl);
    let (model, cab) = model("US Double Nrm");
    let block = rig.pedal.state().blocks[0].id;
    rig.pedal.change_block(block, model, cab).unwrap();
    let state = rig.settle();
    let cab = state.blocks.iter().find(|b| b.part_of.is_some()).unwrap();
    let amp = cab.part_of.unwrap();
    for block in [amp, cab.id] {
        let numbers = [
            (Controller::Pedal(2), 2),
            (Controller::Footswitch(8), 10),
            (Controller::Midi(77), 11),
            (Controller::Snapshots, 12),
        ];
        for (controller, number) in numbers {
            rig.pedal
                .assign_control(block, 1, Some(controller))
                .unwrap();
            assert_eq!(assigned(&rig.pedal.state(), block, Some(1)), [controller]);
            let keys = [key::BLOCK, key::PATH, key::PARAM_INDEX, key::ASSIGN_FLAGS];
            let is_cab = i64::from(block == cab.id);
            let wanted = [amp.into(), is_cab, 1, number].map(Some);
            assert_eq!(last_asked(&rig, op::ASSIGN_CONTROLLER, keys), wanted);
        }
        rig.pedal.assign_control(block, 1, None).unwrap();
        assert_eq!(assigned(&rig.settle(), block, Some(1)), []);
    }
    let refused = rig.pedal.assign_control(amp, 99, None).unwrap_err();
    assert!(refused.contains("no such control"), "{refused}");
    assert!(
        rig.pedal
            .assign_control(amp, 1, Some(Controller::Pedal(3)))
            .is_err()
    );
    let refused = rig.pedal.assign_switch(cab.id, Some(1)).unwrap_err();
    assert!(refused.contains("with its amp"), "{refused}");
    assert!(rig.pedal.assign_midi(cab.id, Some(1)).is_err());
}

#[test]
fn a_control_goes_as_far_as_it_is_told() {
    let mut rig = Rig::with("travel", false, fake::Xl::like_an_xl);
    let state = rig.pedal.state();
    let (block, param) = (state.blocks.iter())
        .find_map(|b| {
            let mut params = b.params.iter();
            // One that does not simply go from 0 to 1.
            params
                .find(|p| p.min != 0.0 && p.max != 1.0)
                .map(|p| (b.id, p.clone()))
        })
        .unwrap();
    let refused = rig.pedal.set_travel(block, param.id, End::Min, param.min);
    assert!(refused.unwrap_err().contains("Nothing moves"));
    rig.pedal
        .assign_control(block, param.id, Some(Controller::Pedal(1)))
        .unwrap();
    let travel = |rig: &Rig| rig.pedal.state().assignments[0].travel.clone().unwrap();
    assert_eq!((travel(&rig).min, travel(&rig).max), (param.min, param.max));
    let at = |share: f32| param.min + share * (param.max - param.min);
    rig.pedal
        .set_travel(block, param.id, End::Min, at(0.25))
        .unwrap();
    rig.pedal
        .set_travel(block, param.id, End::Max, at(0.5))
        .unwrap();
    let ahead = travel(&rig);
    rig.settle();
    let Travel { min, max, .. } = travel(&rig);
    let near = |a: f32, b: f32| (a - b).abs() <= (param.max - param.min) / 1000.0;
    assert!(near(min, at(0.25)) && near(max, at(0.5)), "{min} {max}");
    assert!(
        near(ahead.min, min) && near(ahead.max, max),
        "shown right away"
    );
    assert!(
        rig.pedal
            .set_travel(block, param.id, End::Max, param.max * 9.0)
            .is_err()
    );
}

#[test]
fn a_footswitch_behaves_as_it_is_told() {
    let mut rig = Rig::with("behave", false, fake::Xl::like_an_xl);
    let block = rig.pedal.state().blocks[0].id;
    let wanted = Footswitch {
        number: 3,
        name: Some("Solo".into()),
        momentary: true,
        color: 8,
    };
    let refused = rig.pedal.set_footswitch(wanted.clone()).unwrap_err();
    assert!(refused.contains("nothing to do"), "{refused}");
    rig.pedal.assign_switch(block, Some(3)).unwrap();
    rig.pedal.set_footswitch(wanted.clone()).unwrap();
    assert_eq!(rig.settle().footswitches, [wanted]);
    rig.pedal.set_footswitch(Footswitch::new(3)).unwrap();
    assert_eq!(rig.settle().footswitches, [Footswitch::new(3)]);
    let too_long = Footswitch {
        name: Some("0123456789abcdefg".into()),
        ..Footswitch::new(3)
    };
    assert!(rig.pedal.set_footswitch(too_long).is_err());
}

#[test]
fn an_assignment_the_pedal_did_not_make_is_noticed() {
    let mut rig = Rig::with("not-assigned", false, fake::Xl::like_an_xl);
    let block = rig.pedal.state().blocks[0].id;
    rig.xl().ignore.insert(op::ASSIGN_FOOTSWITCH);
    let error = rig.pedal.assign_switch(block, Some(1)).unwrap_err();
    assert!(error.contains("did not make that change"), "{error}");
    assert_eq!(rig.settle().assignments, []);
    // Somebody changes the preset on the pedal at that moment.
    rig.xl().load(1);
    let error = rig.pedal.assign_switch(block, Some(1)).unwrap_err();
    assert!(error.contains("was changing"), "{error}");
}

/// The numbers of an XL would mean something else in a preset with fewer lists.
#[test]
fn a_preset_with_five_footswitches_has_no_sixth() {
    let mut rig = Rig::new("five");
    let block = rig.pedal.state().blocks[0].id;
    let error = rig.pedal.assign_switch(block, Some(6)).unwrap_err();
    assert!(error.contains("no such controller"), "{error}");
    assert_eq!(rig.xl().asked(op::ASSIGN_FOOTSWITCH), 0);
    rig.pedal
        .assign_control(block, 0, Some(Controller::Midi(9)))
        .unwrap();
    let number = last_asked(&rig, op::ASSIGN_CONTROLLER, [key::ASSIGN_FLAGS]);
    assert_eq!(number, [Some(8)]);
}

#[test]
fn a_snapshot_is_renamed() {
    let mut rig = Rig::new("snapshot-name");
    let before = rig.xl().sound();
    let epoch = rig.pedal.state().epoch;
    rig.pedal.rename_snapshot(1, " Solo ").unwrap();
    assert!(rig.pedal.state().epoch > epoch);
    let state = rig.until("renamed", |s| s.snapshots[1] == "Solo");
    assert!(state.edited);
    let after = rig.xl().sound();
    assert_eq!(after.slots, before.slots);
    let kept = |n| (after.copy_snapshot(n), before.copy_snapshot(n));
    assert_eq!(kept(0).0, kept(0).1);
    assert_eq!(rig.xl().stored[0].1, Some(fixture("full-rig")), "not saved");

    let writes = rig.xl().asked(op::WRITE_PRESET);
    let refused = rig.pedal.rename_snapshot(9, "Solo").unwrap_err();
    assert!(refused.contains("no such snapshot"), "{refused}");
    assert!(rig.pedal.rename_snapshot(0, "Eleven char").is_err());
    assert_eq!(rig.xl().asked(op::WRITE_PRESET), writes);

    // It lasts once saved, and is not taken for a change then.
    rig.settle();
    rig.pedal.save().unwrap();
    assert!(!rig.settle().edited);
}

#[test]
fn a_snapshot_is_copied_over_another() {
    let mut rig = Rig::new("snapshot-copy");
    let block = rig.pedal.state().blocks[0].id;
    rig.pedal.rename_snapshot(1, "Solo").unwrap();
    rig.until("renamed", |s| s.snapshots[1] == "Solo");
    let was_on = rig.pedal.state().blocks[0].enabled;
    // Switched just now, so perhaps not in the snapshot itself yet.
    rig.pedal.set_enabled(block, !was_on).unwrap();
    rig.pedal.copy_snapshot(0, 1).unwrap();
    let state = rig.settle();
    assert_eq!(state.snapshots[1], "Solo", "it keeps its name");
    assert_eq!(state.snapshot, 0);
    let details = rig.xl().sound().snapshot_details();
    assert_eq!(details[1].enabled[block as usize], Some(!was_on));

    // One that is not playing is copied as it is kept.
    rig.pedal.copy_snapshot(1, 2).unwrap();
    rig.settle();
    let details = rig.xl().sound().snapshot_details();
    assert_eq!(details[2].enabled, details[1].enabled);

    let writes = rig.xl().asked(op::WRITE_PRESET);
    for (from, to) in [(1, 1), (1, 0), (0, 9), (9, 1)] {
        let refused = rig.pedal.copy_snapshot(from, to).unwrap_err();
        assert!(refused.contains("another snapshot"), "{from} to {to}");
    }
    assert_eq!(rig.xl().asked(op::WRITE_PRESET), writes);
}

#[test]
fn a_full_preset_has_no_room() {
    let mut rig = Rig::new("full");
    let (drive, _) = model("Minotaur");
    for count in 7..=8 {
        let spot = rig.pedal.state().spots[0].id;
        rig.pedal.add_block(spot, drive, None).unwrap();
        rig.until("added", |s| s.blocks.len() == count);
    }
    assert!(rig.pedal.state().spots.is_empty(), "eight is the most");
}

#[test]
fn a_yes_that_did_nothing_is_caught() {
    let mut rig = Rig::new("ignored");
    let (drive, _) = model("Minotaur");
    let spot = rig.pedal.state().spots[0].id;
    rig.xl().ignore.insert(op::SET_MODEL);
    let error = rig.pedal.add_block(spot, drive, None).unwrap_err();
    assert!(error.contains("did not make that change"), "{error}");
    assert_eq!(rig.settle().blocks.len(), 6);
}

#[test]
fn a_refusal_is_explained() {
    let mut rig = Rig::new("refused");
    let (drive, _) = model("Minotaur");
    let spot = rig.pedal.state().spots[0].id;
    rig.xl().refuse.insert(op::SET_MODEL, -306);
    let error = rig.pedal.add_block(spot, drive, None).unwrap_err();
    assert!(error.contains("no processing power left"), "{error}");
    rig.xl().refuse.insert(op::SET_ENABLED, -3);
    let error = rig.pedal.set_enabled(1, false).unwrap_err();
    assert!(error.contains("refused that"), "{error}");
    assert!(rig.pedal.state().blocks[0].enabled);
    assert_eq!(rig.pedal.state().problem, None, "it is still connected");
}

#[test]
fn what_someone_does_on_the_pedal_shows_up() {
    let mut rig = Rig::new("panel");
    let epoch = rig.pedal.state().epoch;
    {
        let mut xl = rig.xl();
        xl.turn(1, false, 0, Value::F32(0.25));
        xl.announce(KNOB);
    }
    let state = rig.until("knob", |s| s.blocks[0].params[0].value == 0.25);
    assert!(state.edited);
    {
        let mut xl = rig.xl();
        xl.switch(1, false);
        xl.announce(BLOCK);
    }
    rig.until("switch", |s| !s.blocks[0].enabled);
    {
        let mut xl = rig.xl();
        xl.announce(SNAPSHOT_CHANGING);
        xl.choose_snapshot(1);
        xl.announce(SNAPSHOT_CHANGED);
    }
    let state = rig.until("snapshot", |s| s.snapshot == 1);
    assert_eq!(state.epoch, epoch, "it is the same preset");
    {
        let mut xl = rig.xl();
        xl.announce(LOADING);
        xl.load(1);
        xl.announce(LOADED);
    }
    let state = rig.until("preset", |s| s.preset == 1);
    assert!(!state.edited && state.epoch > epoch);
}

/// Change something as a phone does, so that it can be taken back.
fn change(
    rig: &mut Rig,
    turning: Option<Turning>,
    make: impl FnOnce(&mut dyn Device) -> Result<(), String>,
) {
    rig.pedal.before_change(turning);
    let outcome = make(&mut rig.pedal);
    rig.pedal.after_change(outcome.is_ok());
    outcome.unwrap();
}

#[test]
fn changes_are_taken_back_one_by_one_and_made_again() {
    let mut rig = Rig::new("undo");
    let before = rig.pedal.state();
    let original = rig.xl().sound();
    let drive = Some(Turning::Control(1, 0));
    change(&mut rig, drive, |p| p.set_param(1, 0, 0.6));
    change(&mut rig, drive, |p| p.set_param(1, 0, 0.75));
    // Before the pedal has been read again.
    change(&mut rig, None, |p| p.set_enabled(1, false));
    change(&mut rig, None, |p| p.remove_block(1));
    let state = rig.settle();
    assert!(state.edited && state.can_undo && !state.can_redo);

    rig.pedal.step(Way::Back).unwrap();
    let state = rig.settle();
    assert_eq!(state.blocks.len(), before.blocks.len());
    assert!(!state.blocks[0].enabled && state.can_redo);
    assert_eq!(state.blocks[0].params[0].value, 0.75);
    assert!(state.epoch > before.epoch, "older edits cannot land here");

    rig.pedal.step(Way::Back).unwrap();
    assert!(rig.settle().blocks[0].enabled);
    assert!(rig.pedal.state().edited, "the knob is still turned");
    rig.pedal.step(Way::Back).unwrap();
    let state = rig.settle();
    assert_eq!(state.blocks, before.blocks, "turning it was one change");
    assert!(!state.edited && !state.can_undo && state.can_redo);
    assert!(!differs(&rig.xl().sound(), &original));
    assert!(rig.pedal.step(Way::Back).is_err());

    rig.pedal.step(Way::Forth).unwrap();
    let state = rig.settle();
    assert_eq!(state.blocks[0].params[0].value, 0.75);
    assert!(state.edited && state.can_undo && state.can_redo);
    // Nothing that is stored was touched.
    for stored in [op::SAVE_PRESET, op::WRITE_SLOT_NAMED] {
        assert_eq!(rig.xl().asked(stored), 0);
    }
}

#[test]
fn a_change_made_on_the_pedal_can_be_taken_back() {
    let mut rig = Rig::new("undo-panel");
    let was = rig.pedal.state().blocks[0].params[0].value;
    change(&mut rig, Some(Turning::Tempo), |p| p.set_tempo(90.0));
    rig.settle();
    {
        let mut xl = rig.xl();
        xl.turn(1, false, 0, Value::F32(0.25));
        xl.announce(KNOB);
    }
    rig.until("knob", |s| s.blocks[0].params[0].value == 0.25);
    rig.pedal.step(Way::Back).unwrap();
    let state = rig.settle();
    assert_eq!((state.blocks[0].params[0].value, state.tempo), (was, 90.0));

    // Another snapshot is no change to take back.
    {
        let mut xl = rig.xl();
        xl.announce(SNAPSHOT_CHANGING);
        xl.choose_snapshot(1);
        xl.announce(SNAPSHOT_CHANGED);
    }
    assert!(rig.until("snapshot", |s| s.snapshot == 1).can_redo);
    {
        let mut xl = rig.xl();
        xl.announce(LOADING);
        xl.load(0);
        xl.announce(LOADED);
    }
    let state = rig.until("loaded again", |s| s.tempo == 120.0);
    assert!(!state.can_undo && !state.can_redo);
}

#[test]
fn a_step_that_does_not_work_is_noticed() {
    let mut rig = Rig::new("undo-refused");
    change(&mut rig, None, |p| p.set_enabled(1, false));
    rig.settle();
    rig.xl().refuse.insert(op::WRITE_PRESET, -3);
    assert!(rig.pedal.step(Way::Back).is_err());
    let state = rig.settle();
    assert!(state.can_undo && state.edited && !state.blocks[0].enabled);
    rig.xl().refuse.clear();
    rig.pedal.step(Way::Back).unwrap();
    assert!(rig.settle().blocks[0].enabled);

    change(&mut rig, None, |p| p.set_enabled(1, false));
    rig.pedal.select_preset(1).unwrap();
    assert!(!rig.pedal.state().can_undo, "it was another preset");
    rig.until("loaded", |s| s.preset == 1);
    assert!(rig.pedal.step(Way::Back).is_err());
}

#[test]
fn the_saved_version_is_compared_with_the_changes() {
    let mut rig = Rig::new("compare");
    let before = rig.pedal.state();
    assert!(rig.pedal.compare(true).is_err(), "nothing has changed");
    change(&mut rig, None, |p| p.set_enabled(1, false));
    change(&mut rig, None, |p| p.set_param(1, 0, 0.75));
    rig.pedal.compare(true).unwrap();
    let state = rig.settle();
    assert_eq!(state.blocks, before.blocks);
    assert!(state.comparing && state.edited && state.epoch > before.epoch);
    rig.pedal.select_snapshot(1).unwrap();
    rig.settle();
    rig.pedal.compare(false).unwrap();
    let state = rig.settle();
    assert_eq!(state.blocks[0].params[0].value, 0.75);
    assert!(!state.comparing && state.edited && state.can_undo);
    assert_eq!(state.snapshot, 1, "both are heard in the same one");
    for stored in [op::SAVE_PRESET, op::WRITE_SLOT_NAMED] {
        assert_eq!(rig.xl().asked(stored), 0);
    }
}

#[test]
fn what_is_saved_can_be_seen_beside_the_changes() {
    let mut rig = Rig::new("saved");
    let before = rig.pedal.state();
    change(&mut rig, None, |p| p.set_enabled(1, false));
    change(&mut rig, None, |p| p.set_param(1, 0, 0.75));
    let saved = rig.pedal.saved().unwrap();
    assert_eq!(saved.blocks, before.blocks);
    assert_eq!(saved.snapshots, before.snapshots);
    assert_eq!((saved.tempo, saved.fork), (before.tempo, before.fork));
    assert_eq!(saved.assignments, before.assignments);
    assert_eq!(saved.footswitches, before.footswitches);
    let state = rig.settle();
    assert!(state.edited && state.blocks != saved.blocks, "still there");

    // In another snapshot it is as saved for that one.
    let mut other = Rig::new("saved-elsewhere");
    other.pedal.select_snapshot(1).unwrap();
    let state = other.settle();
    let saved = other.pedal.saved().unwrap();
    assert_eq!(saved.blocks, state.blocks);
    assert_ne!(saved.snapshot, state.snapshot);
    for stored in [op::SAVE_PRESET, op::WRITE_PRESET, op::WRITE_SLOT_NAMED] {
        assert_eq!(rig.xl().asked(stored), 0);
    }

    other.xl().unplugged = true;
    other.until("gone", |s| s.problem.is_some());
    assert!(other.pedal.saved().is_err());
}

#[test]
fn comparing_never_loses_the_changes() {
    let mut rig = Rig::new("compare-kept");
    change(&mut rig, None, |p| p.set_param(1, 0, 0.75));
    let is_back = |state: &State| state.blocks[0].params[0].value == 0.75;

    // The pedal does not take the saved version.
    rig.xl().refuse.insert(op::WRITE_PRESET, -3);
    assert!(rig.pedal.compare(true).is_err());
    rig.xl().refuse.clear();
    let state = rig.settle();
    assert!(is_back(&state) && !state.comparing && state.edited);

    // The cable is pulled meanwhile.
    rig.pedal.compare(true).unwrap();
    rig.settle();
    rig.xl().unplugged = true;
    rig.until("gone", |s| s.problem.is_some());
    rig.xl().unplugged = false;
    let state = rig.until("back", |s| s.problem.is_none());
    assert!(!state.comparing && state.can_undo && !is_back(&state));
    rig.pedal.step(Way::Back).unwrap();
    assert!(is_back(&rig.settle()));

    // Somebody turns a knob on the pedal while the saved version plays.
    rig.pedal.compare(true).unwrap();
    rig.settle();
    {
        let mut xl = rig.xl();
        xl.turn(1, false, 0, Value::F32(0.25));
        xl.announce(KNOB);
    }
    let state = rig.until("knob", |s| s.blocks[0].params[0].value == 0.25);
    assert!(!state.comparing && state.edited);
    rig.pedal.step(Way::Back).unwrap();
    assert!(is_back(&rig.settle()));

    // The pedal says that it loaded this preset, again or only now.
    rig.pedal.compare(true).unwrap();
    rig.settle();
    rig.xl().announce(LOADING);
    rig.xl().announce(LOADED);
    let state = rig.until("loaded again", |s| !s.comparing);
    assert!(state.can_undo && !is_back(&state));
    rig.pedal.step(Way::Back).unwrap();
    assert!(is_back(&rig.settle()));

    rig.pedal.compare(true).unwrap();
    rig.pedal.select_preset(1).unwrap();
    assert!(!rig.pedal.state().comparing, "it was another preset");
}

#[test]
fn stopping_the_server_puts_the_changes_back() {
    let mut rig = Rig::new("compare-stop");
    change(&mut rig, None, |p| p.set_param(1, 0, 0.75));
    rig.settle();
    let yours = rig.xl().sound();
    rig.pedal.compare(true).unwrap();
    rig.settle();
    assert!(differs(&rig.xl().sound(), &yours));
    Engine::start(Box::new(rig.take_pedal())).stop();
    assert!(!differs(&rig.xl().sound(), &yours));
}

#[test]
fn an_edit_cannot_land_on_the_next_preset() {
    let mut rig = Rig::new("race");
    {
        let mut xl = rig.xl();
        xl.announce(LOADING);
        xl.load(1);
    }
    let error = rig.pedal.set_enabled(1, true).unwrap_err();
    assert!(error.contains("changing just then"), "{error}");
    assert_eq!(rig.xl().asked(op::SET_ENABLED), 0);
}

/// Somebody turned something on the pedal itself in the moment before. The server has not heard of it yet, as it
/// listens less often while a track plays.
#[test]
fn what_was_just_turned_on_the_pedal_is_not_lost_with_another_preset() {
    // Not everything that it can say was recorded.
    const OTHER_NEWS: i64 = 99;
    let mut rig = Rig::new("race-knob");
    let backup = backed_up(&mut rig);
    rig.xl().stored[0].1 = Some(fixture("bypassed"));
    let name = rig.xl().stored[0].0.clone();
    let _calm = rig.keep_calm();
    rig.until("connected", |s| s.problem.is_none());
    rig.settle_long();
    let engine = Engine::start(Box::new(rig.take_pedal()));
    let now = || -> serde_json::Value { serde_json::from_str(&engine.state.borrow()).unwrap() };
    let send = |command| {
        let command = serde_json::from_value(command).unwrap();
        engine.send(command).unwrap()
    };
    let asked: [(&str, &dyn Fn(bool) -> _); 5] = [
        ("switched", &|discard| {
            send(json!({ "type": "select_preset", "index": 0, "discard": discard }))
        }),
        ("deleted", &|discard| {
            send(json!({ "type": "delete_preset", "index": 0, "name": name, "discard": discard }))
        }),
        ("moved", &|discard| {
            send(
                json!({ "type": "move_preset", "from": 0, "to": 1, "name": name, "discard": discard }),
            )
        }),
        ("restored", &|discard| {
            send(json!({ "type": "restore", "backup": backup, "index": 0, "discard": discard }))
        }),
        ("imported", &|discard| {
            let sound = Sound::Exact(fixture("full-rig"));
            engine
                .import(from_file(vec![(0, "Mine", sound)]), discard)
                .unwrap()
        }),
    ];
    for (event, turned) in [(KNOB, 0.25), (OTHER_NEWS, 0.75)] {
        for (what, ask) in &asked {
            let answer = {
                let mut xl = rig.xl();
                xl.turn(1, false, 0, Value::F32(turned));
                xl.announce(event);
                ask(false)
            };
            let refusal = answer.blocking_recv().unwrap().unwrap_err();
            assert!(
                refusal.contains("unsaved") && refusal.contains(what),
                "{refusal}"
            );
            let give_up = Instant::now() + Duration::from_secs(5);
            // So the phone asks.
            while now()["edited"] != true {
                assert!(Instant::now() < give_up, "nobody was told");
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(rig.xl().sound().slots[1].values[0], turned);
            // Whoever agrees to lose it can go on.
            send(json!({ "type": "select_preset", "index": 0, "discard": true }))
                .blocking_recv()
                .unwrap()
                .unwrap();
            std::thread::sleep(Duration::from_millis(1500));
            assert_eq!(now()["edited"], false);
        }
    }
    engine.stop();
}

#[test]
fn an_announcement_that_makes_no_sense_is_stepped_over() {
    let mut rig = Rig::new("mumble");
    {
        let mut xl = rig.xl();
        xl.turn(1, false, 0, Value::F32(0.25));
        xl.mumble();
        // Lost along with it.
        xl.announce(KNOB);
    }
    assert!(rig.pedal.poll().is_ok());
    let state = rig.pedal.state();
    assert_eq!((state.problem, state.blocks.len()), (None, 6));
    let state = rig.until("knob", |s| s.blocks[0].params[0].value == 0.25);
    assert!(state.edited, "it is not like its stored copy");

    // Whatever was missed may have been about another preset.
    {
        let mut xl = rig.xl();
        xl.mumble();
        xl.load(1);
    }
    let error = rig.pedal.set_enabled(1, true).unwrap_err();
    assert!(error.contains("changing just then"), "{error}");
    assert_eq!(rig.xl().asked(op::SET_ENABLED), 0);
    let state = rig.until("preset", |s| s.preset == 1 && s.blocks.len() == 4);
    assert_eq!((state.problem, state.edited), (None, false));
    rig.pedal.set_enabled(1, true).unwrap();
}

#[test]
fn a_backup_goes_on_after_an_announcement_that_makes_no_sense() {
    let mut rig = Rig::new("mumble-backup");
    rig.pedal.back_up(false).unwrap();
    rig.until("begun", |s| {
        s.backups.as_ref().unwrap().running.is_some_and(|n| n > 0)
    });
    rig.xl().mumble();
    let backups = stopped(&mut rig);
    assert_eq!(backups.problem, None);
    assert_eq!(rig.pedal.state().problem, None);
}

#[test]
fn a_pedal_that_makes_no_sense_any_more_is_connected_to_anew() {
    let mut rig = Rig::new("mumbling");
    for _ in 0..3 {
        rig.xl().mumble();
        rig.pedal.poll().unwrap();
        assert_eq!(rig.pedal.state().problem, None);
    }
    rig.xl().mumble();
    rig.pedal.poll().unwrap();
    assert!(rig.pedal.state().problem.is_some());
    let state = rig.until("back", |s| s.problem.is_none());
    assert_eq!(state.blocks.len(), 6);
}

#[test]
fn a_busy_pedal_is_asked_again() {
    let mut rig = Rig::new("busy");
    {
        let mut xl = rig.xl();
        xl.load(1);
        xl.announce(LOADED);
        xl.refuse.insert(op::READ_PRESET, -1);
    }
    let state = rig.settle();
    assert_eq!((state.preset, state.problem), (0, None));
    rig.xl().refuse.clear();
    rig.until("answered", |s| s.preset == 1 && s.blocks.len() == 4);
}

#[test]
fn a_preset_nobody_can_read_does_not_get_in_the_way() {
    let mut rig = Rig::with("unreadable", false, |xl| {
        xl.stored[5] = ("Odd".into(), Some(b"not a preset".to_vec()));
    });
    rig.pedal.select_preset(5).unwrap();
    let state = rig.until("explained", |s| s.problem.is_some());
    assert!(state.problem.unwrap().contains("cannot read this preset"));
    assert!(rig.pedal.add_block(1, 1, None).is_err());
    rig.pedal.select_preset(0).unwrap();
    rig.until("fine again", |s| s.problem.is_none() && s.blocks.len() == 6);
}

#[test]
fn unsaved_changes_are_known_after_a_restart() {
    let mut rig = Rig::new("restart");
    rig.restart();
    assert!(!rig.pedal.state().edited);
    rig.pedal.set_param(1, 0, 0.75).unwrap();
    rig.restart();
    assert!(rig.pedal.state().edited);
}

/// Switch the pedal off and on. It begins with this slot, as it is stored.
fn off_and_on(rig: &mut Rig, slot: usize) -> State {
    rig.xl().unplugged = true;
    rig.until("off", |s| s.problem.is_some());
    {
        let mut xl = rig.xl();
        xl.load(slot);
        xl.unplugged = false;
    }
    rig.until("on again", |s| s.problem.is_none() && s.preset == slot)
}

/// Turn the first knob in the app, and wait until that is written down.
fn turn_and_wait(rig: &mut Rig, value: f32) {
    rig.pedal.set_param(1, 0, value).unwrap();
    let file = rig.folder.join(".unsaved.json");
    let before = fs::read(&file).ok();
    rig.until("written down", |_| {
        let now = fs::read(&file).ok();
        now.is_some() && now != before
    });
}

fn first_knob(state: &State) -> f32 {
    state.blocks[0].params[0].value
}

#[test]
fn unsaved_changes_come_back_after_the_pedal_was_off() {
    let mut rig = Rig::new("bring-back");
    let stored = rig.xl().stored.clone();
    assert!(rig.pedal.bring_back(true).is_err(), "there are none");
    assert!(rig.pedal.bring_back(false).is_err());
    turn_and_wait(&mut rig, 0.75);
    assert_eq!(rig.pedal.state().unsaved, None, "they are playing");

    // It starts on another one, and so does the program.
    off_and_on(&mut rig, 1);
    rig.restart();
    let state = rig.pedal.state();
    let unsaved = state.unsaved.unwrap();
    assert_eq!((unsaved.index, unsaved.name.as_str()), (0, "Full Rig"));
    assert!(!state.edited && state.preset == 1);

    // Other changes come first, also to the same preset, and take nothing away.
    rig.pedal.select_preset(0).unwrap();
    rig.until("loaded", |s| s.preset == 0);
    turn_and_wait(&mut rig, 0.1);
    assert!(rig.pedal.state().unsaved.is_some());
    assert!(rig.pedal.bring_back(true).is_err());
    rig.pedal.select_preset(1).unwrap();
    rig.until("loaded", |s| s.preset == 1);
    rig.pedal.set_enabled(1, true).unwrap();
    let error = rig.pedal.bring_back(true).unwrap_err();
    assert!(error.contains("has unsaved changes"), "{error}");
    rig.pedal.select_preset(1).unwrap();
    rig.settle();

    rig.pedal.bring_back(true).unwrap();
    let state = rig.settle();
    assert_eq!((state.preset, first_knob(&state)), (0, 0.75));
    assert!(state.edited && state.can_undo && state.unsaved.is_none());
    assert_eq!(rig.xl().stored, stored, "nothing is saved by it");

    // They are as safe as before, until they are saved.
    let state = off_and_on(&mut rig, 0);
    assert!(state.unsaved.is_some() && !state.edited);
    rig.pedal.bring_back(true).unwrap();
    rig.pedal.step(Way::Back).unwrap();
    assert!(!rig.pedal.state().edited, "back to the stored one");
    rig.pedal.step(Way::Forth).unwrap();
    rig.pedal.save().unwrap();
    rig.settle();
    assert_eq!(off_and_on(&mut rig, 0).unsaved, None);
    assert!(!rig.folder.join(".unsaved.json").exists());
}

#[test]
fn what_was_let_go_of_is_not_offered() {
    let mut rig = Rig::new("let-go");
    turn_and_wait(&mut rig, 0.75);
    rig.pedal.select_preset(1).unwrap();
    rig.settle();
    assert_eq!(off_and_on(&mut rig, 0).unsaved, None);

    // The same on the pedal itself.
    turn_and_wait(&mut rig, 0.75);
    {
        let mut xl = rig.xl();
        xl.announce(LOADING);
        xl.load(1);
        xl.announce(LOADED);
    }
    rig.until("loaded", |s| s.preset == 1);
    rig.settle();
    assert_eq!(off_and_on(&mut rig, 0).unsaved, None);
}

#[test]
fn unsaved_changes_that_do_not_fit_any_more_are_earlier_versions() {
    let mut rig = Rig::new("no-fit");
    turn_and_wait(&mut rig, 0.75);
    let changed = rig.xl().buffer.clone();
    let versions = |rig: &mut Rig| {
        let found = rig.pedal.earlier(0).unwrap();
        assert!(found.iter().all(|v| v.unsaved));
        found
            .into_iter()
            .map(|v| fs::read(rig.folder.join("before saving").join(v.id)).unwrap())
            .collect::<Vec<_>>()
    };

    // Somebody saved something else there meanwhile.
    rig.xl().stored[0].1 = Some(fixture("bypassed"));
    assert_eq!(off_and_on(&mut rig, 0).unsaved, None);
    assert_eq!(versions(&mut rig), [changed]);
    let now = chrono::Local::now().timestamp();
    let taken = rig.pedal.earlier(0).unwrap()[0].taken;
    assert!((now - 60..=now).contains(&taken), "when they were made");

    // Or does so while they are offered.
    turn_and_wait(&mut rig, 0.25);
    assert!(off_and_on(&mut rig, 1).unsaved.is_some());
    rig.xl().stored[0].1 = Some(fixture("full-rig"));
    let error = rig.pedal.bring_back(true).unwrap_err();
    assert!(error.contains("not as it was"), "{error}");
    assert_eq!(rig.pedal.state().unsaved, None);
    assert_eq!(versions(&mut rig).len(), 2);

    // Or somebody would rather leave them.
    rig.restart();
    rig.pedal.select_preset(0).unwrap();
    rig.settle();
    turn_and_wait(&mut rig, 0.5);
    assert!(off_and_on(&mut rig, 1).unsaved.is_some());
    rig.pedal.bring_back(false).unwrap();
    assert_eq!(rig.pedal.state().unsaved, None);
    assert_eq!(versions(&mut rig).len(), 3);
    assert_eq!(rig.pedal.state().preset, 1, "nothing else happens");
}

#[test]
fn a_pedal_that_stayed_on_has_its_changes_itself() {
    let mut rig = Rig::new("stayed-on");
    turn_and_wait(&mut rig, 0.75);
    rig.restart();
    assert!(rig.pedal.state().edited);
    let file = rig.folder.join(".unsaved.json");
    rig.until("the same ones", |s| s.unsaved.is_none());
    assert!(
        rig.pedal.earlier(0).unwrap().is_empty(),
        "not a second time"
    );

    // The saved version playing is no reason to forget the other one.
    rig.pedal.compare(true).unwrap();
    rig.settle();
    let kept = fs::read_to_string(&file).unwrap();
    assert!(!kept.contains(r#""now":null"#), "{kept}");
    let state = off_and_on(&mut rig, 0);
    assert!(state.unsaved.is_some());
    rig.pedal.bring_back(true).unwrap();
    assert_eq!(first_knob(&rig.settle()), 0.75);
}

/// After a panic the server cannot put them back on its way out, as it does when it is told to stop.
#[test]
fn changes_that_do_not_play_are_kept_if_the_server_breaks_down() {
    // While the saved version plays, and they were made just before that.
    let mut rig = Rig::new("broken-down");
    rig.pedal.set_param(1, 0, 0.75).unwrap();
    rig.pedal.compare(true).unwrap();
    assert!(rig.settle().comparing);
    rig.restart();
    let state = rig.settle();
    assert!(!state.edited && first_knob(&state) != 0.75);
    assert_eq!(state.unsaved.map(|u| u.index), Some(0));
    rig.pedal.bring_back(true).unwrap();
    let state = rig.settle();
    assert_eq!((state.edited, first_knob(&state)), (true, 0.75));

    // While an earlier version plays. That one is not saved either, and still plays afterwards.
    rig.pedal.save().unwrap();
    rig.settle();
    let first = rig.pedal.earlier(0).unwrap().last().unwrap().id.clone();
    rig.pedal.set_param(1, 0, 0.6).unwrap();
    hear(&mut rig, &first).unwrap();
    rig.restart();
    let state = rig.settle();
    assert!(state.edited && first_knob(&state) != 0.6);
    let versions = rig.pedal.earlier(0).unwrap();
    let kept = versions.iter().find(|version| version.unsaved).unwrap();
    hear(&mut rig, &kept.id).unwrap();
    assert_eq!(first_knob(&rig.settle()), 0.6);
}

/// Too much traffic has locked a real one up.
#[test]
fn a_refused_look_at_the_slot_is_not_repeated_at_once() {
    let mut rig = Rig::new("refused-look");
    rig.pedal.set_param(1, 0, 0.75).unwrap();
    rig.xl().refuse.insert(op::FETCH_PRESET, -1);
    // The app also looks into every slot, once.
    let looks = |rig: &Rig| {
        let xl = rig.xl();
        let is_this = |args: &Value| args.get(key::PRESET_INDEX).and_then(Value::as_i64) == Some(0);
        let looks = xl
            .requests
            .iter()
            .filter(|(o, args)| *o == op::FETCH_PRESET && is_this(args));
        looks.count()
    };
    let before = looks(&rig);
    let end = Instant::now() + Duration::from_secs(3);
    rig.until("time passes", |_| Instant::now() > end);
    let looks = looks(&rig) - before;
    assert!((1..=3).contains(&looks), "{looks}");
    rig.xl().refuse.clear();
    let file = rig.folder.join(".unsaved.json");
    rig.until("written down", |_| file.exists());
}

#[test]
fn another_server_with_the_same_folder_has_the_newest_changes() {
    let mut rig = Rig::new("two-servers");
    turn_and_wait(&mut rig, 0.25);
    rig.xl().unplugged = true;
    let mut first = rig.take_pedal();
    // The second one runs already, and waits for the pedal.
    rig.pedal.poll().unwrap();
    std::mem::swap(&mut rig.pedal, &mut first);
    rig.until("off", |s| s.problem.is_some());
    rig.xl().unplugged = false;
    rig.until("on again", |s| s.problem.is_none());
    turn_and_wait(&mut rig, 0.75);
    std::mem::swap(&mut rig.pedal, &mut first);
    drop(first);
    rig.xl().load(0);
    rig.until("offered", |s| s.unsaved.is_some());
    rig.pedal.bring_back(true).unwrap();
    assert_eq!(first_knob(&rig.settle()), 0.75);
}

#[test]
fn only_viewing_leaves_the_written_changes_alone() {
    let mut rig = Rig::new("viewing-unsaved");
    turn_and_wait(&mut rig, 0.75);
    let file = rig.folder.join(".unsaved.json");
    let written = fs::read(&file).unwrap();
    rig.xl().load(0);
    rig.view();
    assert_eq!(rig.settle().unsaved, None);
    off_and_on(&mut rig, 0);
    assert_eq!(fs::read(&file).unwrap(), written);
}

#[test]
fn newer_changes_wait_until_the_older_ones_can_be_put_away() {
    let mut rig = Rig::new("no-room");
    turn_and_wait(&mut rig, 0.75);
    assert!(off_and_on(&mut rig, 1).unsaved.is_some());
    rig.pedal.set_enabled(1, true).unwrap();
    rig.settle();
    let file = rig.folder.join(".unsaved.json");
    let has_both = |_: &State| {
        let text = fs::read_to_string(&file).unwrap();
        !text.contains(r#""now":null"#) && !text.contains(r#""earlier":null"#)
    };
    rig.until("both are written down", has_both);

    // Nothing can be put there.
    let place = rig.folder.join("before saving");
    fs::write(&place, "in the way").unwrap();
    let state = off_and_on(&mut rig, 1);
    assert_eq!(state.unsaved.map(|u| u.index), Some(0));
    assert!(has_both(&rig.settle()), "nothing is cleared");
    let error = rig.pedal.bring_back(true).unwrap_err();
    assert!(error.contains("could not be put away"), "{error}");
    assert!(rig.pedal.bring_back(false).is_err());
    assert!(has_both(&rig.settle()));

    // Now it can. The older ones play, and the newer ones are an earlier version.
    fs::remove_file(&place).unwrap();
    rig.pedal.bring_back(true).unwrap();
    assert_eq!(first_knob(&rig.settle()), 0.75);
    let versions = rig.pedal.earlier(1).unwrap();
    assert!(versions.len() == 1 && versions[0].unsaved);
}

#[test]
fn changes_that_could_not_be_written_down_are_tried_again() {
    let mut rig = Rig::new("unwritable");
    let file = rig.folder.join(".unsaved.json");
    let in_the_way = rig.folder.join(".unsaved.new");
    fs::create_dir_all(&in_the_way).unwrap();
    rig.pedal.set_param(1, 0, 0.75).unwrap();
    let end = Instant::now() + Duration::from_secs(3);
    rig.until("time passes", |_| Instant::now() > end);
    assert!(!file.exists());
    fs::remove_dir(&in_the_way).unwrap();
    rig.until("written down", |_| file.exists());
}

#[test]
fn changes_of_the_last_moment_are_not_lost() {
    let mut rig = Rig::new("last-moment");
    turn_and_wait(&mut rig, 0.25);
    rig.pedal.set_param(1, 0, 0.75).unwrap();
    rig.settle();
    assert!(off_and_on(&mut rig, 0).unsaved.is_some());
    rig.pedal.bring_back(true).unwrap();
    assert_eq!(first_knob(&rig.settle()), 0.75);
    rig.pedal.save().unwrap();
    rig.settle();
    let known = rig.pedal.earlier(0).unwrap().len();

    // Of the first one, nobody knows what it was made to.
    rig.pedal.set_param(1, 0, 0.5).unwrap();
    rig.settle();
    assert_eq!(off_and_on(&mut rig, 0).unsaved, None);
    let versions = rig.pedal.earlier(0).unwrap();
    assert_eq!(versions.len(), known + 1);
    assert_eq!(versions.iter().filter(|v| v.unsaved).count(), 1);
}

#[test]
fn a_footswitch_right_before_bringing_back_is_heard() {
    let mut rig = Rig::new("heard-in-time");
    turn_and_wait(&mut rig, 0.75);
    assert!(off_and_on(&mut rig, 1).unsaved.is_some());
    rig.settle();
    {
        let mut xl = rig.xl();
        let is_on = xl.sound().slots[1].enabled;
        xl.switch(1, !is_on);
        xl.announce(BLOCK);
    }
    let error = rig.pedal.bring_back(true).unwrap_err();
    assert!(error.contains("has unsaved changes"), "{error}");
    assert_eq!(rig.settle().preset, 1);
}

/// Seen on a real one: a preset that nobody had touched showed unsaved changes.
#[test]
fn a_change_that_makes_no_difference_is_taken_back() {
    let mut rig = Rig::new("no-change");
    for event in [BLOCK, KNOB] {
        rig.xl().announce(event);
        rig.until("announced", |s| s.edited);
        rig.until("nothing is different", |s| !s.edited);
    }

    // A knob on the pedal, there and back.
    let was = rig.xl().sound().slots[1].values[0];
    for (value, is_edited) in [(Value::F32(0.33), true), (Value::F32(was), false)] {
        let mut xl = rig.xl();
        xl.turn(1, false, 0, value);
        xl.announce(KNOB);
        drop(xl);
        rig.until("announced", |s| s.edited);
        if is_edited {
            assert!(rig.settle().edited);
        } else {
            rig.until("back where it was", |s| !s.edited);
        }
    }
}

/// Load the second preset, which has two of its four blocks off, and play a snapshot that never played. A real XL
/// was seen to leave everything as it is then. In what is stored, the blocks of such a snapshot all look on.
fn in_a_new_snapshot(name: &str) -> Rig {
    let mut rig = Rig::new(name);
    rig.pedal.select_preset(1).unwrap();
    rig.until("loaded", |s| s.preset == 1);
    rig.pedal.select_snapshot(1).unwrap();
    assert_eq!(rig.settle().snapshot, 1);
    rig
}

fn switches(blocks: &[Block]) -> Vec<bool> {
    blocks.iter().map(|b| b.enabled).collect()
}

#[test]
fn playing_a_snapshot_that_never_played_changes_nothing() {
    let mut rig = in_a_new_snapshot("new-snapshot");
    for time in ["at first", "after a restart"] {
        let state = rig.settle();
        assert!(!state.edited, "{time}");
        assert_eq!(switches(&state.blocks), [false, true, true, false]);
        assert_eq!(rig.pedal.saved().unwrap().blocks, state.blocks, "{time}");
        rig.restart();
    }
}

#[test]
fn a_change_before_or_in_a_snapshot_that_never_played_is_unsaved() {
    // Switched on before, so everything sounds as if the new snapshot had what it seems to have.
    let mut rig = Rig::new("new-snapshot-before");
    rig.pedal.select_preset(1).unwrap();
    let state = rig.until("loaded", |s| s.preset == 1);
    for block in state.blocks.iter().filter(|b| !b.enabled) {
        change(&mut rig, None, |p| p.set_enabled(block.id, true));
    }
    rig.pedal.select_snapshot(1).unwrap();
    assert_eq!(switches(&rig.settle().blocks), [true; 4]);
    rig.restart();
    assert!(rig.settle().edited, "it would be lost without a word");
    let saved = rig.pedal.saved().unwrap();
    assert_eq!(switches(&saved.blocks), [false, true, true, false]);

    let mut rig = in_a_new_snapshot("new-snapshot-in");
    let first = rig.pedal.state().blocks;
    change(&mut rig, None, |p| p.set_enabled(first[1].id, false));
    let state = rig.settle();
    assert!(state.edited && state.blocks != first);
    assert_eq!(rig.pedal.saved().unwrap().blocks, first);
    rig.pedal.compare(true).unwrap();
    assert_eq!(
        rig.settle().blocks,
        first,
        "the saved version, in this snapshot"
    );
    rig.pedal.compare(false).unwrap();
    assert_eq!(rig.settle().blocks, state.blocks);
    rig.pedal.step(Way::Back).unwrap();
    let state = rig.settle();
    assert_eq!((state.blocks, state.snapshot), (first, 1));
}

/// The list of snapshots may only have a change once its snapshot is left. So what is like the stored copy
/// but for the snapshot that plays is not the same.
#[test]
fn a_change_that_only_one_snapshot_has_is_not_taken_back() {
    let mut rig = Rig::new("one-snapshot");
    rig.pedal.select_snapshot(1).unwrap();
    rig.settle();
    let was_on = rig.xl().sound().slots[1].enabled;
    rig.pedal.set_enabled(1, !was_on).unwrap();
    rig.pedal.select_snapshot(0).unwrap();
    rig.settle();
    rig.pedal.set_enabled(1, was_on).unwrap();
    rig.pedal.save().unwrap();
    rig.settle();

    {
        let mut xl = rig.xl();
        xl.announce(SNAPSHOT_CHANGING);
        xl.choose_snapshot(1);
        xl.announce(SNAPSHOT_CHANGED);
    }
    rig.until("the other one", |s| s.snapshot == 1);
    assert!(!rig.settle().edited);
    {
        let mut xl = rig.xl();
        xl.switch(1, was_on);
        xl.announce(BLOCK);
    }
    rig.until("announced", |s| s.edited);
    assert!(rig.settle().edited);
    assert!(rig.settle().edited);
}

/// The app read it while the pedal was still filling it in, and it did not say so.
#[test]
fn a_preset_that_was_read_too_early_is_not_edited() {
    let mut rig = Rig::new("early");
    {
        let mut xl = rig.xl();
        xl.load(1);
        xl.switch(1, true);
        xl.announce(LOADED);
    }
    assert!(!rig.until("loaded", |s| s.preset == 1).edited);
    {
        let mut xl = rig.xl();
        xl.load(1);
        xl.announce(KNOB);
    }
    rig.until("announced", |s| s.edited);
    rig.until("like its stored copy", |s| !s.edited);

    // Now it is really different.
    {
        let mut xl = rig.xl();
        xl.switch(1, true);
        xl.announce(BLOCK);
    }
    assert!(rig.settle().edited);
}

#[test]
fn saving_keeps_the_old_version_first() {
    let mut rig = Rig::new("save");
    rig.pedal.set_param(1, 0, 0.75).unwrap();
    rig.pedal.save().unwrap();
    assert!(!rig.pedal.state().edited);
    assert!(!rig.settle().edited);
    let (name, stored) = rig.xl().stored[0].clone();
    assert_eq!(name, "Full Rig");
    assert_eq!(stored, Some(rig.xl().buffer.clone()));
    let kept: Vec<_> = fs::read_dir(rig.folder.join("before saving"))
        .unwrap()
        .map(|file| file.unwrap().path())
        .collect();
    assert_eq!(kept.len(), 1);
    assert_eq!(fs::read(&kept[0]).unwrap(), fixture("full-rig"));
}

/// Change what plays in the first slot, in its second snapshot, and give what the slots hold.
fn changed(rig: &mut Rig) -> Vec<(String, Option<Vec<u8>>)> {
    rig.pedal.select_snapshot(1).unwrap();
    rig.pedal.set_param(1, 0, 0.25).unwrap();
    rig.pedal.set_tempo(90.0).unwrap();
    assert!(rig.settle().edited);
    rig.xl().stored.clone()
}

/// Nothing was switched, and the changes that `changed` made keep playing.
fn still_changed(rig: &mut Rig) {
    let state = rig.settle();
    assert!(state.edited && state.preset == 0 && state.snapshot == 1);
    assert_eq!((state.tempo, state.blocks[0].params[0].value), (90.0, 0.25));
    assert_eq!(rig.xl().playing, 0);
}

#[test]
fn changes_are_saved_as_a_new_preset() {
    let mut rig = Rig::new("save-as");
    let mut wanted = changed(&mut rig);
    let before = rig.pedal.state();
    let playing = rig.xl().sound();
    let blank = PRESETS - 1;
    rig.pedal.save_as(blank, " Other ").unwrap();
    assert!(!rig.pedal.state().edited);
    let state = rig.until("the new one", |s| s.preset == blank);
    assert!(!state.edited && !state.can_undo && state.epoch > before.epoch);
    assert!(!rig.settle().edited, "nor later");
    assert_eq!(state.blocks, before.blocks);
    assert_eq!((state.tempo, state.snapshot), (90.0, 1));
    assert_eq!(rig.pedal.presets()[blank].name, "Other");

    let mut stored = rig.xl().stored.clone();
    let new = Preset::parse(&stored[blank].1.take().unwrap()).unwrap();
    assert_eq!(
        new.tone, playing.tone,
        "all of it, and not only what is heard"
    );
    wanted[blank].0 = "Other".into();
    assert_eq!(stored, wanted, "the old one is as it was, like all others");
}

/// Like any save, it is a place to come back to.
#[test]
fn stepping_through_amps_begins_anew_after_saving_a_new_preset() {
    let mut rig = Rig::new("save-as-steps");
    let block = rig.pedal.state().blocks[0].clone();
    let step = |rig: &mut Rig, name: &str| {
        let (amp, cab) = model(name);
        rig.pedal.before_change(Some(Turning::Model(block.id)));
        rig.pedal.change_block(block.id, amp, cab).unwrap();
        rig.pedal.after_change(true);
        rig.settle();
    };
    step(&mut rig, "Brit Plexi Nrm");
    let (first, _) = model(&block.name);
    assert!(rig.pedal.began_with(block.id, first));
    rig.pedal.save_as(PRESETS - 1, "Other").unwrap();
    rig.settle();
    assert!(!rig.pedal.began_with(block.id, first));
    step(&mut rig, "Brit 2204");
    rig.pedal.step(Way::Back).unwrap();
    let state = rig.settle();
    assert_eq!(state.blocks[0].name, "Brit Plexi Nrm");
    assert!(!state.can_undo && !state.edited && state.preset == PRESETS - 1);
}

/// They are saved then, so they are not offered after the pedal was off. Older ones still are.
#[test]
fn changes_that_became_a_new_preset_are_not_offered_again() {
    let mut rig = Rig::new("save-as-notebook");
    turn_and_wait(&mut rig, 0.75);
    assert!(off_and_on(&mut rig, 1).unsaved.is_some());
    turn_and_wait(&mut rig, 0.5);
    let blank = PRESETS - 1;
    rig.pedal.save_as(blank, "Other").unwrap();
    let state = rig.settle();
    assert!(state.preset == blank && !state.edited);
    assert_eq!(state.unsaved.map(|u| u.index), Some(0));

    let state = off_and_on(&mut rig, blank);
    assert_eq!(first_knob(&state), 0.5);
    assert_eq!(state.unsaved.map(|u| u.index), Some(0));
    assert_eq!(rig.pedal.earlier(1).unwrap().len(), 0);
    rig.pedal.bring_back(true).unwrap();
    assert_eq!(first_knob(&rig.settle()), 0.75);
}

#[test]
fn a_new_preset_never_replaces_a_sound() {
    let mut rig = Rig::new("save-as-over");
    let blank = PRESETS - 1;
    rig.xl().stored[blank].1 = Some(fixture("bypassed"));
    let before = changed(&mut rig);
    for (to, name, why) in [
        (blank, "Other", "There is a sound in 32D"),
        (1, "Other", "There is a sound in 01B"),
        (blank - 1, "New Preset ", "Choose another name"),
        (blank - 1, " ", "needs a name"),
    ] {
        let error = rig.pedal.save_as(to, name).unwrap_err();
        assert!(error.contains(why), "{error}");
    }
    assert_eq!(rig.xl().asked(op::WRITE_SLOT_NAMED), 0);
    assert_eq!(rig.xl().stored, before);

    // Nor while the slots are being read or written.
    rig.pedal.back_up(false).unwrap();
    let error = rig.pedal.save_as(blank - 1, "Other").unwrap_err();
    assert!(error.contains("A backup is being made"), "{error}");
    rig.until("made", |s| s.backups.as_ref().unwrap().running.is_none());
    let id = made(&mut rig, false);
    rig.pedal.restore(&id, &PRESETS_ONLY, Some(1)).unwrap();
    assert!(rig.pedal.save_as(blank - 1, "Other").is_err());
    stopped(&mut rig);
    assert_eq!(rig.xl().asked(op::WRITE_SLOT_NAMED), 0);
    still_changed(&mut rig);
}

/// What was just stored is without a change in a snapshot that does not play.
fn lose_a_change(xl: &mut fake::Xl) {
    lose_in(xl, PRESETS - 1, 0);
}

fn lose_in(xl: &mut fake::Xl, slot: usize, snapshot: usize) {
    let stored = &mut xl.stored[slot].1;
    let mut preset = Preset::parse(stored.as_ref().unwrap()).unwrap();
    let Some(Value::Array(snapshots)) = preset.tone.at_mut(&[10, 10]) else {
        panic!("a preset has snapshots")
    };
    let Some(Value::Array(states)) = snapshots[snapshot].at_mut(&[3]) else {
        panic!("a snapshot has blocks")
    };
    let Value::Array(state) = &mut states[1] else {
        panic!("a block is on or off")
    };
    state[1] = Value::Bool(state[1] != Value::Bool(true));
    *stored = Some(preset.encode());
}

#[test]
fn a_new_preset_that_is_not_right_is_not_switched_to() {
    type Fault = fn(&mut fake::Xl);
    let blank = PRESETS - 1;
    let faults: [(&str, Fault, &str); 5] = [
        (
            "other-snapshot",
            |xl| xl.meanwhile = Some(("lose", Box::new(lose_a_change))),
            "32D does not match",
        ),
        (
            "nothing",
            |xl| {
                xl.ignore.insert(op::WRITE_SLOT_NAMED);
            },
            "32D does not match",
        ),
        (
            "refused",
            |xl| {
                xl.refuse.insert(op::WRITE_SLOT_NAMED, -1);
            },
            "refused",
        ),
        ("unnamed", |xl| xl.forget_names = true, "32D does not match"),
        (
            "other-sound",
            |xl| xl.loads_otherwise = true,
            "sounds different",
        ),
    ];
    for (name, fault, why) in faults {
        let mut rig = Rig::new(&format!("save-as-{name}"));
        let before = changed(&mut rig);
        fault(&mut rig.xl());
        let error = rig.pedal.save_as(blank, "Other").unwrap_err();
        assert!(error.contains(why), "{name}: {error}");
        still_changed(&mut rig);
        assert_eq!(rig.xl().stored[..blank], before[..blank], "{name}");
        let is_called = rig.xl().stored[blank].0.clone();
        assert_eq!(rig.pedal.presets()[blank].name, is_called, "{name}");
    }
}

/// The one that plays may be all the same, and the changes in the other one still count.
#[test]
fn a_change_in_another_snapshot_stays_unsaved_if_the_new_preset_is_not_right() {
    let mut rig = Rig::new("save-as-hidden");
    rig.pedal.select_snapshot(1).unwrap();
    rig.settle();
    let was_on = rig.xl().sound().slots[1].enabled;
    rig.pedal.set_enabled(1, !was_on).unwrap();
    rig.settle();
    rig.pedal.select_snapshot(0).unwrap();
    assert!(rig.settle().edited);
    let changed = rig.xl().sound();
    rig.xl().loads_otherwise = true;
    let error = rig.pedal.save_as(PRESETS - 1, "Other").unwrap_err();
    assert!(error.contains("sounds different"), "{error}");
    let state = rig.settle();
    assert!(state.edited && state.preset == 0);
    assert_eq!(rig.xl().sound().tone, changed.tone);

    // Without that trouble the new one has it too.
    rig.xl().loads_otherwise = false;
    rig.pedal.save_as(PRESETS - 2, "Another").unwrap();
    assert!(!rig.settle().edited);
    assert_eq!(rig.xl().sound().tone, changed.tone);
}

/// Loading the new one would lose what somebody does while it is written.
#[test]
fn a_knob_turned_while_a_new_preset_is_saved_is_not_lost() {
    let mut rig = Rig::new("save-as-knob");
    changed(&mut rig);
    let turn = |xl: &mut fake::Xl| xl.turn(1, false, 1, Value::F32(0.125));
    rig.xl().meanwhile = Some(("turn", Box::new(turn)));
    let error = rig.pedal.save_as(PRESETS - 1, "Other").unwrap_err();
    assert!(error.contains("without what was just changed"), "{error}");
    still_changed(&mut rig);
    assert_eq!(rig.pedal.state().blocks[0].params[1].value, 0.125);
    assert_eq!(rig.pedal.presets()[PRESETS - 1].name, "Other");
}

#[test]
fn nothing_is_saved_if_the_old_version_cannot_be_kept() {
    let mut rig = Rig::new("nowhere");
    // A file where the folder should go.
    fs::write(&rig.folder, "in the way").unwrap();
    rig.pedal.set_param(1, 0, 0.75).unwrap();
    let error = rig.pedal.save().unwrap_err();
    fs::remove_file(&rig.folder).unwrap();
    assert!(error.starts_with("Not saved"), "{error}");
    assert!(rig.pedal.state().edited);
    assert_eq!(rig.xl().asked(op::SAVE_PRESET), 0);
}

#[test]
fn a_save_that_did_not_take_is_noticed() {
    let mut rig = Rig::new("lost-save");
    rig.pedal.set_param(1, 0, 0.75).unwrap();
    rig.xl().ignore.insert(op::SAVE_PRESET);
    let error = rig.pedal.save().unwrap_err();
    assert!(error.contains("does not match"), "{error}");
    assert!(rig.pedal.state().edited);
}

#[test]
fn what_is_lost_in_another_snapshot_is_noticed_after_saving_and_restoring() {
    let mut rig = Rig::new("lost-elsewhere");
    for snapshot in [1, 0] {
        rig.pedal.select_snapshot(snapshot).unwrap();
        rig.settle();
    }
    let lose = || -> Option<(&'static str, fake::Act)> {
        Some(("lose", Box::new(|xl| lose_in(xl, 0, 1))))
    };
    rig.xl().meanwhile = lose();
    let error = rig.pedal.save().unwrap_err();
    assert!(error.contains("does not match"), "{error}");
    assert!(rig.pedal.state().edited && rig.settle_long().edited);
    // What the slot had before is no longer there, so turning a knob back to it changes nothing.
    let was = first_knob(&rig.pedal.state());
    for value in [0.1, was] {
        rig.pedal.set_param(1, 0, value).unwrap();
        assert!(rig.settle_long().edited);
    }

    rig.pedal.save().unwrap();
    let backup = backed_up(&mut rig);
    rig.xl().stored[0].1 = Some(fixture("bypassed"));
    rig.xl().meanwhile = lose();
    rig.pedal.restore(&backup, &PRESETS_ONLY, Some(0)).unwrap();
    let problem = stopped(&mut rig).problem.unwrap();
    assert!(
        problem.contains("01A does not match the backup"),
        "{problem}"
    );
}

#[test]
fn a_preset_of_older_firmware_can_be_compared_and_put_back() {
    let mut rig = Rig::new("older-compared");
    let backup = backed_up(&mut rig);
    rig.xl().rewrites = true;
    rig.pedal.select_preset(0).unwrap();
    rig.settle();
    rig.pedal.set_param(1, 0, 0.75).unwrap();
    rig.settle();
    for is_saved in [true, false] {
        rig.pedal.compare(is_saved).unwrap();
        rig.settle();
    }
    rig.pedal.save().unwrap();
    rig.settle();
    let id = rig.pedal.earlier(0).unwrap()[0].id.clone();
    hear(&mut rig, &id).unwrap();
    rig.settle();
    rig.pedal.step(Way::Back).unwrap();
    assert_eq!(first_knob(&rig.settle()), 0.75);
    rig.pedal.restore(&backup, &PRESETS_ONLY, Some(0)).unwrap();
    assert_eq!(stopped(&mut rig).problem, None);
}

#[test]
fn a_backup_holds_every_preset() {
    let mut rig = Rig::new("backup");
    assert_eq!(rig.pedal.state().backups.unwrap().latest, None);
    rig.pedal.back_up(false).unwrap();
    assert_eq!(rig.pedal.state().backups.unwrap().running, Some(0));
    assert!(rig.pedal.back_up(false).is_err(), "one at a time");
    assert!(rig.pedal.save().is_err(), "it would change underneath");
    rig.until("half way", |s| {
        s.backups.as_ref().unwrap().running >= Some(50)
    });
    let state = rig.until("done", |s| s.backups.as_ref().unwrap().running.is_none());
    let backups = state.backups.unwrap();
    assert_eq!(backups.problem, None);
    let (folder, contents) = firewalker::backup::Library::new(rig.folder.clone())
        .latest()
        .unwrap();
    assert_eq!(backups.latest, Some(contents.taken));
    assert_eq!(contents.presets.len(), PRESETS);
    for (entry, (name, bytes)) in contents.presets.iter().zip(&rig.xl().stored) {
        let kept = entry
            .file
            .as_ref()
            .map(|f| fs::read(folder.join(f)).unwrap());
        assert_eq!((&entry.name, &kept), (name, bytes), "{}", entry.label);
    }
    for change in CHANGES {
        assert_eq!(rig.xl().asked(change), 0, "{change}");
    }
    rig.restart();
    assert_eq!(rig.pedal.state().backups.unwrap().latest, backups.latest);
}

#[test]
fn a_backup_that_went_wrong_leaves_nothing_behind() {
    type Trouble = fn(&mut fake::Xl);
    let troubles: [(&str, Trouble, &str); 4] = [
        (
            "changed",
            |xl| xl.stored[0].1 = Some(fixture("bypassed")),
            "01A changed while",
        ),
        (
            "renamed",
            |xl| xl.stored[1].0 = "Another".into(),
            "renamed during",
        ),
        (
            "refused",
            |xl| {
                xl.refuse.insert(op::FETCH_PRESET, -1);
            },
            "refused to be read",
        ),
        ("unplugged", |xl| xl.unplugged = true, "connection"),
    ];
    for (name, trouble, expected) in troubles {
        // Other tests have a pedal that is unplugged, too, and each needs a folder of its own.
        let mut rig = Rig::new(&format!("backup-{name}"));
        rig.pedal.back_up(false).unwrap();
        rig.until("half way", |s| {
            s.backups.as_ref().unwrap().running >= Some(50)
        });
        trouble(&mut rig.xl());
        let state = rig.until(name, |s| s.backups.as_ref().unwrap().running.is_none());
        let problem = state.backups.unwrap().problem.unwrap();
        assert!(problem.contains(expected), "{name}: {problem}");
        assert_eq!(fs::read_dir(&rig.folder).unwrap().count(), 0, "{name}");
    }
}

/// How many automatic backups there are.
fn automatic(rig: &Rig) -> usize {
    library(rig).list().iter().filter(|b| b.automatic).count()
}

/// Leave the pedal alone for long enough, until everything was read.
fn leave_alone(rig: &mut Rig) {
    let coming = rig.folder.join(".automatic");
    rig.pedal.pause = Duration::ZERO;
    rig.until("it begins", |_| coming.exists());
    rig.until("it is done", |_| !coming.exists());
}

/// Give the app time to look into every slot without a name.
fn look_everywhere(rig: &mut Rig) {
    for _ in 0..PRESETS + 10 {
        rig.pedal.poll().unwrap();
    }
}

#[test]
fn old_backups_go_but_never_the_one_being_restored() {
    let mut rig = Rig::new("at-most");
    rig.settle();
    let copy = |rig: &Rig, kind| {
        let mut backup = library(rig).begin("HX Stomp XL", kind).unwrap();
        backup.add(5, "Lead", Some(b"one")).unwrap();
        backup.finish().unwrap();
    };
    copy(&rig, Kind::Replaced);
    copy(&rig, Kind::Full);
    copy(&rig, Kind::Replaced);
    rig.settle();
    assert_eq!(library(&rig).list().len(), 3, "all, unless somebody chose");
    let before = rig.pedal.state().backups.unwrap().version;
    library(&rig).keep_at_most(Some(2)).unwrap();
    rig.restart();
    rig.settle();
    let left: Vec<_> = library(&rig).list().iter().map(|b| b.replaced).collect();
    assert_eq!(
        left.iter().filter(|replaced| !**replaced).count(),
        1,
        "the full one stays"
    );
    assert_eq!(left.len(), 2);
    assert_ne!(
        rig.pedal.state().backups.unwrap().version,
        before,
        "phones list them again"
    );
}

#[test]
fn a_backup_is_made_by_itself_once_a_day() {
    let mut rig = Rig::new("automatic");
    rig.settle();
    assert_eq!(automatic(&rig), 0, "not while it is being used");
    leave_alone(&mut rig);
    let backups = rig.pedal.state().backups.unwrap();
    let [made] = &library(&rig).list()[..] else {
        panic!("there is not just one");
    };
    assert!(made.automatic && made.full);
    assert_eq!(made.slots.len(), PRESETS);
    assert_eq!(backups.latest, Some(made.taken));
    assert_eq!((backups.running, backups.problem), (None, None));
    assert!(made.id.ends_with("automatic"), "{}", made.id);
    assert!(!rig.folder.join(".automatic").exists());
    for change in CHANGES {
        assert_eq!(rig.xl().asked(change), 0, "{change}");
    }

    // Not again on the same day.
    look_everywhere(&mut rig);
    let read = rig.xl().asked(op::FETCH_PRESET);
    rig.settle();
    assert_eq!(rig.xl().asked(op::FETCH_PRESET), read);

    // The next one has nothing new, so it is not kept.
    rig.restart();
    leave_alone(&mut rig);
    assert!(rig.xl().asked(op::FETCH_PRESET) > read, "it did look");
    assert_eq!(automatic(&rig), 1);
    assert!(!rig.folder.join(".automatic").exists());
    let backups = rig.pedal.state().backups.unwrap();
    assert!(backups.checked >= backups.latest, "the app can say so");

    // Then somebody gave a preset another name.
    rig.xl().stored[1].0 = "Another".into();
    rig.restart();
    leave_alone(&mut rig);
    assert_eq!(automatic(&rig), 2);
}

#[test]
fn an_automatic_backup_waits_longer_once_somebody_may_be_playing() {
    let mut rig = Rig::new("automatic-later");
    rig.pedal.warm_up = Duration::ZERO;
    rig.pedal.pause = Duration::ZERO;
    rig.settle();
    let coming = rig.folder.join(".automatic");
    assert!(
        !coming.exists() && automatic(&rig) == 0,
        "a pause is not enough"
    );
    rig.pedal.quiet = Duration::ZERO;
    rig.until("it begins", |_| coming.exists());
}

/// Each read costs a Raspberry Pi 3 some of the sound that is recorded.
#[test]
fn while_it_should_be_calm_only_what_somebody_wants_is_read() {
    let mut rig = Rig::new("calm-reads");
    let kept = rig.keep_calm();
    rig.pedal.pause = Duration::ZERO;
    rig.until("connected", |s| s.problem.is_none());
    let coming = rig.folder.join(".automatic");
    let read = rig.xl().asked(op::FETCH_PRESET);
    rig.pedal.keep_responses().unwrap();
    look_everywhere(&mut rig);
    let more = rig.xl().asked(op::FETCH_PRESET) - read;
    assert!(
        more <= 1,
        "{more} slots were looked at, not only what plays"
    );
    assert_eq!(rig.xl().asked(op::IR_SAMPLES), 0, "no IR is copied");
    assert!(!coming.exists(), "no backup begins by itself");

    // All of it goes on afterwards, and waits again the next time.
    drop(kept);
    rig.until("a backup begins", |_| coming.exists());
    let kept = rig.keep_calm();
    let read = rig.xl().asked(op::FETCH_PRESET);
    rig.settle();
    assert_eq!(rig.xl().asked(op::FETCH_PRESET), read, "it waits");
    assert!(coming.exists());
    drop(kept);
    rig.until("the backup is done", |_| !coming.exists());
    assert_eq!(automatic(&rig), 1);

    // Somebody waits for this one.
    let _kept = rig.keep_calm();
    rig.pedal.back_up(false).unwrap();
    rig.until("it is made", |s| {
        s.backups.as_ref().unwrap().running.is_none()
    });
    assert_eq!(library(&rig).list().len(), 2);
}

#[test]
fn the_pedal_is_greeted_less_often_while_it_should_be_calm() {
    let mut rig = Rig::new("calm-greetings");
    let kept = rig.keep_calm();
    rig.until("connected", |s| s.problem.is_none());
    // Each time on all three channels.
    let mut greeted = |seconds: f32| {
        let before = rig.xl().greeted;
        let end = Instant::now() + Duration::from_secs_f32(seconds);
        rig.until("time passes", |_| Instant::now() > end);
        (rig.xl().greeted - before) / 3
    };
    let calm = greeted(3.5);
    assert!(calm <= 2, "{calm} times");
    drop(kept);
    let usual = greeted(2.0);
    assert!(usual >= 2, "{usual} times");
}

#[test]
fn a_backup_that_fails_at_once_is_over_for_whoever_waits() {
    let mut rig = Rig::new("asked-failed");
    rig.settle();
    let backups = |rig: &Rig| rig.pedal.state().backups.unwrap();
    let before = backups(&rig).version;
    rig.xl().refuse.insert(op::FETCH_PRESET, -3);
    rig.pedal.back_up(false).unwrap();
    rig.until("it is over", |s| {
        s.backups.as_ref().unwrap().running.is_none()
    });
    rig.xl().refuse.clear();
    let after = backups(&rig);
    assert!(after.problem.unwrap().contains("not finished"));
    assert!(after.version > before, "an app may never hear that it ran");
}

#[test]
fn an_automatic_backup_that_fails_worries_nobody() {
    let mut rig = Rig::new("automatic-failed");
    rig.settle();
    rig.pedal.pause = Duration::ZERO;
    let coming = rig.folder.join(".automatic");
    rig.until("it begins", |_| coming.exists());
    rig.pedal.pause = Duration::from_mins(1);
    rig.xl().refuse.insert(op::FETCH_PRESET, -3);
    rig.until("it is given up", |_| !coming.exists());
    rig.xl().refuse.clear();
    assert_eq!(rig.pedal.state().backups.unwrap().problem, None);
    leave_alone(&mut rig);
    assert_eq!(automatic(&rig), 1, "it is tried again");
}

#[test]
fn somebody_is_told_when_backups_have_stopped() {
    let mut rig = Rig::new("automatic-stopped");
    rig.settle();
    let stopped = |rig: &Rig| rig.pedal.state().backups.unwrap().stopped;
    assert_eq!(stopped(&rig), None, "it had no chance yet");
    rig.pedal.patience = Duration::ZERO;
    rig.until("it is said", |s| {
        s.backups.as_ref().unwrap().stopped.is_some()
    });
    assert!(stopped(&rig).unwrap().contains("never left alone"));

    // With a reason, if there is one. Once or twice does not count.
    rig.pedal.patience = Duration::from_hours(1);
    let coming = rig.folder.join(".automatic");
    for time in 1..=3 {
        rig.pedal.pause = Duration::ZERO;
        rig.until("it begins", |_| coming.exists());
        rig.pedal.pause = Duration::from_mins(1);
        rig.xl().refuse.insert(op::FETCH_PRESET, -3);
        rig.until("it is given up", |_| !coming.exists());
        rig.xl().refuse.clear();
        rig.settle();
        assert_eq!(stopped(&rig).is_some(), time == 3, "{time}");
    }
    assert!(stopped(&rig).unwrap().contains("refused"));

    leave_alone(&mut rig);
    rig.settle();
    assert_eq!(stopped(&rig), None, "there is one again");
    // Finding nothing new is as good, also after a restart.
    rig.restart();
    rig.pedal.pause = Duration::ZERO;
    let state = rig.until("nothing is new", |s| {
        s.backups.as_ref().unwrap().checked.is_some()
    });
    let checked = state.backups.unwrap().checked;
    rig.restart();
    // The file has the time from just before, which can be the second before.
    let kept = rig.pedal.state().backups.unwrap().checked;
    assert!(kept >= checked.map(|time| time - 1), "{kept:?} {checked:?}");
}

#[test]
fn an_automatic_backup_gives_way() {
    type Use = fn(&mut Rig);
    let uses: [(&str, Use); 5] = [
        ("turned", |rig| rig.pedal.set_param(1, 0, 0.75).unwrap()),
        ("renamed", |rig| rig.pedal.rename("Mine").unwrap()),
        ("on-the-pedal", |rig| rig.xl().announce(KNOB)),
        ("unplugged", |rig| rig.xl().unplugged = true),
        ("asked", |rig| rig.pedal.back_up(false).unwrap()),
    ];
    for (name, act) in uses {
        let mut rig = Rig::new(&format!("way-{name}"));
        rig.settle();
        rig.pedal.pause = Duration::ZERO;
        let coming = rig.folder.join(".automatic");
        rig.until("it begins", |_| coming.exists());
        let state = rig.pedal.state().backups.unwrap();
        assert_eq!(state.running, None, "nobody has to wait for it");
        rig.pedal.pause = Duration::from_mins(1);
        act(&mut rig);
        rig.settle();
        assert!(!coming.exists(), "{name}");
        assert_eq!(automatic(&rig), 0, "{name}");
        assert_eq!(rig.pedal.state().backups.unwrap().problem, None, "{name}");
    }
}

/// Make a backup, and give the name of its folder.
fn backed_up(rig: &mut Rig) -> String {
    made(rig, false)
}

fn made(rig: &mut Rig, full: bool) -> String {
    let before = rig.pedal.state().backups.unwrap().version;
    rig.pedal.back_up(full).unwrap();
    rig.until("backed up", |s| {
        s.backups.as_ref().unwrap().version > before
    });
    // The newest of its kind: others can be from the same second.
    let mut list = library(rig).list().into_iter();
    list.find(|b| !b.replaced && b.full == full).unwrap().id
}

fn library(rig: &Rig) -> firewalker::backup::Library {
    firewalker::backup::Library::new(rig.folder.clone())
}

fn stopped(rig: &mut Rig) -> firewalker::device::Backups {
    let state = rig.until("it stops", |s| {
        s.backups.as_ref().unwrap().restoring.is_none()
    });
    state.backups.unwrap()
}

#[test]
fn an_earlier_version_is_put_back_and_can_be_undone() {
    let mut rig = Rig::new("versions");
    let first = rig.xl().stored.clone();
    assert_eq!(rig.pedal.earlier(0).unwrap(), []);
    for value in [0.75, 0.25] {
        rig.pedal.set_param(1, 0, value).unwrap();
        rig.settle();
        rig.pedal.save().unwrap();
        rig.settle();
    }
    let last = rig.xl().stored.clone();
    let versions = rig.pedal.earlier(0).unwrap();
    assert_eq!(versions.len(), 2, "the first, and the one with 0.75");
    assert!(versions.iter().all(|v| v.name == first[0].0));
    assert_eq!(rig.pedal.earlier(1).unwrap(), [], "another slot");

    let presets = [Part::Presets];
    let oldest = &versions[1].id;
    rig.pedal.restore(oldest, &presets, Some(0)).unwrap();
    let backups = stopped(&mut rig);
    assert_eq!(backups.problem, None);
    let said = backups.restored.unwrap();
    assert!(said.starts_with("1 preset was restored"), "{said}");
    assert_eq!(rig.xl().stored, first, "and nothing else is different");

    // What was replaced is a version now.
    let versions = rig.pedal.earlier(0).unwrap();
    let id = &versions[0].id;
    rig.pedal.restore(id, &presets, Some(0)).unwrap();
    assert_eq!(stopped(&mut rig).problem, None);
    assert_eq!(rig.xl().stored, last);

    // It belongs to one slot only.
    assert!(rig.pedal.restore(oldest, &presets, Some(1)).is_err());
    assert!(rig.pedal.restore(oldest, &presets, None).is_err());
    assert!(rig.pedal.earlier(PRESETS).is_err());
}

/// Hearing the oldest one first keeps what was playing, which is one too many then.
#[test]
fn a_version_that_somebody_hears_does_not_go_meanwhile() {
    let mut rig = Rig::new("versions-limit");
    library(&rig).limit_versions(Some(2)).unwrap();
    for value in [0.75, 0.25, 0.5, 0.6] {
        rig.pedal.set_param(1, 0, value).unwrap();
        rig.settle();
        rig.pedal.save().unwrap();
        rig.settle();
    }
    let versions = rig.pedal.earlier(0).unwrap();
    assert_eq!(versions.len(), 2, "the oldest went with each new one");
    let oldest = versions[1].id.clone();
    rig.pedal.set_param(1, 0, 0.9).unwrap();
    rig.settle();
    rig.pedal.hear_version(&oldest).unwrap();
    rig.until("it plays", |s| s.version.as_ref() == Some(&oldest));
    rig.settle();
    let versions = rig.pedal.earlier(0).unwrap();
    assert!(versions.iter().any(|v| v.id == oldest), "{versions:?}");
    // It is saved nowhere else, so it is kept once more when somebody leaves it.
    let heard = first_knob(&rig.pedal.state());
    rig.pedal.keep_dropped();
    rig.pedal.select_preset(1).unwrap();
    rig.settle();
    let versions = rig.pedal.earlier(0).unwrap();
    assert_eq!(versions.len(), 2);
    assert!(versions.iter().all(|v| v.id != oldest));
    let copy = library(&rig).read_copy(&versions[0].id, 0, &[]);
    let copy = Preset::parse(&copy.unwrap().unwrap().bytes.unwrap()).unwrap();
    assert!((copy.slots[1].values[0] - heard).abs() < 0.001);
}

/// The one that plays is loaded again then, which the pedal may announce right away, late or never.
#[test]
fn undoing_a_restore_takes_back_just_that() {
    let mut rig = Rig::new("restore-undo");
    let backup = backed_up(&mut rig);
    for (value, late) in [
        (0.75, vec![]),
        (0.25, vec![LOADED]),
        (0.5, vec![LOADING, LOADED]),
    ] {
        rig.pedal.set_param(1, 0, value).unwrap();
        rig.settle();
        rig.pedal.save().unwrap();
        rig.settle();
        change(&mut rig, None, |p| p.set_tempo(90.0));
        change(&mut rig, None, |p| p.set_enabled(1, false));
        let before = rig.settle();
        let playing = rig.xl().sound();

        rig.pedal.restore(&backup, &PRESETS_ONLY, Some(0)).unwrap();
        assert_eq!(stopped(&mut rig).problem, None);
        for event in late {
            rig.xl().announce(event);
            rig.pedal.poll().unwrap();
        }
        let restored = rig.settle();
        assert_ne!(first_knob(&restored), value);
        assert!(!restored.edited && restored.can_undo && !restored.can_redo);

        rig.pedal.step(Way::Back).unwrap();
        let state = rig.settle();
        assert!(state.blocks == before.blocks && state.tempo == 90.0);
        assert!(!differs(&rig.xl().sound(), &playing));
        assert!(
            state.edited && state.can_redo,
            "its slot has the restored one"
        );
        // The change before that is a step of its own, and unsaved too.
        rig.pedal.step(Way::Back).unwrap();
        let state = rig.settle();
        assert!(state.blocks[0].enabled && state.edited && state.tempo == 90.0);
        rig.pedal.step(Way::Forth).unwrap();
        rig.settle();
        rig.pedal.step(Way::Forth).unwrap();
        let state = rig.settle();
        assert_eq!(state.blocks, restored.blocks);
        assert!(!state.edited && !state.can_redo);
        rig.pedal.select_preset(0).unwrap();
        rig.settle();
    }
}

/// Undoing never brings back the saved version that was only listened to, nor what sounds the same.
#[test]
fn undoing_a_restore_goes_back_to_what_was_somebodys_own() {
    let mut rig = Rig::new("restore-undo-own");
    let backup = backed_up(&mut rig);
    rig.pedal.set_param(1, 0, 0.75).unwrap();
    rig.settle();
    rig.pedal.save().unwrap();
    rig.settle();
    change(&mut rig, None, |p| p.set_tempo(90.0));
    rig.settle();
    rig.pedal.compare(true).unwrap();
    assert!(rig.settle().comparing);
    rig.pedal.restore(&backup, &PRESETS_ONLY, Some(0)).unwrap();
    assert_eq!(stopped(&mut rig).problem, None);
    let state = rig.settle();
    assert!(!state.comparing && !state.edited);
    rig.pedal.step(Way::Back).unwrap();
    let state = rig.settle();
    assert_eq!((first_knob(&state), state.tempo), (0.75, 90.0));
    rig.pedal.save().unwrap();
    rig.settle();

    // It was heard first, so putting it back changes nothing that can be heard.
    hear(&mut rig, &backup).unwrap();
    let heard = rig.settle();
    assert_ne!(first_knob(&heard), 0.75);
    rig.pedal.restore(&backup, &PRESETS_ONLY, Some(0)).unwrap();
    assert_eq!(stopped(&mut rig).problem, None);
    let state = rig.settle();
    assert_eq!((state.edited, &state.blocks), (false, &heard.blocks));
    rig.pedal.step(Way::Back).unwrap();
    let state = rig.settle();
    assert_eq!((first_knob(&state), state.tempo), (0.75, 90.0));
    assert!(state.edited);
}

/// As the server does it, with a step for undoing.
fn hear(rig: &mut Rig, id: &str) -> firewalker::device::Result<()> {
    rig.pedal.before_change(None);
    let outcome = rig.pedal.hear_version(id);
    rig.pedal.after_change(outcome.is_ok());
    outcome
}

#[test]
fn an_earlier_version_is_heard_without_saving_it() {
    let mut rig = Rig::new("hear");
    for value in [0.75, 0.25] {
        rig.pedal.set_param(1, 0, value).unwrap();
        rig.settle();
        rig.pedal.save().unwrap();
        rig.settle();
    }
    let stored = rig.xl().stored.clone();
    let versions = rig.pedal.earlier(0).unwrap();
    let (newer, oldest) = (&versions[0].id, &versions[1].id);
    let original = first_knob(&rig.pedal.state());
    rig.pedal.set_param(1, 0, 0.5).unwrap();
    rig.settle();

    // What was not saved is kept, once, however many are heard.
    hear(&mut rig, oldest).unwrap();
    let state = rig.settle();
    assert!(state.edited && first_knob(&state) != original);
    assert_eq!(state.version.as_ref(), Some(oldest));
    assert_eq!(rig.pedal.earlier(0).unwrap().len(), 3);
    hear(&mut rig, newer).unwrap();
    assert_eq!(first_knob(&rig.settle()), 0.75);
    assert_eq!(rig.pedal.earlier(0).unwrap().len(), 3);
    assert_eq!(rig.xl().stored, stored, "nothing is saved by it");

    // Each is a step to take back.
    rig.pedal.step(Way::Back).unwrap();
    rig.pedal.step(Way::Back).unwrap();
    let state = rig.settle();
    assert_eq!((first_knob(&state), state.version), (0.5, None));

    // It is saved like any other change.
    hear(&mut rig, newer).unwrap();
    rig.settle();
    rig.pedal.save().unwrap();
    let state = rig.settle();
    assert!(!state.edited && first_knob(&state) == 0.75);

    // Without changes there is nothing to keep, and a damaged one changes nothing.
    let known = rig.pedal.earlier(0).unwrap().len();
    hear(&mut rig, oldest).unwrap();
    rig.settle();
    assert_eq!(rig.pedal.earlier(0).unwrap().len(), known);
    let before = rig.pedal.state();
    library(&rig).keep(0, "Broken", b"nonsense").unwrap();
    let broken = rig.pedal.earlier(0).unwrap().remove(0).id;
    assert!(hear(&mut rig, &broken).unwrap_err().contains("damaged"));
    assert!(hear(&mut rig, "no such thing").is_err());
    assert_eq!(rig.settle().blocks, before.blocks);
}

#[test]
fn hearing_a_version_loses_nothing_that_was_just_turned() {
    let mut rig = Rig::new("hear-in-time");
    turn_and_wait(&mut rig, 0.25);
    rig.pedal.save().unwrap();
    rig.settle();
    let id = rig.pedal.earlier(0).unwrap()[0].id.clone();
    for (value, announced) in [(0.6, true), (0.7, false)] {
        rig.xl().turn(1, false, 0, Value::F32(value));
        if announced {
            rig.xl().announce(KNOB);
        }
        hear(&mut rig, &id).unwrap();
        rig.settle();
        assert_eq!(
            rig.pedal
                .earlier(0)
                .unwrap()
                .iter()
                .filter(|v| v.unsaved)
                .count(),
            1
        );
        rig.pedal.step(Way::Back).unwrap();
        let state = rig.settle();
        assert_eq!((first_knob(&state), state.edited), (value, true));
        for version in rig.pedal.earlier(0).unwrap().iter().filter(|v| v.unsaved) {
            fs::remove_file(rig.folder.join("before saving").join(&version.id)).unwrap();
        }
        rig.pedal.select_preset(0).unwrap();
        rig.settle();
    }

    // Another preset is loaded in the same moment: none of it is kept as this one.
    rig.pedal.set_param(1, 0, 0.8).unwrap();
    rig.settle();
    rig.xl().load(1);
    assert!(hear(&mut rig, &id).is_err());
    assert!(rig.pedal.earlier(0).unwrap().iter().all(|v| !v.unsaved));
    assert_eq!(rig.settle().version, None);
}

#[test]
fn dropped_changes_are_among_the_earlier_versions() {
    let mut rig = Rig::new("dropped");
    let dropped = |rig: &Rig| rig.pedal.state().backups.unwrap().dropped;
    let unsaved = |rig: &mut Rig| {
        let versions = rig.pedal.earlier(0).unwrap();
        let mut ids = versions.into_iter().filter(|v| v.unsaved).map(|v| v.id);
        (ids.next(), ids.count())
    };
    let original = first_knob(&rig.pedal.state());
    rig.pedal.set_param(1, 0, 0.75).unwrap();
    rig.settle();
    // Turned on the pedal a moment ago, so nobody has told the server yet.
    rig.xl().turn(1, false, 0, Value::F32(0.6));
    rig.pedal.keep_dropped();
    rig.pedal.select_preset(1).unwrap();
    rig.settle();
    assert_eq!(dropped(&rig), 1);
    rig.pedal.select_preset(0).unwrap();
    assert_eq!(first_knob(&rig.settle()), original);
    let (id, more) = unsaved(&mut rig);
    let id = id.unwrap();
    assert_eq!(more, 0);

    // What putting it back would change is known, and looking changes nothing.
    let stored = rig.xl().stored.clone();
    let compared = rig.pedal.compared(0, &id).unwrap();
    let knob = |saved: &firewalker::device::Saved| saved.blocks[0].params[0].value;
    assert_eq!((knob(&compared.now), knob(&compared.then)), (original, 0.6));
    assert!(compared.now.elsewhere.is_empty() && compared.then.elsewhere.is_empty());
    assert!(rig.pedal.compared(0, "no such thing").is_err());
    assert_eq!(rig.xl().stored, stored);

    // It is there already if somebody only listened to it.
    hear(&mut rig, &id).unwrap();
    rig.settle();
    rig.pedal.keep_dropped();
    assert_eq!((dropped(&rig), unsaved(&mut rig).1), (2, 0));

    // If there is no room, it is not said to be kept.
    rig.pedal.set_param(1, 0, 0.9).unwrap();
    rig.settle();
    let folder = rig.folder.join("before saving");
    fs::remove_dir_all(&folder).unwrap();
    fs::write(&folder, "in the way").unwrap();
    rig.pedal.keep_dropped();
    assert_eq!(dropped(&rig), 2);
}

/// Each comes back just as it was, and is still to be found once the tries themselves are gone.
#[test]
fn several_tries_are_kept_and_played_again() {
    let mut rig = Rig::new("tries");
    let turn = |rig: &mut Rig, to| {
        rig.pedal.set_param(1, 0, to).unwrap();
        rig.settle();
    };
    let unsaved = |rig: &mut Rig| {
        let versions = rig.pedal.earlier(0).unwrap();
        versions.into_iter().filter(|v| v.unsaved).count()
    };
    let stored = rig.xl().stored.clone();
    let original = first_knob(&rig.pedal.state());
    rig.pedal.keep_try().unwrap();
    assert_eq!(unsaved(&mut rig), 0, "that one is saved already");
    for to in [0.75, 0.25] {
        turn(&mut rig, to);
        rig.pedal.keep_try().unwrap();
        let state = rig.pedal.state();
        assert_eq!(state.trying, state.tries.last().copied());
    }
    let again = rig.pedal.keep_try().unwrap_err();
    assert_eq!(again, "This is already try 3.");
    assert_eq!(unsaved(&mut rig), 2);

    for (number, knob) in [(2, 0.75), (1, original), (3, 0.25)] {
        rig.pedal.hear_try(number).unwrap();
        let state = rig.settle();
        assert_eq!((state.trying, first_knob(&state)), (Some(number), knob));
        assert_eq!(state.edited, number != 1);
    }
    assert_eq!(unsaved(&mut rig), 2, "all of them are there already");

    // What is playing is another one now, and is kept before a try takes its place.
    turn(&mut rig, 0.5);
    assert_eq!(rig.pedal.state().trying, None);
    let knob = |saved: &firewalker::device::Saved| saved.blocks[0].params[0].value;
    let compared = rig.pedal.compared_try(2).unwrap();
    assert_eq!((knob(&compared.now), knob(&compared.then)), (0.5, 0.75));
    rig.pedal.before_change(None);
    rig.pedal.hear_try(2).unwrap();
    rig.pedal.after_change(true);
    rig.settle();
    assert_eq!(unsaved(&mut rig), 3);
    rig.pedal.step(Way::Back).unwrap();
    assert_eq!(first_knob(&rig.settle()), 0.5);

    rig.pedal.drop_try(2);
    assert_eq!(rig.pedal.state().tries, [1, 3]);
    assert!(rig.pedal.hear_try(2).is_err() && rig.pedal.compared_try(2).is_err());
    assert_eq!(rig.xl().stored, stored, "nothing was saved");
    rig.pedal.select_preset(1).unwrap();
    assert_eq!(rig.settle().tries, [0u32; 0]);
    rig.pedal.select_preset(0).unwrap();
    rig.settle();
    assert_eq!(unsaved(&mut rig), 3);
}

/// The pedal itself keeps no earlier version when it saves, so a try can be all there is of a sound.
#[test]
fn a_try_that_was_saved_is_not_lost_after_another_save() {
    let mut rig = Rig::new("tries-saved");
    rig.pedal.keep_try().unwrap();
    rig.pedal.set_param(1, 0, 0.75).unwrap();
    rig.settle();
    {
        let mut xl = rig.xl();
        let saved = xl.sound().encode();
        xl.stored[0].1 = Some(saved);
    }
    rig.pedal.keep_try().unwrap();
    for number in [1, 2, 1, 2] {
        rig.pedal.hear_try(number).unwrap();
        rig.settle();
    }
    let versions = rig.pedal.earlier(0).unwrap();
    assert_eq!(versions.into_iter().filter(|v| v.unsaved).count(), 1);
}

/// The one that plays may be all the same.
#[test]
fn a_version_that_differs_in_another_snapshot_is_not_saved() {
    let mut rig = Rig::new("hear-snapshot");
    let choose = |rig: &mut Rig, index| {
        rig.pedal.select_snapshot(index).unwrap();
        rig.until("snapshot", |s| s.snapshot == index);
        rig.settle();
    };
    rig.pedal.save().unwrap();
    rig.settle();
    choose(&mut rig, 1);
    let was_on = rig.xl().sound().slots[1].enabled;
    rig.pedal.set_enabled(1, !was_on).unwrap();
    choose(&mut rig, 0);
    rig.pedal.save().unwrap();
    rig.settle();
    let versions = rig.pedal.earlier(0).unwrap();
    let (newer, id) = (versions.len(), versions[0].id.clone());
    assert!(newer > 0 && !rig.pedal.state().edited);
    hear(&mut rig, &id).unwrap();
    let state = rig.settle();
    assert!(state.edited, "it can be saved");
    rig.pedal.step(Way::Back).unwrap();
    assert!(!rig.settle().edited, "as it is stored");
    rig.pedal.step(Way::Forth).unwrap();
    assert!(rig.settle().edited);
    rig.pedal.save().unwrap();
    rig.settle();
    rig.pedal.step(Way::Back).unwrap();
    assert!(rig.settle().edited, "it is no longer what is stored");
}

#[test]
fn changes_in_another_snapshot_are_still_unsaved_after_comparing() {
    let mut rig = Rig::new("compare-snapshot");
    let choose = |rig: &mut Rig, index| {
        rig.pedal.select_snapshot(index).unwrap();
        rig.until("snapshot", |s| s.snapshot == index);
        rig.settle();
    };
    choose(&mut rig, 1);
    let was_on = rig.xl().sound().slots[1].enabled;
    rig.pedal.set_enabled(1, !was_on).unwrap();
    choose(&mut rig, 0);
    assert!(rig.pedal.state().edited);
    rig.pedal.compare(true).unwrap();
    rig.settle();
    rig.pedal.compare(false).unwrap();
    assert!(rig.settle().edited, "they can still be saved");
}

#[test]
fn every_version_that_was_heard_is_known_again() {
    let mut rig = Rig::new("heard-twice");
    for value in [0.75, 0.25] {
        turn_and_wait(&mut rig, value);
        rig.pedal.save().unwrap();
        rig.settle();
    }
    let ids: Vec<_> = rig.pedal.earlier(0).unwrap();
    let ids: Vec<_> = ids.into_iter().map(|v| v.id).collect();
    for id in &ids {
        hear(&mut rig, id).unwrap();
        assert_eq!(rig.settle().version.as_ref(), Some(id));
    }
    rig.pedal.step(Way::Back).unwrap();
    assert_eq!(rig.settle().version.as_ref(), Some(&ids[0]));
    hear(&mut rig, &ids[1]).unwrap();
    rig.settle();
    let after: Vec<_> = rig.pedal.earlier(0).unwrap();
    assert!(after.iter().all(|v| !v.unsaved), "it is kept already");
}

#[test]
fn a_damaged_copy_is_not_put_back() {
    let mut rig = Rig::new("damaged-copy");
    let first = rig.xl().stored.clone();
    library(&rig).keep(0, "Broken", b"nonsense").unwrap();
    let versions = rig.pedal.earlier(0).unwrap();
    let id = &versions[0].id;
    let error = rig.pedal.restore(id, &[Part::Presets], Some(0));
    assert!(error.unwrap_err().contains("damaged"));
    assert_eq!(rig.xl().stored, first);
}

#[test]
fn a_whole_backup_is_put_back_and_can_be_undone() {
    let mut rig = Rig::new("restore");
    let first = rig.xl().stored.clone();
    let backup = backed_up(&mut rig);

    // Replaced, renamed, erased, and one made where there was none.
    {
        let mut xl = rig.xl();
        xl.stored[0].1 = Some(fixture("bypassed"));
        xl.stored[1].0 = "Renamed".into();
        xl.stored[9] = ("Mine".into(), Some(fixture("full-rig")));
    }
    let second = rig.xl().stored.clone();
    let epoch = rig.pedal.state().epoch;
    rig.pedal.restore(&backup, &PRESETS_ONLY, None).unwrap();
    assert_eq!(rig.pedal.state().backups.unwrap().restoring, Some(0));

    // Nothing else gets in between.
    for refused in [
        rig.pedal.restore(&backup, &PRESETS_ONLY, None),
        rig.pedal.back_up(false),
        rig.pedal.save(),
        rig.pedal.select_preset(1),
        rig.pedal.set_enabled(1, false),
    ] {
        assert!(refused.unwrap_err().contains("being restored"));
    }
    let result = stopped(&mut rig);
    assert_eq!(result.problem, None);
    assert_eq!(
        result.restored.unwrap(),
        "3 presets were restored and checked."
    );
    assert_eq!(rig.xl().stored, first);
    assert_eq!(rig.xl().asked(op::WRITE_SLOT_NAMED), 2);
    assert_eq!(rig.xl().asked(op::CLEAR_SLOT), 1, "only what differs");
    assert_eq!(rig.pedal.presets()[1].name, "Bypassed");

    // What is playing is the restored one, and nothing meant for the old one lands on it.
    assert_eq!(Some(rig.xl().buffer.clone()), first[0].1);
    let state = rig.settle();
    assert!(state.epoch > epoch && !state.edited);

    // What was replaced is in the list, on its own.
    let kept = library(&rig).list().into_iter().find(|b| b.replaced);
    let kept = kept.unwrap();
    assert_eq!(kept.slots, ["01A", "01B", "03B"]);
    assert_ne!(library(&rig).latest().unwrap().0, rig.folder.join(&kept.id));
    rig.pedal.restore(&kept.id, &PRESETS_ONLY, None).unwrap();
    assert_eq!(stopped(&mut rig).problem, None);
    assert_eq!(rig.xl().stored, second);
}

#[test]
fn one_preset_is_put_back_alone() {
    let mut rig = Rig::new("restore-one");
    let backup = backed_up(&mut rig);
    {
        let mut xl = rig.xl();
        xl.stored[0].0 = "Other".into();
        xl.stored[1].1 = Some(fixture("full-rig"));
    }
    rig.pedal.set_param(1, 0, 0.75).unwrap();
    let epoch = rig.pedal.state().epoch;
    let playing = rig.xl().buffer.clone();
    rig.pedal.restore(&backup, &PRESETS_ONLY, Some(1)).unwrap();
    // What it announces while writing is not about what is playing.
    rig.xl().announce(5);
    let result = stopped(&mut rig);
    assert_eq!(
        result.restored.unwrap(),
        "1 preset was restored and checked."
    );
    assert_eq!(rig.xl().stored[1].1, Some(fixture("bypassed")));
    assert_eq!(rig.xl().stored[0].0, "Other", "the rest is left alone");
    assert_eq!(rig.xl().buffer, playing, "and so is what is playing");
    let state = rig.settle();
    assert!(state.edited && state.epoch == epoch);

    rig.pedal.restore(&backup, &PRESETS_ONLY, Some(1)).unwrap();
    let result = stopped(&mut rig);
    assert!(result.restored.unwrap().contains("already"));
    assert_eq!(rig.xl().asked(op::WRITE_SLOT_NAMED), 1);
}

#[test]
fn a_restore_that_a_restart_cut_short_is_told_once() {
    let mut rig = Rig::new("cut-short");
    let backup = backed_up(&mut rig);
    for slot in [0, 1] {
        rig.xl().stored[slot] = ("Other".into(), Some(fixture("full-rig")));
    }
    let problem = |rig: &Rig| rig.pedal.state().backups.unwrap().problem;
    rig.pedal.restore(&backup, &PRESETS_ONLY, None).unwrap();
    rig.until("one of two is written", |s| {
        s.backups.as_ref().unwrap().restoring >= Some(60)
    });
    rig.restart();
    let words = problem(&rig).unwrap();
    assert!(words.starts_with("Restoring was cut short"), "{words}");
    assert!(
        words.ends_with("in the newest backup called “Replaced or deleted”."),
        "{words}"
    );
    rig.restart();
    assert_eq!(problem(&rig), None);

    rig.pedal.restore(&backup, &PRESETS_ONLY, None).unwrap();
    assert_eq!(stopped(&mut rig).problem, None);
    rig.restart();
    assert_eq!(problem(&rig), None, "this one went well");

    // As a disk may leave it that lost its power.
    fs::write(rig.folder.join(".writing"), "").unwrap();
    rig.restart();
    let words = problem(&rig).unwrap();
    assert!(words.starts_with("Writing to the pedal was cut short"));
}

#[test]
fn a_pedal_that_goes_right_after_a_restore_is_told_at_once() {
    let mut rig = Rig::new("gone-at-the-end");
    let backup = backed_up(&mut rig);
    rig.xl().stored[1] = ("Other".into(), Some(fixture("full-rig")));
    rig.pedal.restore(&backup, &PRESETS_ONLY, None).unwrap();
    // All is written, and the app only looks once more at the impulse responses.
    rig.xl().before = Some((op::LIST_IRS, 0, Box::new(|xl| xl.unplugged = true)));
    let problem = stopped(&mut rig).problem.unwrap();
    assert!(problem.contains("connection"), "{problem}");
    rig.xl().unplugged = false;
    rig.restart();
    assert_eq!(rig.pedal.state().backups.unwrap().problem, None);
}

#[test]
fn nothing_is_copied_if_only_empty_slots_are_filled() {
    let mut rig = Rig::new("into-empty");
    let backup = backed_up(&mut rig);
    rig.xl().stored[1].1 = None;
    rig.pedal.restore(&backup, &PRESETS_ONLY, None).unwrap();
    assert_eq!(stopped(&mut rig).problem, None);
    assert!(rig.xl().stored[1].1.is_some());
    assert!(library(&rig).list().iter().all(|b| !b.replaced));
}

#[test]
fn a_restore_that_cannot_go_well_does_not_start() {
    let mut rig = Rig::new("restore-bad");
    assert!(rig.pedal.restore("nothing", &PRESETS_ONLY, None).is_err());
    let backup = backed_up(&mut rig);
    assert!(
        rig.pedal
            .restore(&backup, &PRESETS_ONLY, Some(PRESETS))
            .is_err()
    );
    rig.pedal.back_up(false).unwrap();
    let error = rig.pedal.restore(&backup, &PRESETS_ONLY, None).unwrap_err();
    assert!(error.contains("A backup is being made"));
    rig.until("done", |s| s.backups.as_ref().unwrap().running.is_none());
    let file = rig.folder.join(&backup).join("01B Bypassed.hxpreset");
    fs::write(file, "damaged").unwrap();
    let error = rig.pedal.restore(&backup, &PRESETS_ONLY, None).unwrap_err();
    assert!(error.contains("copy of 01B is damaged"), "{error}");
    rig.xl().unplugged = true;
    rig.until("gone", |s| s.problem.is_some());
    assert!(rig.pedal.restore(&backup, &PRESETS_ONLY, None).is_err());
    for change in CHANGES {
        assert_eq!(rig.xl().asked(change), 0, "{change}");
    }
}

#[test]
fn nothing_is_restored_if_the_old_versions_cannot_be_kept() {
    let mut rig = Rig::new("restore-nowhere");
    let backup = backed_up(&mut rig);
    rig.xl().stored[1].0 = "Other".into();
    rig.pedal.restore(&backup, &PRESETS_ONLY, None).unwrap();
    // Its own folder goes missing half way.
    rig.until("half way", |s| {
        s.backups.as_ref().unwrap().restoring >= Some(5)
    });
    for folder in fs::read_dir(&rig.folder).unwrap() {
        let folder = folder.unwrap().path();
        if folder.to_str().unwrap().ends_with("before restoring") {
            fs::remove_dir_all(folder).unwrap();
        }
    }
    let problem = stopped(&mut rig).problem.unwrap();
    assert!(problem.starts_with("Nothing was restored."), "{problem}");
    assert_eq!(rig.xl().stored[1].0, "Other");
    assert_eq!(rig.xl().asked(op::WRITE_SLOT_NAMED), 0);
}

#[test]
fn a_restore_that_goes_wrong_stops_and_says_so() {
    type Trouble = fn(&mut fake::Xl);
    let troubles: [(&str, Trouble, &str, usize); 5] = [
        (
            "r-refused",
            |xl| {
                xl.refuse.insert(op::WRITE_SLOT_NAMED, -1);
            },
            "stopped after 0 of 2",
            0,
        ),
        (
            "r-ignored",
            |xl| {
                xl.ignore.insert(op::WRITE_SLOT_NAMED);
            },
            "01A does not match the backup",
            0,
        ),
        (
            "r-changed",
            |xl| xl.stored[1].1 = Some(fixture("empty")),
            "01B was changed on the pedal",
            1,
        ),
        (
            "r-renamed",
            |xl| xl.forget_names = true,
            "01A is not named",
            2,
        ),
        ("r-unplugged", |xl| xl.unplugged = true, "connection", 1),
    ];
    // Each has a pedal of its own, and mostly waits for it, so they go side by side.
    std::thread::scope(|scope| {
        for (name, trouble, expected, written) in troubles {
            scope.spawn(move || {
                let mut rig = Rig::new(name);
                let backup = backed_up(&mut rig);
                rig.xl().stored[0] = ("Other".into(), Some(fixture("bypassed")));
                rig.xl().stored[1] = ("Another".into(), Some(fixture("full-rig")));
                rig.pedal.restore(&backup, &PRESETS_ONLY, None).unwrap();
                // At 20 all are compared, and at 60 one of the two is written.
                let start = if name == "r-unplugged" { 60 } else { 20 };
                rig.until("half way", |s| {
                    s.backups.as_ref().unwrap().restoring >= Some(start)
                });
                trouble(&mut rig.xl());
                let result = stopped(&mut rig);
                let problem = result.problem.unwrap();
                assert!(problem.contains(expected), "{name}: {problem}");
                assert!(
                    problem.contains(&format!("after {written} of 2")),
                    "{name}: {problem}"
                );
                assert_eq!(result.restored, None);
                let kept = library(&rig).list().into_iter().find(|b| b.replaced);
                assert_eq!(kept.unwrap().presets, 2, "{name}");
            });
        }
    });
}

#[test]
fn a_full_backup_is_put_back_and_can_be_undone() {
    let mut rig = Rig::new("full-backup");
    let everything = |rig: &Rig| {
        let xl = rig.xl();
        let settings = xl.settings.clone();
        let favorites = xl.favorites.clone();
        (settings, xl.responses.clone(), favorites, xl.stored.clone())
    };
    let first = everything(&rig);
    let backup = made(&mut rig, true);
    for change in CHANGES {
        assert_eq!(rig.xl().asked(change), 0, "{change}");
    }
    let listed = library(&rig).list().remove(0);
    assert!(listed.full);
    assert_eq!(listed.settings, 3, "not its volume knob or what is playing");
    assert_eq!(listed.responses, ["Room", "Best/IR"]);
    assert_eq!(listed.favorites, ["Clean", "Loud"]);

    {
        let mut xl = rig.xl();
        xl.stored[1].0 = "Renamed".into();
        xl.settings.insert(12, Value::Int(4));
        xl.settings.insert(35, Value::F32(0.5));
        xl.settings.insert(157, Value::F32(1.0));
        xl.responses.insert(1, ("Room".into(), fake::sound(0.75)));
        xl.responses.remove(&3);
        xl.responses.insert(5, ("Newer".into(), fake::sound(0.1)));
        xl.favorites = vec![("Newer".into(), fake::block(3)), first.2[1].clone()];
    }
    let second = everything(&rig);
    // Not a step at a time, as the program really does it.
    rig.pedal.burst = Duration::from_millis(100);
    rig.pedal.restore(&backup, &EVERYTHING, None).unwrap();
    let result = stopped(&mut rig);
    assert_eq!(result.problem, None);
    assert_eq!(
        result.restored.unwrap(),
        "1 preset, 2 settings, 2 impulse responses and 1 favorite block were restored and checked."
    );
    {
        let xl = rig.xl();
        assert_eq!(xl.stored, first.3);
        assert_eq!(xl.settings[&12], Value::Int(3));
        assert_eq!(xl.settings[&35], Value::F32(-0.100_000_024));
        assert_eq!(xl.settings[&157], Value::F32(1.0), "a knob stays put");
        assert_eq!(
            (&xl.responses[&1], &xl.responses[&3]),
            (&first.1[&1], &first.1[&3])
        );
        // Newer things are nobody's to delete.
        assert_eq!(xl.responses[&5].0, "Newer");
        assert_eq!(xl.asked(op::CLEAR_FAVOURITE), 0);
        let expected = [&first.2[..1], &second.2[..]].concat();
        // As text, because a number can arrive as another kind of the same.
        assert_eq!(format!("{:?}", xl.favorites), format!("{expected:?}"));
    }

    let kept = library(&rig).list().into_iter().find(|b| b.replaced);
    let kept = kept.unwrap();
    assert_eq!(
        (kept.settings, &kept.responses[..]),
        (2, &["Room".to_string()][..])
    );
    let undo = [Part::Presets, Part::Settings, Part::Responses];
    rig.pedal.restore(&kept.id, &undo, None).unwrap();
    assert_eq!(stopped(&mut rig).problem, None);
    let now = everything(&rig);
    assert_eq!((now.0, now.3), (second.0, second.3));
    assert_eq!(now.1[&1], second.1[&1]);
}

#[test]
fn parts_of_a_full_backup_are_put_back_alone() {
    let mut rig = Rig::new("parts");
    let backup = made(&mut rig, true);
    {
        let mut xl = rig.xl();
        xl.stored[1].0 = "Renamed".into();
        xl.settings.insert(203, Value::Bool(false));
        // One this pedal no longer has.
        xl.settings.remove(&35);
    }
    let restore = |rig: &mut Rig, parts: &[Part]| {
        rig.pedal.restore(&backup, parts, None).unwrap();
        let result = stopped(rig);
        assert_eq!(result.problem, None);
        result.restored.unwrap()
    };
    let words = restore(&mut rig, &[Part::Settings]);
    assert_eq!(words, "1 setting was restored and checked.");
    assert_eq!(rig.xl().settings[&203], Value::Bool(true));
    assert_eq!(rig.xl().stored[1].0, "Renamed");
    let words = restore(&mut rig, &[Part::Responses, Part::Favorites]);
    assert!(words.contains("already"), "{words}");

    // A setting the pedal does not take is no reason to stop.
    rig.xl().settings.insert(12, Value::Int(9));
    rig.xl().settings.insert(203, Value::Bool(false));
    rig.xl().refuse.insert(op::SET_OBJECT, -3);
    let words = restore(&mut rig, &[Part::Settings]);
    assert!(words.ends_with("did not take 2 settings."), "{words}");
    rig.xl().refuse.clear();
    rig.xl().settings.insert(203, Value::Bool(true));
    rig.xl().ignore.insert(op::SET_OBJECT);
    let words = restore(&mut rig, &[Part::Settings]);
    assert!(words.ends_with("did not take 1 setting."), "{words}");

    // One with only presets has nothing else to give.
    let backup = backed_up(&mut rig);
    let error = rig.pedal.restore(&backup, &[Part::Settings], None);
    assert!(error.unwrap_err().contains("does not have that"));
}

#[test]
fn an_empty_shelf_is_backed_up_and_filled() {
    let mut rig = Rig::with("shelf", false, |xl| {
        xl.responses.clear();
        xl.favorites.clear();
    });
    let empty = made(&mut rig, true);
    let listed = library(&rig).list().remove(0);
    assert!(listed.responses.is_empty() && listed.favorites.is_empty());
    let nothing = rig.pedal.restore(&empty, &[Part::Responses], None);
    assert!(nothing.is_err());
}

#[test]
fn a_full_restore_that_goes_wrong_stops_and_says_so() {
    type Trouble = fn(&mut fake::Xl);
    let troubles: [(&str, Trouble, Part, &str); 4] = [
        (
            "f-spoiled",
            |xl| {
                xl.responses.remove(&1);
                xl.spoil_sounds = true;
            },
            Part::Responses,
            "Restoring stopped after 0 of 1. Room does not match",
        ),
        (
            "f-ignored",
            |xl| {
                xl.favorites.clear();
                xl.ignore.insert(op::WRITE_FAVOURITE);
            },
            Part::Favorites,
            "Loud does not match the backup",
        ),
        (
            "f-full",
            |xl| {
                xl.favorites.clear();
                xl.refuse.insert(op::WRITE_FAVOURITE, -1);
            },
            Part::Favorites,
            "The pedal refused",
        ),
        (
            "f-unplugged",
            |xl| xl.unplugged = true,
            Part::Settings,
            "Nothing was restored. The connection",
        ),
    ];
    // Each has a pedal of its own, and mostly waits for it, so they go side by side.
    std::thread::scope(|scope| {
        for (name, trouble, part, expected) in troubles {
            scope.spawn(move || {
                let mut rig = Rig::new(name);
                let backup = made(&mut rig, true);
                rig.pedal.restore(&backup, &[part], None).unwrap();
                trouble(&mut rig.xl());
                let result = stopped(&mut rig);
                let problem = result.problem.unwrap();
                assert!(problem.contains(expected), "{name}: {problem}");
                assert_eq!(result.restored, None);
            });
        }
    });

    let mut rig = Rig::new("f-damaged");
    let backup = made(&mut rig, true);
    let file = rig
        .folder
        .join(&backup)
        .join("Favorite 01 Clean.hxfavorite");
    fs::write(file, [0xc0]).unwrap();
    let error = rig.pedal.restore(&backup, &EVERYTHING, None).unwrap_err();
    assert!(error.contains("copy of Clean is damaged"), "{error}");
}

#[test]
fn a_full_backup_notices_what_changed_meanwhile() {
    let mut rig = Rig::new("f-meanwhile");
    rig.pedal.back_up(true).unwrap();
    rig.until("most of it", |s| {
        s.backups.as_ref().unwrap().running >= Some(60)
    });
    rig.xl()
        .responses
        .insert(9, ("New".into(), fake::sound(1.0)));
    let state = rig.until("done", |s| s.backups.as_ref().unwrap().running.is_none());
    let problem = state.backups.unwrap().problem.unwrap();
    assert!(problem.contains("renamed during"), "{problem}");
    assert_eq!(fs::read_dir(&rig.folder).unwrap().count(), 0);
}

#[test]
fn each_refusal_says_what_is_wrong() {
    let mut rig = Rig::new("said");
    let (drive, _) = model("Minotaur");
    let (amp, cab) = model("Brit Plexi Nrm");
    let spot = rig.pedal.state().spots[0].id;
    let said = |outcome: Result<(), String>, wanted: &str| {
        let error = outcome.unwrap_err();
        assert!(error.contains(wanted), "{error:?} should say {wanted:?}");
    };
    said(rig.pedal.select_preset(PRESETS), "no such preset");
    said(rig.pedal.select_snapshot(3), "no such snapshot");
    said(rig.pedal.set_enabled(77, true), "not in this preset");
    said(rig.pedal.set_param(1, 77, 0.5), "no such control");
    said(rig.pedal.set_tempo(241.0), "between 40 and 240");
    said(rig.pedal.set_tempo(39.0), "between 40 and 240");
    said(rig.pedal.add_block(1, drive, None), "no room there");
    said(rig.pedal.add_block(spot, 99999, None), "cannot add that");
    said(rig.pedal.move_block(1, 77), "not a place to move it");
    said(rig.pedal.rename(" "), "needs a name");
    said(
        rig.pedal
            .press_panel(firewalker::device::PanelAction::NextPreset),
        "Only the simulated pedal",
    );

    // A cab goes wherever its amp does, and cannot be handled by itself.
    rig.pedal.add_block(spot, amp, cab).unwrap();
    let state = rig.until("added", |s| {
        s.blocks.iter().any(|b| b.part_of == Some(spot))
    });
    let half = state.blocks.iter().find(|b| b.part_of == Some(spot));
    let half = half.unwrap().id;
    said(
        rig.pedal.set_enabled(half, false),
        "switches on and off with its amp",
    );
    said(rig.pedal.remove_block(half), "goes with its amp");
    said(rig.pedal.move_block(half, 1), "moves with its amp");
}

#[test]
fn a_backup_that_cannot_be_used_says_why() {
    let mut rig = Rig::new("unusable");
    let said = |rig: &mut Rig, id: &str, only, wanted: &str| {
        let error = rig.pedal.restore(id, &PRESETS_ONLY, only).unwrap_err();
        assert!(error.contains(wanted), "{error:?} should say {wanted:?}");
    };
    said(&mut rig, "nothing", None, "no longer there");
    let backup = backed_up(&mut rig);
    said(
        &mut rig,
        &backup,
        Some(PRESETS),
        "does not have that preset",
    );
    let index = rig.folder.join(&backup).join("backup.json");
    let text = fs::read_to_string(&index).unwrap();
    fs::write(&index, text.replace("HX Stomp XL", "Helix Floor")).unwrap();
    said(&mut rig, &backup, None, "from another pedal: Helix Floor");
    for change in CHANGES {
        assert_eq!(rig.xl().asked(change), 0, "{change}");
    }
}

#[test]
fn a_preset_number_nobody_expects_does_no_harm() {
    let mut rig = Rig::new("far-off");
    {
        let mut xl = rig.xl();
        xl.announce(LOADING);
        xl.playing = 200;
        xl.announce(LOADED);
    }
    let state = rig.until("there", |s| s.preset == 200);
    assert_eq!(state.problem, None);
    assert_eq!(rig.pedal.presets().len(), PRESETS);
}

#[test]
fn the_knobs_of_an_amp_can_be_known_right_after_changing_it() {
    let mut rig = Rig::new("settle");
    let first = rig.pedal.state().blocks[0].id;
    let (amp, cab) = model("Brit Plexi Nrm");
    rig.pedal.change_block(first, amp, cab).unwrap();
    rig.pedal.settle();
    let state = rig.pedal.state();
    assert_eq!(state.blocks[0].name, "Brit Plexi Nrm");
    let knob = state.blocks[0].params[0].id;
    rig.pedal.set_param(first, knob, 0.25).unwrap();
    let state = rig.settle();
    assert!((state.blocks[0].params[0].value - 0.25).abs() < 1e-6);
}

#[test]
fn stepping_through_amps_is_one_change() {
    let mut rig = Rig::new("step-amps");
    let first = rig.pedal.state().blocks[0].clone();
    for name in ["Brit Plexi Nrm", "US Double Nrm", "Brit 2204"] {
        let (amp, cab) = model(name);
        rig.pedal.before_change(Some(Turning::Model(first.id)));
        assert_eq!(rig.pedal.params_before(first.id), first.params);
        let outcome = rig.pedal.change_block(first.id, amp, cab);
        rig.pedal.after_change(outcome.is_ok());
        outcome.unwrap();
        assert_eq!(rig.settle().blocks[0].name, name);
    }
    rig.pedal.step(Way::Back).unwrap();
    let state = rig.settle();
    assert_eq!(state.blocks[0], first);
    assert!(!state.can_undo);

    // Going back to it with the arrows is the same, with all that a new one would not have.
    rig.pedal
        .set_param(first.id, first.params[0].id, 0.3)
        .unwrap();
    let first = rig.settle().blocks[0].clone();
    let (own, _) = model(&first.name);
    assert!(
        !rig.pedal.began_with(first.id, own),
        "nothing was tried yet"
    );
    let (other, _) = model("Brit Plexi Nrm");
    rig.pedal.before_change(Some(Turning::Model(first.id)));
    rig.pedal.change_block(first.id, other, None).unwrap();
    rig.pedal.after_change(true);
    rig.settle();
    assert!(rig.pedal.began_with(first.id, own));
    assert!(!rig.pedal.began_with(first.id, other));
    rig.pedal.step(Way::Back).unwrap();
    assert_eq!(rig.settle().blocks[0], first);

    // What is saved is a place to come back to.
    for save in [true, false] {
        let (amp, cab) = model(if save { "Brit 2204" } else { "Brit Plexi Nrm" });
        rig.pedal.before_change(Some(Turning::Model(first.id)));
        rig.pedal.change_block(first.id, amp, cab).unwrap();
        rig.pedal.after_change(true);
        rig.settle();
        if save {
            rig.pedal.save().unwrap();
            rig.settle();
        }
    }
    rig.pedal.step(Way::Back).unwrap();
    assert_eq!(rig.settle().blocks[0].name, "Brit 2204");
}

/// The phone still shows the old one, and the server has not read the new one yet.
#[test]
fn an_arrow_does_not_replace_what_was_just_put_there_on_the_pedal() {
    let mut rig = Rig::new("step-race");
    let state = rig.pedal.state();
    let (delay, _) = model("Simple Delay");
    let (amp, cab) = model("Brit Plexi Nrm");
    let engine = Engine::start(Box::new(rig.take_pedal()));
    {
        let mut xl = rig.xl();
        xl.place(state.blocks[0].id as usize, i64::from(delay), -1);
        xl.announce(BLOCK);
    }
    let outcome = engine.send(Command::ChangeBlock {
        epoch: state.epoch,
        block: state.blocks[0].id,
        model: amp,
        cab,
        keep: true,
        step: true,
        knobs: vec![],
        paired: None,
    });
    let refusal = outcome.unwrap().blocking_recv().unwrap().unwrap_err();
    assert!(refusal.contains("changed before"), "{refusal}");
    engine.stop();
    let there = rig.xl().sound().slots[state.blocks[0].id as usize].model;
    assert_eq!(there, Some(delay));
}

/// Neither a block that is switched there nor a save is part of trying amps.
#[test]
fn what_is_done_on_the_pedal_ends_stepping_through_amps() {
    const SAVED: i64 = 5;
    let mut rig = Rig::new("step-pedal");
    let first = rig.pedal.state().blocks[0].clone();
    let (own, _) = model(&first.name);
    let step = |rig: &mut Rig, name: &str| {
        let (amp, cab) = model(name);
        rig.pedal.before_change(Some(Turning::Model(first.id)));
        rig.pedal.change_block(first.id, amp, cab).unwrap();
        rig.pedal.after_change(true);
        rig.settle();
        assert!(rig.pedal.began_with(first.id, own));
    };
    step(&mut rig, "Brit Plexi Nrm");
    let was_on = rig.xl().sound().slots[2].enabled;
    {
        let mut xl = rig.xl();
        xl.switch(2, !was_on);
        xl.announce(BLOCK);
    }
    rig.pedal.catch_up().unwrap();
    assert!(!rig.pedal.began_with(first.id, own));
    rig.pedal.step(Way::Back).unwrap();
    rig.settle();
    assert_eq!(rig.xl().sound().slots[2].enabled, was_on);
    rig.pedal.step(Way::Back).unwrap();
    assert_eq!(rig.settle().blocks[0], first);

    step(&mut rig, "Brit Plexi Nrm");
    {
        let mut xl = rig.xl();
        xl.stored[0].1 = Some(xl.buffer.clone());
        xl.announce(SAVED);
    }
    rig.pedal.catch_up().unwrap();
    assert!(!rig.pedal.state().edited);
    assert!(!rig.pedal.began_with(first.id, own));
    let (amp, cab) = model("Brit 2204");
    rig.pedal.before_change(Some(Turning::Model(first.id)));
    rig.pedal.change_block(first.id, amp, cab).unwrap();
    rig.pedal.after_change(true);
    rig.settle();
    rig.pedal.step(Way::Back).unwrap();
    let state = rig.settle();
    assert_eq!(state.blocks[0].name, "Brit Plexi Nrm");
    assert!(!state.edited, "it is what was saved there");
}

/// Something else that was done meanwhile, on the pedal or in the app, does not cost the first amp its sound.
#[test]
fn an_arrow_brings_an_amp_back_as_it_was_left() {
    let mut rig = Rig::new("step-again");
    let (id, param) = {
        let first = &rig.pedal.state().blocks[0];
        (first.id, first.params[0].id)
    };
    rig.pedal.set_param(id, param, 0.3).unwrap();
    let state = rig.settle();
    let first = state.blocks[0].clone();
    let engine = Engine::start(Box::new(rig.take_pedal()));
    let now = || -> serde_json::Value { serde_json::from_str(&engine.state.borrow()).unwrap() };
    let epoch = || now()["epoch"].as_u64().unwrap();
    let has_cab = state.blocks.iter().any(|b| b.part_of == Some(id));
    let left = now()["blocks"][0]["params"].clone();
    // Do it, and wait until the block is that one, on or off.
    let send = |command, name: &str, is_on: bool| {
        let done = engine.send(command).unwrap().blocking_recv().unwrap();
        done.unwrap();
        let give_up = Instant::now() + Duration::from_secs(5);
        while now()["blocks"][0]["name"] != name || now()["blocks"][0]["enabled"] != is_on {
            assert!(Instant::now() < give_up, "{}", now()["blocks"][0]);
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let step = |name: &str, is_on| {
        let (model, cab) = model(name);
        let command = Command::ChangeBlock {
            epoch: epoch(),
            block: id,
            model,
            cab: cab.filter(|_| has_cab),
            keep: false,
            step: true,
            knobs: vec![],
            paired: None,
        };
        send(command, name, is_on);
    };
    step("Brit Plexi Nrm", true);
    let was_on = rig.xl().sound().slots[2].enabled;
    {
        let mut xl = rig.xl();
        xl.switch(2, !was_on);
        xl.announce(BLOCK);
    }
    step("Brit 2204", true);
    // The amp itself is switched off, and stays off.
    let off = Command::SetEnabled {
        epoch: epoch(),
        block: id,
        enabled: false,
    };
    send(off, "Brit 2204", false);
    // There may be no room for it any more. The pedal has the last word, and nothing is lost by asking.
    rig.xl().refuse.insert(op::SET_MODEL, -1);
    let (own, cab) = model(&first.name);
    let outcome = engine.send(Command::ChangeBlock {
        epoch: epoch(),
        block: id,
        model: own,
        cab: cab.filter(|_| has_cab),
        keep: false,
        step: true,
        knobs: vec![],
        paired: None,
    });
    outcome.unwrap().blocking_recv().unwrap().unwrap_err();
    rig.xl().refuse.clear();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(now()["blocks"][0]["name"], "Brit 2204");
    assert_eq!(now()["can_undo"], true);
    step(&first.name, false);
    assert_eq!(
        rig.xl().asked(op::WRITE_PRESET),
        0,
        "the whole preset might not fit any more"
    );
    let back = now()["blocks"][0].clone();
    engine.stop();
    assert_eq!(back["params"], left);
    let slots = rig.xl().sound().slots;
    assert_eq!(
        slots[2].enabled, !was_on,
        "what was done on the pedal stays"
    );
}

/// Somebody paired the amp with the cab of another one elsewhere, which the arrows cannot. It comes back with its
/// own, and that is not given the microphone of the other.
#[test]
fn a_cab_does_not_get_the_controls_of_another_one() {
    let mut rig = Rig::new("step-cab");
    let id = rig.pedal.state().blocks[0].id;
    let (amp, own) = model("US Double Vib");
    let (plexi, other) = model("Brit Plexi Nrm");
    let cab_of = |state: &State| {
        let mut blocks = state.blocks.iter();
        let cab = blocks.find(|b| b.part_of == Some(id)).unwrap();
        (cab.name.clone(), cab.params.clone())
    };
    rig.pedal.change_block(id, amp, own).unwrap();
    let fresh = cab_of(&rig.settle());
    {
        let mut xl = rig.xl();
        xl.place(
            id as usize,
            i64::from(amp),
            i64::from(other.expect("it has a cab")),
        );
        xl.announce(BLOCK);
    }
    let paired = rig.until("the other cab", |s| cab_of(s).0 != fresh.0);
    let cab = paired
        .blocks
        .iter()
        .find(|b| b.part_of == Some(id))
        .unwrap();
    let position = cab.params.iter().find(|p| p.name == "Position").unwrap();
    rig.pedal.set_param(cab.id, position.id, 0.9).unwrap();
    rig.settle();

    let engine = Engine::start(Box::new(rig.take_pedal()));
    let now = || -> serde_json::Value { serde_json::from_str(&engine.state.borrow()).unwrap() };
    let step = |model, cab, name: &str| {
        let done = engine.send(Command::ChangeBlock {
            epoch: now()["epoch"].as_u64().unwrap(),
            block: id,
            model,
            cab,
            keep: false,
            step: true,
            knobs: vec![],
            paired: None,
        });
        done.unwrap().blocking_recv().unwrap().unwrap();
        let give_up = Instant::now() + Duration::from_secs(5);
        while now()["blocks"][0]["name"] != name {
            assert!(Instant::now() < give_up, "{}", now()["blocks"][0]);
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    step(plexi, other, "Brit Plexi Nrm");
    // Something else is done, so that this is no longer one run.
    let tempo = Command::SetTempo {
        epoch: now()["epoch"].as_u64().unwrap(),
        bpm: 97.0,
    };
    engine
        .send(tempo)
        .unwrap()
        .blocking_recv()
        .unwrap()
        .unwrap();
    step(amp, own, "US Double Vib");
    let blocks = now()["blocks"].clone();
    engine.stop();
    let mut blocks = blocks.as_array().unwrap().iter();
    let cab = blocks.find(|b| b["part_of"] == id).unwrap();
    assert_eq!(cab["name"], fresh.0.as_str());
    let texts = cab["params"].as_array().unwrap().iter();
    let texts: Vec<_> = texts.map(|p| p["text"].as_str()).collect();
    let wanted: Vec<_> = fresh.1.iter().map(|p| p.text.as_deref()).collect();
    assert_eq!(texts, wanted);
}

/// Where a pedal had moved it to, such as a volume at zero, a control would stay without anything to move it.
#[test]
fn an_amp_with_a_control_on_a_pedal_is_a_new_one_when_it_comes_back() {
    let mut rig = Rig::new("step-moved");
    let first = rig.pedal.state().blocks[0].clone();
    let (own, cab) = model(&first.name);
    let replace = |rig: &mut Rig, name: &str| {
        let (amp, cab) = model(name);
        rig.pedal.before_change(Some(Turning::Model(first.id)));
        rig.pedal.change_block(first.id, amp, cab).unwrap();
        rig.pedal.after_change(true);
        rig.settle();
    };
    let cab = cab.filter(|_| {
        let mut blocks = rig.pedal.state().blocks.into_iter();
        blocks.any(|b| b.part_of == Some(first.id))
    });
    assert!(rig.pedal.as_left(first.id, own, cab).is_none());
    replace(&mut rig, "Brit Plexi Nrm");
    let left = rig.pedal.as_left(first.id, own, cab).unwrap();
    assert_eq!(left[0].params, first.params);
    rig.pedal.step(Way::Back).unwrap();
    rig.settle();
    let controller = Controller::Pedal(1);
    rig.pedal
        .assign_control(first.id, first.params[0].id, Some(controller))
        .unwrap();
    rig.settle();
    replace(&mut rig, "Brit Plexi Nrm");
    assert!(rig.pedal.as_left(first.id, own, cab).is_none());
}

#[test]
fn a_block_is_changed_for_another() {
    let mut rig = Rig::new("change");
    let before = rig.pedal.state();
    let first = before.blocks[0].id;
    let others = |rig: &Rig| {
        let slots = rig.xl().sound().slots;
        let kept = slots
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != first as usize);
        kept.map(|(_, s)| (s.model, s.paired, s.values.clone()))
            .collect::<Vec<_>>()
    };
    let rest = others(&rig);
    let (drive, _) = model("Scream 808");
    rig.pedal.change_block(first, drive, None).unwrap();
    let state = rig.until("changed", |s| s.blocks[0].name == "Scream 808");
    assert_eq!(
        (state.blocks.len(), state.blocks[0].id),
        (before.blocks.len(), first)
    );
    assert!(state.edited && state.epoch > before.epoch);
    assert_eq!(others(&rig), rest, "nothing else changed");
    assert_eq!(rig.xl().asked(op::CLEAR_BLOCK), 0);

    // An amp brings its cab, and takes it along when it goes.
    let (amp, cab) = model("Brit Plexi Nrm");
    rig.pedal.change_block(first, amp, cab).unwrap();
    let state = rig.until("an amp", |s| s.blocks.len() == before.blocks.len() + 1);
    let half = state.blocks.iter().find(|b| b.part_of == Some(first));
    let half = half.unwrap().id;
    let error = rig.pedal.change_block(half, drive, None).unwrap_err();
    assert!(error.contains("changes with its amp"), "{error}");
    rig.pedal.change_block(first, drive, None).unwrap();
    rig.until("without a cab", |s| s.blocks.len() == before.blocks.len());
}

#[test]
fn a_change_the_pedal_did_not_make_is_noticed() {
    let mut rig = Rig::new("unchanged");
    let first = rig.pedal.state().blocks[0].id;
    let (drive, _) = model("Scream 808");
    let error = rig.pedal.change_block(first, 99999, None).unwrap_err();
    assert!(error.contains("cannot add that"), "{error}");
    assert!(rig.pedal.change_block(77, drive, None).is_err());
    assert_eq!(rig.xl().asked(op::SET_MODEL), 0);
    rig.xl().ignore.insert(op::SET_MODEL);
    let error = rig.pedal.change_block(first, drive, None).unwrap_err();
    assert!(error.contains("did not make that change"), "{error}");
    assert_eq!(rig.settle().blocks[0].name, "Minotaur");
}

#[test]
fn a_deleted_preset_can_be_put_back() {
    let mut rig = Rig::new("delete");
    let version = |rig: &Rig| rig.pedal.state().backups.unwrap().version;
    let before = (rig.xl().stored[1].clone(), version(&rig));
    // Unsaved changes to the one that is playing are not touched.
    rig.pedal.set_tempo(90.0).unwrap();
    rig.pedal.delete_preset(1, "Bypassed").unwrap();
    assert_eq!(rig.xl().stored[1].1, None);
    assert_eq!(rig.pedal.presets()[1].name, "New Preset");
    assert!(
        version(&rig) > before.1,
        "the list of backups is out of date"
    );
    let state = rig.settle();
    assert!(state.edited, "still unsaved");
    assert_eq!((state.preset, state.tempo), (0, 90.0));

    let copy = library(&rig).list().remove(0);
    assert!(copy.replaced);
    rig.pedal.restore(&copy.id, &PRESETS_ONLY, Some(1)).unwrap();
    rig.until("put back", |s| {
        s.backups.as_ref().unwrap().restored.is_some()
    });
    assert_eq!(rig.xl().stored[1], before.0);
    assert_eq!(rig.pedal.presets()[1].name, "Bypassed");
}

#[test]
fn deleting_what_is_playing_leaves_an_empty_preset() {
    let mut rig = Rig::new("delete-playing");
    let name = rig.pedal.presets()[0].name.clone();
    rig.pedal.set_tempo(90.0).unwrap();
    let epoch = rig.pedal.state().epoch;
    rig.pedal.delete_preset(0, &name).unwrap();
    assert!(rig.pedal.state().epoch > epoch);
    let state = rig.settle();
    assert!(!state.edited && state.blocks.is_empty());
    assert_eq!(rig.pedal.presets()[0].name, "New Preset");
}

#[test]
fn a_preset_is_only_deleted_if_it_is_safe_and_the_right_one() {
    let mut rig = Rig::new("delete-refused");
    let stored = rig.xl().stored.clone();
    let refused = |rig: &mut Rig, name: &str, why: &str| {
        let error = rig.pedal.delete_preset(1, name).unwrap_err();
        assert!(error.contains(why), "{error}");
        assert_eq!(rig.xl().stored, stored);
    };
    refused(&mut rig, "Another", "Another preset is in that slot");
    // It says yes, and does nothing.
    rig.xl().ignore.insert(op::CLEAR_SLOT);
    refused(&mut rig, "Bypassed", "did not delete 01B");
    rig.xl().ignore.clear();

    rig.pedal.back_up(false).unwrap();
    refused(&mut rig, "Bypassed", "A backup is being made");
    rig.until("backed up", |s| {
        s.backups.as_ref().unwrap().running.is_none()
    });
    fs::remove_dir_all(&rig.folder).unwrap();
    fs::write(&rig.folder, "in the way").unwrap();
    refused(&mut rig, "Bypassed", "could not be copied first");
    fs::remove_file(&rig.folder).unwrap();

    let empty = rig.xl().stored.iter().position(|s| s.1.is_none());
    let empty = empty.expect("an empty slot");
    let name = rig.pedal.presets()[empty].name.clone();
    let error = rig.pedal.delete_preset(empty, &name).unwrap_err();
    assert!(error.contains("nothing in that slot"), "{error}");
}

/// A move that makes the presets between make room.
fn to(from: usize, to: usize) -> Move {
    Move {
        from,
        to,
        swap: false,
    }
}

#[test]
fn a_moved_preset_makes_the_others_make_room() {
    let mut rig = Rig::new("move-room");
    let before = rig.xl().stored.clone();
    let epoch = rig.pedal.state().epoch;
    let name = before[1].0.clone();
    // What is playing is not touched, nor are its unsaved changes.
    rig.pedal.set_tempo(90.0).unwrap();
    rig.pedal.move_preset(to(1, 4), &name).unwrap();
    assert!(
        rig.pedal.move_preset(to(1, 4), &name).is_err(),
        "one at a time"
    );
    assert_eq!(rig.pedal.moved(), None, "not yet");
    let result = stopped(&mut rig);
    assert_eq!(result.problem, None);
    assert_eq!(result.restored.unwrap(), format!("{name} is in 02A now."));
    assert_eq!(rig.pedal.moved(), Some(to(1, 4)));
    assert_eq!(rig.pedal.moved(), None, "told once");
    let mut wanted = before.clone();
    wanted[1..=4].rotate_left(1);
    let sounds =
        |list: &[(String, Option<Vec<u8>>)]| list.iter().map(|s| s.1.clone()).collect::<Vec<_>>();
    assert_eq!(sounds(&rig.xl().stored), sounds(&wanted));
    assert_eq!(rig.pedal.presets()[4].name, name);
    let state = rig.settle();
    assert!(state.edited && state.preset == 0 && state.epoch == epoch);

    // The one that is playing goes on playing where it is then.
    let playing = before[0].0.clone();
    let swap = Move {
        from: 0,
        to: 4,
        swap: true,
    };
    rig.pedal.move_preset(swap, &playing).unwrap();
    assert_eq!(stopped(&mut rig).problem, None);
    wanted.swap(0, 4);
    assert_eq!(sounds(&rig.xl().stored), sounds(&wanted));
    let state = rig.settle();
    assert!(!state.edited && state.preset == 4 && state.epoch > epoch);

    let copy = library(&rig).list().remove(0);
    assert!(copy.replaced);
}

#[test]
fn a_preset_is_copied_to_a_blank_slot() {
    let mut rig = Rig::new("copy");
    let before = rig.xl().stored.clone();
    let epoch = rig.pedal.state().epoch;
    let blank = PRESETS - 1;
    assert_eq!(before[blank], ("New Preset".into(), None));
    let name = before[0].0.clone();
    // Changes that are not saved stay with the one that is playing.
    rig.pedal.set_tempo(90.0).unwrap();
    rig.pedal.copy_preset(0, blank, &name).unwrap();
    assert!(rig.pedal.copy_preset(0, blank, &name).is_err(), "one only");
    let result = stopped(&mut rig);
    assert_eq!(result.problem, None);
    let said = format!("{name} is in 32D now too.");
    assert_eq!(result.restored.unwrap(), said);
    let mut wanted = before.clone();
    wanted[blank] = before[0].clone();
    assert_eq!(rig.xl().stored, wanted, "and nothing else is different");
    assert_eq!(rig.pedal.presets()[blank].name, name);
    assert_eq!(rig.pedal.moved(), None);
    let state = rig.settle();
    assert!(state.edited && state.preset == 0 && state.epoch == epoch);
}

#[test]
fn a_sound_without_a_name_is_no_unused_slot() {
    let mut rig = Rig::unconnected("unnamed", false, |xl| {
        xl.stored[9].1 = Some(fixture("bypassed"));
        xl.stored[10].1 = Some(fixture("empty"));
    });
    rig.until("found out", |_| true);
    let unused = |rig: &Rig| -> Vec<usize> {
        let presets = rig.pedal.presets().into_iter();
        presets.filter(|p| p.unused).map(|p| p.index).collect()
    };
    look_everywhere(&mut rig);
    let all = unused(&rig);
    assert!(!all.contains(&9), "it has blocks");
    assert!(all.contains(&10) && all.contains(&11), "these have none");
    assert!(!all.contains(&0), "it has a name");

    // Once each, and not over and over.
    let read = rig.xl().asked(op::FETCH_PRESET);
    for _ in 0..20 {
        rig.pedal.poll().unwrap();
    }
    assert_eq!(rig.xl().asked(op::FETCH_PRESET), read);

    // A backup counts it as well.
    let named = rig
        .pedal
        .presets()
        .into_iter()
        .filter(|p| p.name != "New Preset");
    let named = named.count();
    let id = backed_up(&mut rig);
    let list = library(&rig).list();
    let made = list.iter().find(|b| b.id == id).unwrap();
    assert_eq!(made.presets, named + 1);

    // Deleting it makes it one, and saving into one takes it off.
    rig.pedal.delete_preset(9, "New Preset").unwrap();
    assert!(unused(&rig).contains(&9), "at once");
    look_everywhere(&mut rig);
    assert!(unused(&rig).contains(&9));
}

/// Which slots have something in them, where that is known.
fn filled(rig: &Rig) -> Vec<usize> {
    let inside = rig.pedal.inside().into_iter().enumerate();
    inside
        .filter(|(_, gear)| gear.as_ref().is_some_and(|gear| !gear.is_empty()))
        .map(|(index, _)| index)
        .collect()
}

#[test]
fn it_is_known_what_each_slot_has_in_it() {
    let mut rig = Rig::new("inside");
    look_everywhere(&mut rig);
    let inside = rig.pedal.inside();
    assert_eq!(inside.len(), PRESETS);
    assert!(inside.iter().all(Option::is_some), "all were looked into");
    let playing = rig.settle();
    let there = inside[playing.preset].as_ref().unwrap();
    let blocks: Vec<_> = playing.blocks.iter().map(|b| b.name.as_str()).collect();
    let names: Vec<_> = there.iter().map(|gear| gear.name.as_str()).collect();
    assert_eq!(names, blocks);
    let blank = PRESETS - 1;
    assert_eq!(inside[blank].as_deref(), Some(&[][..]));

    // Something else in it, by copying and then by deleting.
    let name = rig.xl().stored[0].0.clone();
    rig.pedal.copy_preset(0, blank, &name).unwrap();
    stopped(&mut rig);
    look_everywhere(&mut rig);
    assert!(filled(&rig).contains(&blank));
    assert_eq!(rig.pedal.inside()[blank], inside[0]);
    rig.pedal.delete_preset(blank, &name).unwrap();
    look_everywhere(&mut rig);
    assert!(!filled(&rig).contains(&blank));

    // And by saving a change.
    let block = rig.settle().blocks[0].id;
    rig.pedal.remove_block(block).unwrap();
    rig.settle();
    look_everywhere(&mut rig);
    assert_eq!(rig.pedal.inside()[0], inside[0], "not saved yet");
    rig.pedal.save().unwrap();
    look_everywhere(&mut rig);
    assert_ne!(rig.pedal.inside()[0], inside[0]);
}

#[test]
fn a_preset_is_never_copied_over_a_sound() {
    let mut rig = Rig::new("copy-over");
    let name = rig.xl().stored[0].0.clone();
    // Somebody built a sound and never gave it a name.
    let blank = PRESETS - 1;
    rig.xl().stored[blank].1 = Some(fixture("bypassed"));
    let before = rig.xl().stored.clone();
    for (to, name, why) in [
        (blank, &*name, "There is a sound in 32D"),
        (1, &*name, "There is a sound in 01B"),
        (blank - 1, "Another", "Nothing was copied"),
    ] {
        let error = rig.pedal.copy_preset(0, to, name).unwrap_err();
        assert!(error.contains(why), "{error}");
    }
    assert_eq!(rig.xl().asked(op::WRITE_SLOT_NAMED), 0);
    assert_eq!(rig.xl().stored, before);
}

#[test]
fn a_move_that_goes_wrong_loses_nothing() {
    let mut rig = Rig::new("move-wrong");
    let before = rig.xl().stored.clone();
    let name = before[1].0.clone();
    for (going, name, why) in [
        (to(1, 0), "Another", "Nothing was moved"),
        (to(1, 1), &*name, "already"),
        (to(1, 500), &*name, "no such slot"),
    ] {
        let error = rig.pedal.move_preset(going, name).unwrap_err();
        assert!(error.contains(why), "{error}");
    }
    // Nothing is written if one of them makes no sense.
    rig.xl().stored[0].1 = Some(b"nonsense".to_vec());
    rig.pedal.move_preset(to(1, 0), &name).unwrap();
    let problem = stopped(&mut rig).problem.unwrap();
    assert!(
        problem.contains("Nothing was moved") && problem.contains("cannot read"),
        "{problem}"
    );
    assert_eq!(rig.xl().asked(op::WRITE_SLOT_NAMED), 0);
    rig.xl().stored = before.clone();

    // Halfway, one of the two is only in the copy.
    rig.pedal.move_preset(to(1, 0), &name).unwrap();
    rig.until("half way", |s| {
        s.backups.as_ref().unwrap().restoring >= Some(60)
    });
    rig.xl().refuse.insert(op::WRITE_SLOT_NAMED, -1);
    let problem = stopped(&mut rig).problem.unwrap();
    assert!(
        problem.contains("Moving stopped after 1 of 2") && problem.contains("newest backup"),
        "{problem}"
    );
    assert_eq!(rig.pedal.moved(), None);
    assert_eq!(
        rig.pedal.presets()[1].name,
        before[0].0,
        "the list says what is there"
    );
    rig.xl().refuse.clear();
    let copy = library(&rig)
        .list()
        .into_iter()
        .find(|b| b.replaced)
        .unwrap();
    rig.pedal.restore(&copy.id, &PRESETS_ONLY, None).unwrap();
    assert_eq!(stopped(&mut rig).problem, None);
    assert_eq!(rig.xl().stored[..2], before[..2]);
}

#[test]
fn a_pedal_is_let_go_of_until_it_is_wanted_again() {
    let mut rig = Rig::new("released");
    rig.pedal.set_tempo(90.0).unwrap();
    rig.pedal.set_connected(false).unwrap();
    let state = rig.pedal.state();
    assert!(state.released && state.blocks.is_empty());
    assert!(state.problem.unwrap().starts_with("Disconnected."));
    let asked = rig.xl().asked(op::LIST_PRESETS);
    std::thread::sleep(Duration::from_millis(50));
    assert!(!rig.pedal.poll().unwrap(), "it is not looked for");
    assert_eq!(rig.xl().asked(op::LIST_PRESETS), asked);
    let error = rig.pedal.set_tempo(80.0).unwrap_err();
    assert!(error.contains("not connected"), "{error}");

    // What was not saved is still there.
    rig.pedal.set_connected(true).unwrap();
    assert!(!rig.pedal.state().released);
    let state = rig.until("connected", |s| s.problem.is_none());
    assert!(state.edited);
    assert_eq!((state.blocks.len(), state.tempo), (6, 90.0));

    // Connecting again also starts over with one that is there.
    rig.pedal.set_connected(true).unwrap();
    rig.until("connected again", |s| s.problem.is_none());

    rig.pedal.back_up(false).unwrap();
    let error = rig.pedal.set_connected(false).unwrap_err();
    assert!(error.contains("A backup is being made"), "{error}");
    assert_eq!(rig.pedal.state().problem, None);
}

/// Presets from a file, for these slots.
fn from_file(presets: Vec<(usize, &str, Sound)>) -> Vec<Incoming> {
    let incoming = |(index, name, sound): (usize, &str, Sound)| Incoming {
        index,
        name: name.into(),
        sound,
        notes: vec![],
    };
    presets.into_iter().map(incoming).collect()
}

/// A preset as HX Edit would describe it: blocks at their places, with settings.
fn recipe() -> Recipe {
    let (drive, _) = model("Minotaur");
    let (amp, cab) = model("US Double Nrm");
    let chosen = |number, values: &[(usize, f32)]| Chosen {
        number,
        values: values.to_vec(),
    };
    Recipe {
        tempo: Some(93.0),
        blocks: vec![
            Placed {
                branch: 0,
                column: 1,
                enabled: false,
                model: chosen(drive, &[(0, 0.25), (1, 0.75)]),
                cab: None,
            },
            Placed {
                branch: 0,
                column: 3,
                enabled: true,
                model: chosen(amp, &[(0, 0.125)]),
                cab: cab.map(|number| chosen(number, &[(0, 1.0)])),
            },
        ],
        fork: None,
    }
}

#[test]
fn a_stored_preset_is_exported() {
    let mut rig = Rig::with("export", true, |_| {});
    let kept = rig.pedal.export(1).unwrap();
    assert_eq!((kept.index, kept.name.as_str()), (1, "Bypassed"));
    assert_eq!(kept.bytes, Some(fixture("bypassed")));
    assert_eq!(rig.pedal.export(9).unwrap().bytes, None);
    assert!(rig.pedal.export(PRESETS).is_err());
    rig.xl().refuse.insert(op::FETCH_PRESET, -3);
    assert!(rig.pedal.export(1).is_err());
    rig.xl().refuse.clear();
    assert!(rig.pedal.export(1).is_ok(), "one refusal is not the end");
    rig.xl().unplugged = true;
    assert!(rig.pedal.export(1).is_err());
    assert!(rig.pedal.state().problem.is_some());
    assert!(rig.pedal.export(1).is_err());
}

#[test]
fn an_exact_copy_is_imported_and_can_be_undone() {
    let mut rig = Rig::new("import");
    let first = rig.xl().stored.clone();
    let epoch = rig.pedal.state().epoch;
    let sounds = vec![
        (0, "Mine", Sound::Exact(fixture("bypassed"))),
        (1, "New Preset", Sound::Empty),
        (9, "Third", Sound::Exact(fixture("full-rig"))),
    ];
    rig.pedal.import(from_file(sounds)).unwrap();
    assert!(rig.pedal.export(0).unwrap_err().contains("imported"));
    let result = stopped(&mut rig);
    assert_eq!(result.problem, None);
    assert_eq!(
        result.restored.unwrap(),
        "3 presets were imported and checked."
    );
    assert_eq!(
        rig.xl().stored[0],
        ("Mine".into(), Some(fixture("bypassed")))
    );
    assert_eq!(rig.xl().stored[1].1, None);
    assert_eq!(
        rig.xl().stored[9],
        ("Third".into(), Some(fixture("full-rig")))
    );
    assert_eq!(
        rig.xl().buffer,
        fixture("bypassed"),
        "the new one is playing"
    );
    assert!(rig.settle().epoch > epoch);

    let kept = library(&rig)
        .list()
        .into_iter()
        .find(|b| b.replaced)
        .unwrap();
    assert_eq!(kept.slots, ["01A", "01B", "03B"]);
    rig.pedal.restore(&kept.id, &PRESETS_ONLY, None).unwrap();
    assert_eq!(stopped(&mut rig).problem, None);
    assert_eq!(rig.xl().stored, first);
}

#[test]
fn a_described_preset_is_put_together() {
    let mut rig = Rig::new("build");
    let before = rig.xl().stored.clone();
    let sounds = vec![(1, "Theirs", Sound::Recipe(recipe()))];
    rig.pedal.import(from_file(sounds)).unwrap();
    let result = stopped(&mut rig);
    assert_eq!(result.problem, None);
    assert_eq!(
        result.restored.unwrap(),
        "1 preset was imported and checked."
    );

    let (name, bytes) = rig.xl().stored[1].clone();
    assert_eq!(name, "Theirs");
    let made = Preset::parse(&bytes.unwrap()).unwrap();
    assert_eq!(made.tempo(), Some(93.0));
    let layout = made.layout();
    let at = |column| &made.slots[layout.slot_of(0, 0, column).unwrap()];
    let (drive, amp) = (at(1), at(3));
    assert_eq!(drive.model, Some(model("Minotaur").0));
    assert_eq!((drive.enabled, amp.enabled), (false, true));
    assert_eq!(drive.values[..2], [0.25, 0.75]);
    assert_eq!((amp.model, amp.paired), {
        let (amp, cab) = model("US Double Nrm");
        (Some(amp), cab)
    });
    assert_eq!((amp.values[0], amp.paired_values[0]), (0.125, 1.0));
    assert_eq!(made.blocks().count(), 2);

    // Back to what was playing, and nothing else changed.
    assert_eq!(rig.xl().playing, 0);
    assert_eq!(Some(rig.xl().buffer.clone()), before[0].1);
    let state = rig.settle();
    assert!(!state.edited && state.preset == 0);
    assert_eq!(rig.xl().stored[2..], before[2..]);
    let kept = library(&rig)
        .list()
        .into_iter()
        .find(|b| b.replaced)
        .unwrap();
    assert_eq!(kept.slots, ["01B"]);
}

#[test]
fn a_preset_with_two_paths_is_put_together() {
    let mut rig = Rig::new("build-paths");
    let mut wanted = recipe();
    wanted.blocks[1].branch = 1;
    wanted.fork = Some((2, 6));
    let sounds = vec![(1, "Theirs", Sound::Recipe(wanted))];
    rig.pedal.import(from_file(sounds)).unwrap();
    let done = stopped(&mut rig);
    assert_eq!(done.problem, None);
    let made = Preset::parse(rig.xl().stored[1].1.as_ref().unwrap()).unwrap();
    // Two positions for each column.
    assert_eq!(fork_of(&made), Some(Fork { split: 4, join: 12 }));
    assert_eq!(made.blocks().count(), 2);
}

/// Putting a preset together takes seconds, and the list of names is on a
/// channel that has nothing to say meanwhile. A real pedal gave up on it.
#[test]
fn putting_a_preset_together_keeps_every_channel_awake() {
    let mut rig = Rig::new("build-awake");
    rig.xl().patience = Some(Duration::from_secs(2));
    rig.xl().pace = Duration::from_millis(200);
    let sounds = vec![(1, "Theirs", Sound::Recipe(recipe()))];
    rig.pedal.import(from_file(sounds)).unwrap();
    let done = stopped(&mut rig);
    assert_eq!(done.problem, None);
    assert_eq!(rig.xl().stored[1].0, "Theirs");
    assert_eq!(rig.pedal.state().preset, 0, "what was playing is back");
}

/// Has the pretend pedal go wrong in some way.
type Spoil = fn(&mut fake::Xl);

#[test]
fn a_preset_that_cannot_be_put_together_goes_back() {
    let too_much = "more processing power";
    let cases: [(&str, Spoil, &str); 4] = [
        (
            "much",
            |xl| {
                xl.refuse.insert(op::SET_MODEL, -306);
            },
            too_much,
        ),
        (
            "knob",
            |xl| {
                xl.ignore.insert(op::SET_PARAM);
            },
            "every setting",
        ),
        (
            "clear",
            |xl| {
                xl.ignore.insert(op::CLEAR_SLOT);
            },
            "did not empty",
        ),
        (
            "store",
            |xl| {
                xl.ignore.insert(op::SAVE_PRESET);
            },
            "was not saved",
        ),
    ];
    for (name, spoil, words) in cases {
        let mut rig = Rig::new(&format!("build-{name}"));
        let before = rig.xl().stored.clone();
        spoil(&mut rig.xl());
        let sounds = vec![(1, "Theirs", Sound::Recipe(recipe()))];
        rig.pedal.import(from_file(sounds)).unwrap();
        let problem = stopped(&mut rig).problem.unwrap();
        assert!(problem.contains(words), "{name}: {problem}");
        assert!(problem.contains("newest backup"), "{name}: {problem}");
        assert_eq!(rig.xl().playing, 0, "{name}");
        assert_eq!(Some(rig.xl().buffer.clone()), before[0].1, "{name}");
        // And the old one can be had back.
        rig.xl().refuse.clear();
        rig.xl().ignore.clear();
        let kept = library(&rig)
            .list()
            .into_iter()
            .find(|b| b.replaced)
            .unwrap();
        rig.pedal.restore(&kept.id, &PRESETS_ONLY, None).unwrap();
        assert_eq!(stopped(&mut rig).problem, None);
        assert_eq!(rig.xl().stored, before, "{name}");
    }
}

#[test]
fn a_block_where_the_pedal_has_no_place_is_refused() {
    let mut rig = Rig::new("build-place");
    for (branch, column) in [(7, 1), (0, 8), (0, 12), (1, 8), (1, usize::MAX)] {
        let mut far = recipe();
        (far.blocks[0].branch, far.blocks[0].column) = (branch, column);
        let sounds = vec![(1, "Theirs", Sound::Recipe(far))];
        rig.pedal.import(from_file(sounds)).unwrap();
        let problem = stopped(&mut rig).problem.unwrap();
        assert!(problem.contains("has none"), "{branch} {column}: {problem}");
    }

    let mut odd = recipe();
    odd.blocks[0].model.values.push((99, 1.0));
    let sounds = vec![(1, "Theirs", Sound::Recipe(odd))];
    rig.pedal.import(from_file(sounds)).unwrap();
    assert!(stopped(&mut rig).problem.unwrap().contains("a control"));
}

#[test]
fn nothing_is_imported_when_the_pedal_may_not_change() {
    let one = || from_file(vec![(0, "Mine", Sound::Empty)]);
    let mut looking = Rig::with("import-looking", true, |_| {});
    assert!(looking.pedal.import(one()).is_err());
    let mut rig = Rig::new("import-not");
    let far = from_file(vec![(PRESETS, "Mine", Sound::Empty)]);
    assert!(rig.pedal.import(far).unwrap_err().contains("fewer slots"));
    rig.pedal.back_up(false).unwrap();
    assert!(rig.pedal.import(one()).unwrap_err().contains("backup"));
    for xl in [looking.xl(), rig.xl()] {
        assert!(CHANGES.iter().all(|&change| xl.asked(change) == 0));
    }
    let mut gone = Rig::unconnected("import-gone", false, |xl| xl.unplugged = true);
    assert!(gone.pedal.import(one()).is_err());
}

/// A pedal that is set up as a new one is.
fn set_up(xl: &mut fake::Xl) {
    for (id, on) in [(27, false), (95, false), (96, true), (129, false)] {
        xl.settings.insert(id, Value::Bool(on));
    }
    for (id, choice) in [(130, 8), (131, 9)] {
        xl.settings.insert(id, Value::Int(choice));
    }
}

#[test]
fn device_settings_are_read_and_changed() {
    let mut rig = Rig::with("settings", false, set_up);
    assert_eq!(rig.pedal.state().settings, settings::new_pedal());
    rig.pedal.set_setting(130, 6).unwrap();
    rig.pedal.set_setting(95, 1).unwrap();
    assert_eq!(rig.xl().settings[&130], Value::Int(6));
    assert_eq!(rig.xl().settings[&95], Value::Bool(true));
    let state = rig.settle();
    assert_eq!((state.settings[&130], state.settings[&95]), (6, 1));
    assert!(!state.edited, "no preset has changed");
    // Somebody used the pedal's own menu.
    rig.xl().settings.insert(129, Value::Bool(true));
    rig.pedal.read_settings().unwrap();
    assert_eq!(rig.pedal.state().settings[&129], 1);
}

#[test]
fn device_settings_the_pedal_does_not_take_are_refused() {
    let mut rig = Rig::with("settings-not", false, |xl| {
        set_up(xl);
        xl.settings.remove(&131);
        // Something no menu here has.
        xl.settings.insert(130, Value::Int(12));
    });
    let known: Vec<u32> = rig.pedal.state().settings.into_keys().collect();
    assert_eq!(known, [27, 95, 96, 129]);
    for (id, value) in [(95, 2), (130, 10), (12, 0), (203, 1)] {
        let problem = rig.pedal.set_setting(id, value).unwrap_err();
        assert!(problem.contains("no such setting"), "{id}: {problem}");
    }
    assert_eq!(rig.xl().asked(op::SET_OBJECT), 0);
    assert!(
        rig.pedal
            .set_setting(131, 1)
            .unwrap_err()
            .contains("did not take")
    );
    rig.xl().ignore.insert(op::SET_OBJECT);
    assert!(
        rig.pedal
            .set_setting(95, 1)
            .unwrap_err()
            .contains("did not take")
    );
    assert_eq!(rig.pedal.state().settings[&95], 0);

    let mut looking = Rig::with("settings-looking", true, set_up);
    assert!(looking.pedal.read_settings().is_ok());
    assert!(looking.pedal.set_setting(95, 1).is_err());
    assert_eq!(looking.xl().asked(op::SET_OBJECT), 0);
    looking.xl().unplugged = true;
    assert!(looking.pedal.read_settings().is_err());
}

#[test]
fn restored_device_settings_are_shown() {
    let mut rig = Rig::with("settings-restored", false, set_up);
    rig.pedal.back_up(true).unwrap();
    rig.until("it is made", |s| s.backups.as_ref().unwrap().version > 0);
    rig.pedal.set_setting(130, 2).unwrap();
    let id = library(&rig).list()[0].id.clone();
    rig.pedal.restore(&id, &[Part::Settings], None).unwrap();
    assert!(rig.pedal.read_settings().unwrap_err().contains("restored"));
    assert_eq!(stopped(&mut rig).problem, None);
    assert_eq!(rig.pedal.state().settings, settings::new_pedal());
}

/// The impulse responses on the pedal as the app shows them.
fn shelf(rig: &Rig) -> Vec<(u8, String)> {
    let responses = rig.pedal.state().responses.into_iter();
    responses.map(|r| (r.slot, r.name)).collect()
}

fn response(slot: u8, name: &str, start: f32) -> NewResponse {
    let mut samples = vec![0.0; 2048];
    samples[0] = start;
    NewResponse {
        slot,
        name: name.into(),
        samples,
    }
}

#[test]
fn impulse_responses_are_installed_and_can_be_put_back() {
    let mut rig = Rig::new("ir-install");
    rig.pedal.read_responses().unwrap();
    let before = rig.xl().responses.clone();
    let slots: Vec<u8> = before.keys().map(|slot| *slot as u8).collect();
    assert_eq!(shelf(&rig).iter().map(|r| r.0).collect::<Vec<_>>(), slots);

    let new = vec![
        response(slots[0], "Mesa", 0.5),
        response(100, "Orange", 0.25),
    ];
    rig.pedal.install_responses(new).unwrap();
    let result = stopped(&mut rig);
    assert_eq!(
        result.restored.unwrap(),
        "2 impulse responses were imported and checked."
    );
    assert_eq!(rig.xl().responses[&100].0, "Orange");
    assert_eq!(rig.xl().responses[&100].1[0], 0.25);
    assert!(shelf(&rig).contains(&(slots[0], "Mesa".into())));
    assert!(shelf(&rig).contains(&(100, "Orange".into())));

    // The one that was replaced is among the backups.
    let kept = library(&rig).list().remove(0);
    assert!(kept.replaced);
    assert_eq!(kept.responses.len(), 1);
    rig.pedal
        .restore(&kept.id, &[Part::Responses], None)
        .unwrap();
    assert_eq!(stopped(&mut rig).problem, None);
    let there = rig.xl().responses[&i64::from(slots[0])].clone();
    assert_eq!(there.0, before[&i64::from(slots[0])].0);
    assert_eq!(there.1[..3], before[&i64::from(slots[0])].1[..3]);
}

/// Copies of just the impulse responses, by the names of what is in each, oldest first.
fn copies_of_responses(rig: &Rig) -> Vec<Vec<String>> {
    let mut list = library(rig).list();
    list.reverse();
    let only = |b: &firewalker::backup::Summary| b.slots.is_empty() && !b.replaced;
    let list = list.into_iter().filter(only);
    list.map(|b| b.responses).collect()
}

/// Ask for a copy, as is done every minute, and give it time.
fn keep(rig: &mut Rig) {
    rig.pedal.keep_responses().unwrap();
    rig.settle();
}

#[test]
fn impulse_responses_are_copied_whenever_they_changed() {
    let mut rig = Rig::new("ir-keep");
    rig.settle();
    assert_eq!(copies_of_responses(&rig).len(), 0, "not before it is asked");
    keep(&mut rig);
    assert_eq!(copies_of_responses(&rig), [["Room", "Best/IR"]]);
    let backups = rig.pedal.state().backups.unwrap();
    assert_eq!((backups.latest, backups.running), (None, None));
    assert_eq!(backups.version, 1, "the list on the phone is out of date");

    // Nothing changed, so the pedal is not even asked again.
    let asked = rig.xl().requests.len();
    keep(&mut rig);
    rig.xl().requests.drain(..asked);
    let sounds = |rig: &Rig| rig.xl().asked(op::IR_SAMPLES);
    assert_eq!(sounds(&rig), 0);
    // Another program can have been at it, but was not.
    rig.restart();
    keep(&mut rig);
    assert_eq!(sounds(&rig), 2);
    assert_eq!(copies_of_responses(&rig).len(), 1);

    // The same name with another sound, a new name, and one that is gone.
    rig.pedal
        .install_responses(vec![response(1, "Room", 0.9)])
        .unwrap();
    assert_eq!(stopped(&mut rig).problem, None);
    keep(&mut rig);
    rig.pedal.rename_response(1, "Room", "Hall").unwrap();
    keep(&mut rig);
    rig.pedal.delete_response(3, "Best/IR").unwrap();
    keep(&mut rig);
    let copies = copies_of_responses(&rig);
    assert_eq!(copies[1..3], [["Room", "Best/IR"], ["Hall", "Best/IR"]]);
    assert_eq!(copies[3..], [["Hall"]]);

    // With none left there is nothing to keep.
    rig.pedal.delete_response(1, "Hall").unwrap();
    keep(&mut rig);
    assert_eq!(copies_of_responses(&rig).len(), 4);

    // And one is put back like any other backup.
    let first = library(&rig).list().pop().unwrap().id;
    let parts = [Part::Responses];
    rig.pedal.restore(&first, &parts, None).unwrap();
    assert_eq!(stopped(&mut rig).problem, None);
    let names: Vec<_> = shelf(&rig).into_iter().map(|(_, name)| name).collect();
    assert_eq!(names, ["Room", "Best/IR"]);
}

#[test]
fn copying_impulse_responses_gives_way() {
    let mut rig = Rig::new("ir-keep-later");
    // A whole backup has them too, so there is no need for another copy.
    made(&mut rig, true);
    keep(&mut rig);
    assert_eq!(copies_of_responses(&rig).len(), 0);

    // It is in nobody's way, and begins again after they changed meanwhile.
    rig.restart();
    rig.pedal.keep_responses().unwrap();
    rig.pedal.rename_response(1, "Room", "Hall").unwrap();
    rig.settle();
    assert_eq!(copies_of_responses(&rig).len(), 0);
    keep(&mut rig);
    assert_eq!(copies_of_responses(&rig), [["Hall", "Best/IR"]]);

    // Renamed by somebody else while they are read.
    rig.restart();
    rig.pedal.keep_responses().unwrap();
    rig.xl().responses.get_mut(&1).unwrap().0 = "Attic".into();
    rig.settle();
    assert_eq!(copies_of_responses(&rig).len(), 1);

    // The pedal refuses, or is gone: that is no news for anybody.
    rig.xl().refuse.insert(op::IR_SAMPLES, -3);
    keep(&mut rig);
    assert_eq!(copies_of_responses(&rig).len(), 1);
    assert_eq!(rig.pedal.state().backups.unwrap().problem, None);
    rig.xl().refuse.clear();
    keep(&mut rig);
    assert_eq!(copies_of_responses(&rig).len(), 2);
    rig.pedal.set_connected(false).unwrap();
    rig.pedal.keep_responses().unwrap();
}

#[test]
fn an_impulse_response_that_arrives_wrong_is_noticed() {
    let mut rig = Rig::with("ir-wrong", false, |xl| xl.spoil_sounds = true);
    rig.pedal
        .install_responses(vec![response(100, "Mesa", 0.5)])
        .unwrap();
    let problem = stopped(&mut rig).problem.unwrap();
    assert!(
        problem.contains("Mesa does not match the file"),
        "{problem}"
    );
    assert!(shelf(&rig).is_empty(), "nobody has looked yet");
}

#[test]
fn impulse_responses_are_renamed_and_deleted() {
    let mut rig = Rig::new("ir-change");
    rig.pedal.read_responses().unwrap();
    let (slot, name) = shelf(&rig)[0].clone();
    let place = i64::from(slot);
    let sound = rig.xl().responses[&place].1.clone();
    rig.pedal
        .rename_response(slot, &name, " Big Room ")
        .unwrap();
    assert_eq!(shelf(&rig)[0], (slot, "Big Room".into()));
    assert_eq!(rig.xl().responses[&place], ("Big Room".into(), sound));

    // Somebody else changed it meanwhile.
    for refused in [
        rig.pedal.rename_response(slot, &name, "Other"),
        rig.pedal.delete_response(slot, &name),
        rig.pedal.delete_response(99, "Big Room"),
    ] {
        assert!(refused.unwrap_err().contains("Another IR"));
    }
    assert!(rig.pedal.rename_response(slot, "Big Room", " ").is_err());

    let version = rig.pedal.state().backups.unwrap().version;
    rig.pedal.delete_response(slot, "Big Room").unwrap();
    assert!(!rig.xl().responses.contains_key(&place));
    assert!(shelf(&rig).iter().all(|r| r.0 != slot));
    assert!(rig.pedal.state().backups.unwrap().version > version);
    let kept = library(&rig).list().remove(0);
    assert_eq!(kept.responses, ["Big Room"]);
    rig.pedal
        .restore(&kept.id, &[Part::Responses], None)
        .unwrap();
    assert_eq!(stopped(&mut rig).problem, None);
    assert_eq!(shelf(&rig)[0], (slot, "Big Room".into()));
}

#[test]
fn an_impulse_response_only_changes_when_that_is_safe() {
    let mut rig = Rig::new("ir-safe");
    rig.pedal.read_responses().unwrap();
    let (slot, name) = shelf(&rig)[0].clone();
    rig.xl().ignore.insert(op::RENAME_IR);
    let refused = rig.pedal.rename_response(slot, &name, "Other").unwrap_err();
    assert!(refused.contains("did not take"), "{refused}");
    assert_eq!(shelf(&rig)[0].1, name);

    // Nothing is deleted that could not be copied.
    fs::remove_dir_all(&rig.folder).ok();
    fs::write(&rig.folder, "in the way").unwrap();
    let refused = rig.pedal.delete_response(slot, &name).unwrap_err();
    assert!(refused.contains("could not be copied"), "{refused}");
    fs::remove_file(&rig.folder).unwrap();
    assert_eq!(rig.xl().asked(op::CLEAR_IR), 0);

    rig.pedal.back_up(false).unwrap();
    let new = || vec![response(100, "Mesa", 0.5)];
    assert!(
        rig.pedal
            .install_responses(new())
            .unwrap_err()
            .contains("backup")
    );
    assert!(rig.pedal.delete_response(slot, &name).is_err());
    assert!(rig.pedal.rename_response(slot, &name, "Other").is_err());

    let mut looking = Rig::with("ir-looking", true, |_| {});
    looking.pedal.read_responses().unwrap();
    assert!(!shelf(&looking).is_empty(), "looking is fine");
    assert!(looking.pedal.install_responses(new()).is_err());
    assert!(looking.pedal.delete_response(slot, &name).is_err());
    assert!(looking.pedal.rename_response(slot, &name, "Other").is_err());
    let xl = looking.xl();
    assert!(CHANGES.iter().all(|&change| xl.asked(change) == 0));
}

#[test]
fn an_impulse_response_the_pedal_keeps_is_not_called_deleted() {
    let mut rig = Rig::with("ir-stays", false, |xl| {
        xl.ignore.insert(op::CLEAR_IR);
    });
    rig.pedal.read_responses().unwrap();
    let (slot, name) = shelf(&rig)[0].clone();
    let refused = rig.pedal.delete_response(slot, &name).unwrap_err();
    assert!(refused.contains("did not delete"), "{refused}");
    assert_eq!(shelf(&rig)[0].1, name);
}

#[test]
fn the_pedal_says_which_firmware_it_has() {
    let rig = Rig::new("firmware");
    assert_eq!(rig.pedal.state().firmware.as_deref(), Some("3.80"));
    // None of these is a version, so none is made up.
    let spoil: [fn(&mut Vec<u8>); 5] = [
        Vec::clear,
        |said| said.truncate(26),
        |said| said[9] = b'X',
        |said| said[26] = 0xfa,
        |said| said[27] = 0,
    ];
    for (number, spoil) in spoil.into_iter().enumerate() {
        let name = format!("firmware-{number}");
        let rig = Rig::with(&name, false, |xl| spoil(&mut xl.introduction));
        assert_eq!(rig.pedal.state().firmware, None, "{number}");
    }
}

#[test]
fn the_pedals_tuner_is_no_fault_and_hides_nothing() {
    let mut rig = Rig::new("tuner");
    let reads = rig.xl().asked(op::READ_PRESET);
    for _ in 0..20 {
        rig.xl().tuner();
        rig.pedal.poll().unwrap();
    }
    rig.xl().tuner();
    rig.pedal.set_enabled(1, false).unwrap();
    assert_eq!(rig.pedal.state().problem, None);
    let reads_for_the_edit = 1;
    rig.settle();
    assert!(rig.xl().asked(op::READ_PRESET) <= reads + reads_for_the_edit);

    // Another preset is loaded behind it. The next edit was meant for the one before.
    rig.xl().announce_with_tuner(KNOB);
    rig.pedal.poll().unwrap();
    {
        let mut xl = rig.xl();
        xl.load(1);
        xl.announce(LOADED);
    }
    let sent = rig.xl().asked(op::SET_ENABLED);
    let answer = rig.pedal.set_enabled(1, false);
    assert!(answer.unwrap_err().contains("changing just then"));
    assert_eq!(rig.xl().asked(op::SET_ENABLED), sent);
}

#[test]
fn an_edit_never_reaches_another_preset_while_a_track_plays() {
    let mut rig = Rig::new("calm-edit");
    let _kept = rig.keep_calm();
    rig.settle();
    // It rests after a look without news.
    while rig.pedal.poll().unwrap() {}
    {
        let mut xl = rig.xl();
        xl.load(1);
        xl.announce(LOADED);
    }
    let sent = rig.xl().asked(op::SET_ENABLED);
    let answer = rig.pedal.set_enabled(1, false);
    assert!(answer.unwrap_err().contains("changing just then"));
    assert_eq!(rig.xl().asked(op::SET_ENABLED), sent);
    // And what is new is there in a moment.
    rig.until("the other preset", |state| state.preset == 1);
    rig.settle();
    rig.pedal.set_enabled(1, false).unwrap();
}

#[test]
fn other_news_before_it_does_not_hide_another_preset_from_an_edit() {
    let mut rig = Rig::new("news-in-a-row");
    rig.settle();
    {
        let mut xl = rig.xl();
        xl.announce(KNOB);
        xl.announce(KNOB);
        xl.load(1);
        xl.announce(LOADED);
    }
    let answer = rig.pedal.set_enabled(1, false);
    assert!(answer.unwrap_err().contains("changing just then"));
}

#[test]
fn a_sign_of_life_does_not_hide_another_preset_from_an_edit() {
    let mut rig = Rig::new("sign-of-life");
    rig.settle();
    {
        let mut xl = rig.xl();
        xl.say_nothing_new();
        xl.load(1);
        xl.announce(LOADED);
    }
    let sent = rig.xl().asked(op::SET_ENABLED);
    let answer = rig.pedal.set_enabled(1, false);
    assert!(answer.unwrap_err().contains("changing just then"));
    assert_eq!(rig.xl().asked(op::SET_ENABLED), sent);
}

#[test]
fn all_that_the_pedal_says_is_read_while_a_track_plays() {
    let mut rig = Rig::new("calm-queue");
    let _kept = rig.keep_calm();
    rig.settle();
    for _ in 0..4 {
        for _ in 0..3 {
            rig.xl().say_nothing_new();
        }
        rig.settle();
        assert_eq!(rig.xl().unread(), 0);
    }
}
