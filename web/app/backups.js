/* The Backups page, and restoring from one. */

let listedVersion = null; // of the list on screen

/** How backing up and restoring are going, in words. */
function backupsInWords({ running, restoring, latest, checked, stopped, problem, restored }) {
  if (running !== null) return `Copying and checking… ${running}%`;
  if (restoring !== null) return `Writing to the pedal… ${restoring}%. Leave it alone until this is done.`;
  const last = latest ? `Last backed up ${when(latest)}.` : "Nothing has been backed up yet.";
  const same = checked > latest && `Nothing was new ${when(checked)}.`;
  const why = stopped && `There has been no new one for days. ${stopped} Tap Full system backup to make one now.`;
  return asOnPedal([problem, restored, last, same, why].filter(Boolean).join(" "));
}

/** How it is going, and which buttons can be used meanwhile. */
function drawBackups() {
  const { backups } = state;
  $("back-up").hidden = !backups;
  if (!backups) {
    drawStopped();
    for (const id of ["backup-status", "backup-summary"]) write(id, "Backups need a real pedal.");
    return;
  }
  drawStopped();
  const { running, restoring, version } = backups;
  const words = backupsInWords(backups);
  write("backup-status", words);
  write("backup-summary", words);
  const isBusy = running !== null || restoring !== null;
  $("backup-progress").hidden = !isBusy;
  $("backup-progress").value = running ?? restoring ?? 0;
  for (const button of $("back-up").children) button.disabled = isBusy;
  for (const button of $("backup").querySelectorAll("[data-restore]")) button.disabled = isBusy || state.read_only;
  if (pageNow() === "backups" && listedVersion !== version) loadBackups();
}

let isRemoteStopped = false; // copying to S3 has failed for a day or more
let remoteLookedAt = 0; // when that was asked last

/** Say on the Live page that nothing is backed up any more, as few people look under Settings. */
function drawStopped() {
  if (!offline && Date.now() - remoteLookedAt > 3600000) lookAtRemote();
  const isLocal = Boolean(state.backups?.stopped);
  const isRemote = isRemoteStopped && !offline;
  $("backups-stopped").hidden = !isLocal && !isRemote;
  write("backups-stopped", `${isLocal ? "Backups have" : "Copying to S3 has"} stopped. See why`);
  $("backups-stopped").onclick = () => openPage(isLocal ? "backups" : "remote");
}

/** Ask whether copying to S3 has stopped, once an hour. */
async function lookAtRemote() {
  remoteLookedAt = Date.now();
  isRemoteStopped = Boolean((await ask("/remote"))?.stopped);
  if (state) drawStopped();
}

$("back-up-presets").onclick = () => send({ type: "back_up" });
$("back-up-all").onclick = () => send({ type: "back_up", full: true });

/** What a backup has besides presets, in words. */
const extras = ({ settings, responses, favorites }) => [
  ...settings ? [plural(settings, "global setting")] : [],
  ...responses.length ? [plural(responses.length, "impulse response")] : [],
  ...favorites.length ? [plural(favorites.length, "favorite block")] : [],
];

/** What is in a backup, for the list. */
function contents(backup) {
  const { full, replaced, slots, automatic } = backup;
  if (!replaced && !slots.length) return `Impulse responses (${backup.responses.length})`;
  if (!replaced && !full) return `All presets (${backup.presets})`;
  if (full) {
    const all = [plural(backup.presets, "preset"), ...extras(backup)].join(", ");
    return `${automatic ? "Automatic" : "Full system"}: ${all}`;
  }
  const places = slots.length > 6 ? [plural(slots.length, "slot")] : slots.map(asOnPedal);
  return `Replaced or deleted: ${[...places, ...extras(backup)].join(", ")}`;
}

/** Fetch the list of backups and show it. */
async function loadBackups() {
  if (!state?.backups) return;
  listedVersion = state.backups.version;
  loadMost();
  loadMostVersions();
  const list = await ask("/backups");
  if (!list) {
    const words = "The list could not be loaded. Open this page again.";
    $("backup-list").replaceChildren(element("p", { textContent: words }));
    return;
  }
  $("backup-list").replaceChildren(...list.map((backup) =>
    element("button", { type: "button", onclick: () => openBackup(backup) },
      element("span", { textContent: when(backup.taken) }),
      element("span", { className: "what", textContent: contents(backup) }))));
}

let mostKept = null; // how many backups are kept at most, or null for all of them

/** Show how many backups are kept, and whether S3 lets the old ones go. */
async function loadMost() {
  const [kept, remote] = await Promise.all([ask("/most-backups"), ask("/remote")]);
  $("keep-most").hidden = !kept || !state?.backups;
  if (!kept) return;
  mostKept = kept.most;
  // One chosen in another way is shown too.
  const isListed = [...$("most-backups").options].some(({ value }) => value === String(mostKept ?? ""));
  if (!isListed) {
    $("most-backups").append(element("option", { value: mostKept, textContent: `${mostKept} backups` }));
  }
  $("most-backups").value = mostKept ?? "";
  $("keep-most-problem").hidden = !remote?.may_not_delete;
  write("keep-most-problem", "The old ones stay on S3, because the server's key may not delete there. It needs"
    + " permission to delete (s3:DeleteObject).");
}

/** Keep so many from now on. */
async function keepMost(most) {
  try {
    const answer = await fetch("/most-backups", {
      method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ most }),
    });
    if (!answer.ok) say((await answer.json()).problem);
  } catch {
    say("The server did not answer. Try again.");
  }
  loadMost();
}

/** Ask before old backups go, as nobody can bring them back. */
async function chooseMost() {
  const most = Number($("most-backups").value) || null;
  $("most-backups").value = mostKept ?? ""; // until somebody said yes
  if (!most) return keepMost(null);
  // Another phone can have chosen something else since this page was opened.
  const [now, count, remote] = await Promise.all([ask("/most-backups"), ask(`/most-backups/${most}`), ask("/remote")]);
  if (!now || !count || !remote) return say("The server did not answer. Try again.");
  const { going, until } = count;
  // Without a zone in it, a phone elsewhere shows the server's day, as the folder has it.
  const day = until && new Date(until).toLocaleDateString([], { dateStyle: "medium" });
  const isOnS3 = remote.enabled;
  // Keeping more than before deletes nothing, on S3 either.
  const isMore = now.most !== null && most >= now.most;
  if (!going && (!isOnS3 || isMore)) return keepMost(most);
  askBeforeFewer(`Keep only ${most} backups?`, [
    going ? `This deletes ${going === 1 ? "an old backup" : `${going} old backups`} from the server, up to ${day}.`
      : "Nothing is deleted from the server now.",
    isOnS3 && `On S3 only ${most} stay, too.`,
    "From then on, each new backup pushes out an old one, also one you made yourself. Earlier versions of a preset that"
      + " were only in it go too. This cannot be undone.",
  ], going ? `Delete ${going}` : `Keep ${most}`, () => keepMost(most));
}
$("most-backups").onchange = chooseMost;
$("cancel-fewer").onclick = () => $("fewer-backups").close();

/** Ask whether old ones may go, in these sentences. Those that are not true are left out. */
function askBeforeFewer(title, sentences, yes, go) {
  $("fewer-backups-title").textContent = title;
  $("fewer-backups-text").textContent = sentences.filter(Boolean).join(" ");
  $("confirm-fewer").textContent = yes;
  $("confirm-fewer").onclick = () => {
    $("fewer-backups").close();
    go();
  };
  $("fewer-backups").showModal();
}

/* ---------- How many earlier versions are kept ---------- */

let versionsKept = null; // how many of each preset at most, or null for all, and whether somebody has chosen that

/** Show how many earlier versions are kept. If there are more and nobody said whether they may go, ask that. */
async function loadMostVersions() {
  const kept = await ask("/most-versions");
  versionsKept = kept;
  $("keep-versions").hidden = !kept || !state?.backups;
  const isOpen = Boolean(kept && !kept.chosen && !state?.read_only);
  for (const place of document.querySelectorAll(".too-many-versions")) {
    place.hidden = !isOpen;
    place.replaceChildren(...(isOpen ? questionAboutVersions(kept.most) : []));
  }
  if (kept) drawMostVersions();
}

/** What the list of choices shows. */
function drawMostVersions() {
  const { most, chosen } = versionsKept;
  const value = chosen ? String(most ?? "") : "ask";
  // One chosen in another way is shown too.
  if (![...$("most-versions").options].some((option) => option.value === value)) {
    $("most-versions").append(element("option", { value, textContent: inVersions(most) }));
  }
  $("most-versions").value = value;
}

const inVersions = (count) => `${count} ${count === 1 ? "version" : "versions"}`;

/** Nothing is deleted until one of these is tapped. */
function questionAboutVersions(most) {
  return [
    element("p", { textContent: `Some presets may have more than ${most} earlier versions. Nothing is deleted until`
      + " you choose." }),
    element("div", { className: "pair" },
      element("button", { type: "button", textContent: `Keep ${most}`, onclick: () => chooseVersions(most) }),
      element("button", { type: "button", textContent: "Keep all", onclick: () => keepVersions(null) })),
  ];
}

/** Keep so many of each preset from now on. */
async function keepVersions(most) {
  try {
    const answer = await fetch("/most-versions", {
      method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ most }),
    });
    if (!answer.ok) say((await answer.json()).problem);
  } catch {
    say("The server did not answer. Try again.");
  }
  loadMostVersions();
}

/** Ask before old ones go, as some are the only copy of a sound. `isAgain` if there are more than it just said. */
async function chooseVersions(most, isAgain = false) {
  const [count, remote] = await Promise.all([ask(`/most-versions/${most}`), ask("/remote")]);
  if (!count || !remote) return say("The server did not answer. Try again.");
  const { going, presets: ofPresets, until } = count;
  if (!going) return keepVersions(most);
  // Without a zone in it, a phone elsewhere shows the server's day, as the file has it.
  const day = new Date(until).toLocaleDateString([], { dateStyle: "medium" });
  if (isAgain) say("There are more old versions now. Look at the new number before you delete them.");
  const which = going === 1 ? `one old version from the server. It is from ${day}`
    : `${going} old versions of ${ofPresets === 1 ? "one preset" : `${ofPresets} presets`} from the server. The newest`
      + ` of them is from ${day}`;
  askBeforeFewer(`Keep only ${inVersions(most)} of each preset?`, [
    `This deletes ${which}. The presets on the pedal stay as they are.`,
    remote.enabled && "What was copied to S3 stays there.",
    "From then on, when a preset has more, its oldest go without a question. This cannot be undone.",
  ], `Delete ${going}`, async () => {
    // Others can have come while this was open, such as from S3.
    const now = await ask(`/most-versions/${most}`);
    if (!now) return say("The server did not answer. Try again.");
    if (now.going > going) return chooseVersions(most, true);
    keepVersions(most);
  });
}
$("most-versions").onchange = () => {
  const chosen = $("most-versions").value;
  drawMostVersions(); // until somebody said yes
  if (chosen === "") keepVersions(null);
  else if (chosen !== "ask") chooseVersions(Number(chosen));
};

let opened = null; // the backup being looked at

/** Show what is in a backup, to put back some or all of it. */
async function openBackup(backup) {
  opened = backup;
  $("backup-title").textContent = when(backup.taken);
  $("restore-all").hidden = true;
  $("backup-presets").replaceChildren();
  $("backup-parts").replaceChildren();
  $("backup").showModal();
  $("close-backup").focus({ preventScroll: true });
  const stored = await ask(`/backups/${encodeURIComponent(backup.id)}`);
  if (opened !== backup) return; // another one was opened meanwhile
  if (!stored) {
    const words = "It could not be loaded. Try again.";
    $("backup-presets").replaceChildren(element("p", { className: "empty", textContent: words }));
    return;
  }
  const parts = partsIn(backup, stored);
  drawRestoreAll(parts, stored.length);
  // A list of one thing would only repeat the button above it.
  const isMixed = parts.some(({ part }) => part !== "presets");
  $("backup-parts").replaceChildren(...isMixed ? parts.map(partRow) : []);
  drawStored(backup, stored);
  drawBackups(); // for buttons that cannot be used now
}

/** What can be put back from a backup: each part, and what to say before doing so. */
function partsIn(backup, stored) {
  const { settings, responses, favorites: saved, replaced, taken } = backup;
  const empty = stored.filter((p) => !p.file).length;
  const kept = "Ones added since then stay.";
  return [
    {
      part: "presets", count: stored.length, thing: "preset slot",
      question: replaced ? `Put back ${plural(stored.length, "preset")}?` : "Restore every preset?",
      consequences: `This puts ${plural(stored.length, "slot")} back as in the backup from ${when(taken)}.`
        + (empty ? ` Slots that were empty then are emptied: ${plural(empty, "slot")}.` : "")
        + " Slots that are already the same are left alone. Each one that is not takes about a second.",
    },
    {
      part: "settings", count: settings, thing: "global setting",
      consequences: "This puts the pedal's global settings back as they were, such as what its jacks and"
        + " footswitches do.",
    },
    {
      part: "responses", count: responses.length, thing: "impulse response", names: responses,
      consequences: `This puts each impulse response back in the slot it was in. ${kept}`,
    },
    {
      part: "favorites", count: saved.length, thing: "favorite block", names: saved,
      consequences: `This adds favorite blocks that are missing or changed. ${kept}`,
    },
  ].filter(({ count }) => count);
}

/** The button for everything in the backup. */
function drawRestoreAll(parts, slots) {
  const button = $("restore-all");
  const isSeveral = parts.length > 1;
  button.hidden = state.read_only || !parts.length;
  button.textContent = isSeveral || slots === 1 ? "Restore all of it" : `Restore all ${slots}`;
  button.dataset.restore = "all";
  button.onclick = () => {
    if (isSeveral || !slots) {
      const consequences = parts.map((p) => p.consequences).join(" ");
      confirmRestore("Restore all of it?", consequences, { parts: parts.map(({ part }) => part) });
    } else {
      confirmRestore(parts[0].question, parts[0].consequences);
    }
  };
}

/** One part of a backup, with a button for just that. */
function partRow({ part, count, thing, names = [], question, consequences }) {
  const name = plural(count, thing);
  const button = element("button", {
    type: "button", textContent: "Restore", ariaLabel: `Restore ${name}`, hidden: state.read_only,
    onclick: () => confirmRestore(question ?? `Restore ${name}?`, consequences, { parts: [part] }),
  });
  button.dataset.restore = part;
  return element("div", { className: "stored" },
    element("div", {}, element("div", { textContent: name }),
      ...names.length ? [element("div", { className: "now", textContent: names.join(", ") })] : []),
    button);
}

/** The presets in a backup, each with a button to put back just that one. */
function drawStored(backup, stored) {
  const now = (index) => presets.find((p) => p.index === index);
  // Unused slots that still are would only get in the way.
  const isUnused = (p) => !p.file || (!p.has_sound && isNew(now(p.index)));
  const listed = stored.filter((p) => backup.replaced || !isUnused(p));
  const left = stored.length - listed.length;
  const note = `Not listed: ${plural(left, "unused slot")}. Restoring everything includes them.`;
  $("backup-presets").replaceChildren(...listed.map((p) => storedRow(p, now(p.index))),
    ...left ? [element("p", { className: "empty", textContent: note })] : []);
}

/** One preset in a backup. `there` is what its slot has on the pedal. */
function storedRow(preset, there) {
  const now = there?.name;
  const replaced = replacedInWords(there);
  const { index } = preset;
  const label = asOnPedal(preset.label);
  const name = preset.file ? preset.name : "Empty";
  const consequences = preset.file ? `This puts “${name}” in ${label}, in place of ${replaced}.`
    : `This empties ${label}, which now has ${replaced}.`;
  const button = element("button", {
    type: "button", textContent: "Restore", ariaLabel: `Restore ${label} ${name}`, hidden: state.read_only,
    onclick: () => confirmRestore(`Restore ${label}?`, consequences, { index, there }),
  });
  button.dataset.restore = index;
  const isRenamed = now !== undefined && now !== preset.name;
  return element("div", { className: "stored" },
    element("div", {},
      element("div", { className: "label", textContent: label }),
      element("div", { textContent: name }),
      ...isRenamed ? [element("div", { className: "now", textContent: `Now: ${now}` })] : []),
    button);
}

$("close-backup").onclick = () => $("backup").close();

/**
 * Ask before putting back one slot, or all of these parts if there is no index. `hear` plays it instead, if it can.
 * `changes` is what it changes, and `there` what the slot has by the words of the question.
 */
function confirmRestore(question, consequences,
  { index = null, parts = ["presets"], id = opened.id, hear = null, changes = [], there = null } = {}) {
  const loses = state.edited && parts.includes("presets") && (index === null || index === state.preset);
  const { epoch } = state;
  $("restore-title").textContent = question;
  $("restore-text").textContent = `${consequences} What is replaced is copied to the server first, so you can`
    + " put it back from here."
    + (loses ? droppedInWords() : "");
  $("restore-changes").replaceChildren(...listOf(changes));
  $("restore-changes").hidden = !changes.length;
  $("hear-version").hidden = $("hear-text").hidden = !hear;
  $("hear-version").disabled = state.comparing;
  $("hear-version").onclick = hear;
  $("hear-text").textContent = state.comparing ? "To hear it, go back to your changes first."
    : "“Hear it” plays it now and saves nothing. Undo goes back one step.";
  $("confirm-restore").textContent = hear ? "Put back" : "Restore";
  $("confirm-restore").onclick = () => {
    $("restore").close();
    const isVersion = $("versions").open;
    $("versions").close();
    $("backup").close();
    scrollTo(0, 0);
    const now = there && presets[index];
    if (now && (now.name !== there.name || isNew(now) !== isNew(there))) {
      say(`${asOnPedal(now.label)} has ${replacedInWords(now)} now. Look again before you replace it.`);
      return;
    }
    // Somebody else can load another preset meanwhile and change that. The question did not say that this is lost.
    const discard = loses && state.epoch === epoch;
    const isSent = send({ type: "restore", backup: id, parts, index, discard });
    if (isSent && isVersion) askedAt = state.backups.version;
  };
  if (!$("restore").open) $("restore").showModal();
}
$("cancel-restore").onclick = () => $("restore").close();
