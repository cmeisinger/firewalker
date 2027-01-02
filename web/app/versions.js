/* Earlier versions of a preset, and copying it to another slot. */

/* ---------- Earlier versions ---------- */

let versionsOf = null; // the slot whose versions are listed
let wantedVersion = null; // the version that was asked for and does not play yet, and `then`, when it was like that
let wantedRow = null; // the row of the version that was tapped last, whose question opens once it is compared
let askedFor = null; // the version that the last question was about
const questions = new Map(); // what a tap on each listed version does, by its id
let drawnWith = {}; // whether there were unsaved changes when the versions were last drawn, and which backups
let askedAt = null; // the version of the backups when one was put back or copied from here

/** List how the preset in this slot once was, to put one of those back. */
$("open-versions").onclick = async () => {
  const { index, label } = presets[state.preset];
  versionsOf = index;
  wantedRow = askedFor = null;
  $("versions-title").textContent = `Earlier versions of ${asOnPedal(label)}`;
  $("versions-text").textContent = "Looking for them…";
  $("version-list").replaceChildren();
  $("versions").showModal();
  $("close-versions").focus({ preventScroll: true });
  await listVersions();
};
$("close-versions").onclick = () => $("versions").close();

/** Ask the server for the versions of that slot, and list them. */
async function listVersions() {
  const index = versionsOf;
  differences.clear(); // whoever taps meanwhile is not told what was so before
  // The question how many are kept is above the list, and would push it down under somebody's finger.
  const [versions] = await Promise.all([ask(`/versions/${index}`), loadMostVersions()]);
  if (!$("versions").open || versionsOf !== index) return;
  $("versions-text").textContent = versionsInWords(versions);
  comparer.disconnect();
  questions.clear();
  const giveBack = keepFocus($("version-list"));
  $("version-list").replaceChildren(...(versions ?? []).map((version) => versionRow(presets[index], version)));
  for (const row of $("version-list").children) comparer.observe(row);
  giveBack();
  drawVersions();
  askAgainAboutVersion();
}

/** A question that is open, or about to, would say what was so before the list was made anew. */
function askAgainAboutVersion() {
  if (wantedRow) questions.get(wantedRow.dataset.version)?.();
  else if ($("restore").open) {
    const question = questions.get(askedFor);
    if (question) question(true);
    else $("restore").close();
  }
}

const differences = new Map(); // what putting a version back would change, by its id, once somebody saw it

/** That of one version, from what the slot has now to how it was, or `null` if it cannot be told. */
function differenceOf(id) {
  if (!differences.has(id)) {
    const both = ask(`/versions/${versionsOf}/${encodeURIComponent(id)}`);
    differences.set(id, both.then((found) => {
      if (!found) differences.delete(id); // so that the next look asks again
      return found && changesSince(found.now, found.then);
    }));
  }
  return differences.get(id);
}

/** Versions that are the same are not listed, so there is something, such as a knob that snapshots change. */
const UNNAMED = "Changes that cannot be shown here";

/** The first of these changes, as a row has no room for all. */
function changesInShort(changes) {
  if (!changes) return "";
  if (!changes.length) return UNNAMED;
  const left = changes.length - 2;
  const first = changes.slice(0, 2).map(([what, how]) => `${what}: ${how}`).join("; ");
  return left > 0 ? `${first}; and ${left} more` : first;
}

/** Compares only what is on the screen, as each one makes the server ask the pedal. */
const comparer = new IntersectionObserver((seen) => {
  for (const { target: row, isIntersecting } of seen) {
    if (!isIntersecting) continue;
    comparer.unobserve(row);
    differenceOf(row.dataset.version).then((changes) => {
      row.querySelector(".how").textContent = changesInShort(changes);
    });
  }
});

/** Mark the version that is playing, and say so if somebody asked for it. */
function drawVersions() {
  for (const row of $("version-list").children) {
    row.querySelector(".playing").hidden = row.dataset.version !== state.version;
  }
  // Whoever saves or puts one back, here or on another phone, adds one and changes what the others are compared with.
  const { edited, backups } = state;
  const isOld = (drawnWith.edited && !edited) || drawnWith.backups !== backups?.version;
  drawnWith = { edited, backups: backups?.version };
  if (isOld && $("versions").open) listVersions();
  if (!wantedVersion || wantedVersion.id !== state.version) return;
  say(`This is ${wantedVersion.then}. Save keeps it. Undo goes back one step.`, true);
  wantedVersion = null;
  // What was playing may have joined them.
  if ($("versions").open) listVersions();
}

/** What the list of versions says about itself. */
function versionsInWords(versions) {
  if (!versions) return "They could not be loaded. Try again.";
  const limit = versionsKept?.chosen && versionsKept.most
    ? ` It keeps the newest ${versionsKept.most} of each preset, and those in your backups.`
      + " You can choose another number under Settings > Backups." : "";
  const kept = "The server keeps one when you save here, make a backup or let go of unsaved changes, but not when you"
    + ` save on the pedal itself.${limit}`;
  // A copy is made right before a save, so its time is that of the save which replaced it.
  const unsaved = versions.some((version) => version.unsaved) ? " One that was never saved is how it was at that time."
    : "";
  return versions.length
    ? `Tap one to hear it or put it back. Each is how the preset was just before that time.${unsaved} Below each is`
      + ` what would change if you put it back. ${kept}`
    : `There are none yet. ${kept}`;
}

/** One version, which a tap plays or puts back after a question. */
function versionRow(there, { id, taken, name, unsaved }) {
  const { index, label } = there;
  const place = asOnPedal(label);
  const then = `${place} as it was ${unsaved ? "on" : "before"} ${when(taken)}`;
  const hear = () => {
    if (isHeld()) return;
    $("restore").close();
    wantedVersion = { id, then };
    edit({ type: "hear_version", backup: id });
  };
  const ask = async (isAgain = false) => {
    if (!isAgain) wantedRow = row;
    const late = new Promise((resolve) => { setTimeout(resolve, LONGEST_LOOK, null); });
    const changes = await Promise.race([differenceOf(id), late]);
    if (!$("versions").open || !row.isConnected) return;
    // Another one was tapped, or the question was answered meanwhile.
    if (isAgain ? !$("restore").open || askedFor !== id : wantedRow !== row) return;
    wantedRow = null;
    askedFor = id;
    confirmRestore(then, `“Put back” saves “${name}” in ${place}, in place of ${replacedInWords(there)}.`,
      { index, id, hear, there, changes: changes?.length === 0 ? [[UNNAMED, ""]] : changes ?? [] });
  };
  const row = element("button", { type: "button", onclick: () => ask() },
  element("span", { textContent: when(taken) }),
  element("span", { className: "what", textContent: unsaved ? `${name} · Never saved` : name }),
  element("span", { className: "what how" }),
  element("span", { className: "playing", textContent: "Playing now", hidden: true }));
  row.dataset.version = id;
  questions.set(id, ask);
  return row;
}

/** Say how putting one back, or copying one, is going. */
function tellOutcome() {
  const { backups } = state;
  if (askedAt === null || !backups) return;
  if (backups.restoring !== null) say("Writing to the pedal… Leave it alone until this is done.", true);
  else if (backups.version !== askedAt) {
    askedAt = null;
    // A server that was started again knows nothing about it.
    const isGood = backups.problem === null && backups.restored !== null;
    say(backups.problem ?? backups.restored ?? "The server was restarted. Look whether it was done.", isGood);
  }
}

/* ---------- Copying a preset ---------- */

let copyOf = null; // the slot that is copied

/** Ask which unused slot gets a copy of the preset that is playing. */
$("open-copy").onclick = () => {
  const { index, label, name } = presets[state.preset];
  const hasRoom = listUnused($("copy-slot"), index);
  copyOf = index;
  $("copy-title").textContent = `Copy ${asOnPedal(label)} ${name}?`;
  $("copy-slot").hidden = $("confirm-copy").hidden = !hasRoom;
  const edits = state.edited ? " Your unsaved changes do not go along: it is copied as it was last saved." : "";
  $("copy-text").textContent = hasRoom ? "It stays here as well. Only slots called New Preset are listed,"
    + ` and one with a sound in it is never replaced.${edits}`
    : "Every slot has a preset. Delete one that you do not need first.";
  nameCopy();
  $("copy").showModal();
};

/** The button says where it goes. */
function nameCopy() {
  $("confirm-copy").textContent = `Copy to ${$("copy-slot").selectedOptions[0]?.textContent}`;
}
$("copy-slot").onchange = nameCopy;
$("cancel-copy").onclick = () => $("copy").close();
$("confirm-copy").onclick = () => {
  const to = Number($("copy-slot").value);
  const { name } = presets[copyOf];
  $("copy").close();
  if (!send({ type: "copy_preset", from: copyOf, to, name })) return;
  // Only a real pedal takes a while, and says when it is done.
  if (state.backups) askedAt = state.backups.version;
  else say(`${name} is in ${presets[to].label} now too.`, true);
};
