// `node tests/app/run.mjs` runs these, in several browsers at once.
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { cp, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { PassThrough } from "node:stream";
import { after, afterEach, before, beforeEach, test as run } from "node:test";
import { setTimeout as sleep } from "node:timers/promises";

import { HAND_CHECKS, Person, Skipped } from "../real/hand.mjs";
import { Lost, Phone } from "../real/phone.mjs";
import { startBrowser, startServer, until } from "./browser.mjs";

let browser;
let server;
let page;

/** Which tests are for this browser: every so many, from a certain one. */
const [part, parts] = (process.env.PART ?? "0/1").split("/").map(Number);
let number = 0;
const test = (name, work) => {
  if (number++ % parts === part) run(name, { timeout: 60000 }, work);
};

before(async () => { browser = await startBrowser(); });
after(async () => {
  if (process.env.COVERAGE) await writeFile(process.env.COVERAGE, JSON.stringify(browser.coverage.ran.map(Number)));
  await browser?.stop();
});
beforeEach(async () => {
  server = await startServer();
  page = await browser.phone();
});
afterEach(async () => {
  const { mistakes } = page;
  await page.close();
  await server.stop();
  assert.deepEqual(mistakes, [], `the page made mistakes: ${mistakes.join("; ")}`);
});

const enter = async (where) => {
  await page.enter(server.address);
  if (!where) return;
  await page.run((w) => { location.hash = w; }, where);
  await page.until(`the page ${where}`, (w) => !document.querySelector(w).hidden, where);
};
/** What the server says, not what the page shows ahead of it. */
const state = () => page.run(() => state);
const texts = (selector) => page.run((s) => [...document.querySelectorAll(s)].map((n) => n.innerText.trim()), selector);
const count = (selector) => page.run((s) => document.querySelectorAll(s).length, selector);
const card = (id) => `.piece:has(#piece-${id})`;
/** Go to a page by its tab, and wait for it. */
const visit = async (where) => {
  const inside = {
    backups: "system", remote: "system", files: "system", settings: "system", responses: "system", look: "system",
    firmware: "system", updates: "system", wifi: "system", preferences: "settings", colors: "look",
    shortcuts: "system",
  }[where];
  if (inside) await visit(inside);
  if (inside) await page.tap(`#open-${where}`);
  else await page.goTo(where);
  await page.until(`the ${where} page`, (w) => !$(w).hidden, where);
};
/** Whether Gear is a tab, and whether it is in the menu. */
const gearShown = () => page.run(() => !$("menu-gear").hidden);
const openCard = (id) => page.tap(`${card(id)} .toggle`);

/* ---------- Before there is an app ---------- */

/** A folder as HX Edit has it, inside of another one. It is the practice set, without its mark. */
async function pretendHxEdit() {
  const folder = await mkdtemp(join(tmpdir(), "firewalker-hx-edit-"));
  const res = join(folder, "HX Edit", "res");
  await cp("sample-data", res, { recursive: true });
  await rm(join(res, "PRACTICE-SET"));
  await writeFile(join(res, "HX Edit.exe"), "not for the server");
  await writeFile(join(res, "icons_models", "notes.txt"), "nor this");
  return folder;
}
/** Leave the server that was started for this test, for one that asks for Line 6's files. */
const askForFiles = async () => {
  await server.stop();
  server = await startServer({ asks: true });
  page.offline = true; // it looks for the app, which is not there yet, and some of this goes wrong on purpose
  await page.open(server.address);
};
/**
 * The page loads again by itself, so nothing of its script can be used here. Before that, the server has the whole
 * computer write to its disk, and that took one of GitHub's more than 10 s.
 */
const appOpens = () => until("the app",
  () => page.run(() => document.querySelector("#proceed")?.disabled === false).catch(() => false), 40000);
const saysFound = (words) => page.until(words, (w) => $("found").textContent.startsWith(w), words);

test("Line 6's files are copied from a folder, and then the app opens", async () => {
  const folder = await pretendHxEdit();
  await askForFiles();
  await page.until("it can be done here", () => !$("copy").hidden);
  assert.equal(await page.shown("#on-a-phone"), false);
  assert.equal(await page.shown("#broken"), false);
  await page.give("#folder", join(folder, "HX Edit", "res", "icons_models"));
  await saysFound("HX Edit's files are not in that folder.");
  await page.give("#folder", resolve("sample-data"));
  await saysFound("That is the practice set of Firewalker");
  assert.equal(await page.run(() => $("go").disabled), true);
  await page.give("#folder", folder);
  await saysFound("Found ");
  const names = await page.run(() => chosen.map(({ name }) => name));
  assert.ok(names.includes("amp.models") && names.includes("Helix.sym") && names.includes("icons_models/amp.png"));
  assert.ok(!names.some((name) => /exe|txt|README/.test(name)), "only what is needed is sent");
  assert.equal(await page.run(() => $("go").disabled), true, "not without a yes");
  await page.tap("#agreed");

  // The server says what is wrong with one of them, and nothing is kept.
  await page.run(() => {
    window.whole = [...chosen];
    const at = chosen.findIndex(({ name }) => name === "amp.models");
    chosen[at] = { name: "amp.models", file: new File(["nonsense"], "amp.models") };
  });
  await page.tap("#go");
  await page.until("it is refused", () => $("state").textContent.startsWith("The files are not used."));
  assert.match(await page.text("#state"), /Copy them again from HX Edit\.$/);
  assert.equal(existsSync(join(server.folder, "line6-data")), false);
  assert.equal(await page.shown("#progress"), false);

  // One gets lost on the way, and is sent again. Then another one does for good.
  await page.run(() => {
    chosen = window.whole;
    const ask = window.fetch;
    window.lost = 0;
    window.fetch = (path, options) => {
      const isLost = /\/3$/.test(path) || (/\/1$/.test(path) && !window.lost);
      if (isLost) window.lost += 1;
      return isLost ? Promise.reject(new TypeError("lost")) : ask(path, options);
    };
    window.setTimeout = ((later) => (work) => later(work, 5))(window.setTimeout);
    window.heal = () => { window.fetch = ask; };
  });
  await page.tap("#go");
  await page.until("it gives up", () => $("state").textContent === "The server did not answer. Try again.");
  assert.equal(await page.run(() => window.lost), 5);
  assert.equal(existsSync(join(server.folder, "line6-data")), false);

  await page.run(() => window.heal());
  await page.tap("#go"); // at once, although a copy is only half done
  await appOpens();
  assert.ok(existsSync(join(server.folder, "line6-data", "icons_models", "amp.png")));
  assert.equal(existsSync(join(server.folder, "line6-data.partial")), false);
  await page.tap("#proceed");
  await page.until("the gear", () => models.length > 0 && !$("menu-gear").hidden);
  await rm(folder, { recursive: true, force: true });
});

test("whoever loads the page again while it copies can begin again at once", async () => {
  const folder = await pretendHxEdit();
  await askForFiles();
  const begin = async () => {
    await page.until("it can be done here", () => !$("copy").hidden);
    await page.give("#folder", folder);
    await saysFound("Found ");
    await page.tap("#agreed");
    await page.tap("#go");
  };
  await page.before(() => {
    const ask = window.fetch;
    // The first copy does not get beyond its second file.
    window.fetch = (path, options) => {
      const isHeld = /^\/line6\/\d+\/1$/.test(path) && !sessionStorage.getItem("held");
      if (isHeld) sessionStorage.setItem("held", "yes");
      return isHeld ? new Promise(() => {}) : ask(path, options);
    };
  });
  await page.load(server.address);
  await begin();
  await page.until("it copies", () => $("progress").value > 0);
  await page.load(server.address);
  await begin();
  await appOpens();
  await rm(folder, { recursive: true, force: true });
});

test("a phone is told to use a computer, and opens the app when that is done", async () => {
  const userAgent = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_5 like Mac OS X) AppleWebKit/605.1.15 Version/18.5 Safari";
  await page.ask("Emulation.setUserAgentOverride", { userAgent });
  await askForFiles();
  await page.until("it says so", () => !$("on-a-phone").hidden);
  assert.equal(await page.shown("#copy"), false);
  assert.equal(await page.text(".address"), server.address.slice(0, -1));
  for (const [width, height] of [[320, 568], [820, 1180]]) {
    await page.size(width, height);
    assert.equal(await page.run(() => document.documentElement.scrollWidth), width);
  }
  // Somebody else does it, here with the pretend pedal.
  const { status } = await fetch(`${server.address}line6/pretend`, { method: "POST" });
  assert.equal(status, 204);
  await appOpens();
});

test("the page for the files can also start the pretend pedal", async () => {
  await askForFiles();
  await page.until("it can be done here", () => !$("copy").hidden);
  await page.size(320, 568);
  assert.equal(await page.run(() => document.documentElement.scrollWidth), 320, "it fits a small screen");
  await page.run(() => {
    window.ask = window.fetch;
    window.fetch = async () => Response.json({ problem: "Not now." }, { status: 422 });
  });
  await page.tap("#pretend");
  await page.until("why not", () => $("pretending").textContent === "Not now.");
  await page.run(() => { window.fetch = window.ask; });
  await page.tap("#pretend");
  await appOpens();
});

test("the page for the files asks for the passcode, and says what is wrong with old files", async () => {
  await page.before(() => {
    let known = false;
    const ask = window.fetch;
    window.fetch = async (path, options) => {
      if (path === "/passcode") {
        if (options.body === "lost") throw new TypeError("no answer");
        known = options.body === "12345678";
        return new Response(null, { status: known ? 204 : 401 });
      }
      if (path !== "/line6") return ask(path, options);
      return known ? Response.json({ problem: "Half of it is gone." }) : new Response(null, { status: 401 });
    };
  });
  await askForFiles();
  await page.until("it asks", () => $("sign-in"));
  assert.equal(await page.shown("#setup"), false);
  for (const [code, answer] of [
    ["11111111", "That is not the passcode."], ["lost", "The server did not answer. Try again."],
  ]) {
    await page.type("#sign-in input", code);
    await page.tap("#sign-in button");
    await page.until(answer, (a) => document.querySelector("#sign-in [role=status]").textContent === a, answer);
  }
  await page.type("#sign-in input", "12345678");
  await page.tap("#sign-in button");
  await page.until("it is let in", () => !$("sign-in") && !$("copy").hidden);
  assert.equal(await page.text("#broken"), "There are files already, but they cannot be used. Half of it is gone.");
});

test("an open app gives way to the page for the files", async () => {
  await enter();
  const { port } = server;
  page.offline = true;
  await server.stop();
  server = await startServer({ port, asks: true });
  await page.until("the page for the files", () => document.querySelector("#setup"));
});

/* ---------- Start page ---------- */

test("the start page's buttons stay where they are when the server answers", async () => {
  await page.open(server.address);
  await page.until("the pedal is there", () => !$("proceed").disabled);
  // What it says meanwhile can take two lines, depending on the phone's letters.
  const places = await page.run(() => ["320px", "375px", "420px"].map((width) => {
    $("start").style.width = width;
    $("usb").style.letterSpacing = "1px";
    const problems = [null, "Looking for the pedal\u2026"];
    const there = [false, true].flatMap((online) => problems.map((problem) => {
      isOnline = online;
      heard.state = { ...heard.state, problem };
      drawStart();
      return $("go-offline").getBoundingClientRect().y;
    }));
    return new Set(there).size;
  }));
  assert.deepEqual(places, [1, 1, 1]);
});

test("the start page waits for the server", async () => {
  await page.before(() => { window.WebSocket = class { close() {} }; });
  await page.open(server.address);
  assert.equal(await page.text("#usb"), "Connecting to the server…");
  assert.equal(await page.run(() => $("proceed").disabled), true);
  const build = await page.until("the build is shown", () => $("build").textContent.replace("…", ""));
  assert.match(build, /^([0-9a-f]{7,}|unknown)$/);
  const [, version] = readFileSync("Cargo.toml", "utf8").match(/^version = "(.+)"$/m);
  assert.equal(await page.text("#start .build"), `Version ${version}, build ${build}`);
  assert.ok(await page.run(() => document.querySelector("#start img").naturalWidth), "the logo loads");
});

test("the colors are chosen under Settings and remembered", async () => {
  const chosen = () => page.run(
    () => [
      document.documentElement.dataset.palette,
      ...[...document.querySelectorAll("#palettes [aria-pressed=true]")].map((b) => b.dataset.palette),
    ],
  );
  const ground = () => page.run(
    () => [
      getComputedStyle(document.documentElement).backgroundColor,
      document.querySelector("meta[name=theme-color]").content,
    ],
  );
  await enter();
  assert.deepEqual(await chosen(), ["ember", "ember"], "as it always was");
  assert.deepEqual(await ground(), ["rgb(21, 24, 28)", "#15181c"]);
  await visit("system");
  assert.equal(await page.text("#palette-summary"), "Ember");
  assert.equal(await page.shown("#palettes"), false, "on a page of its own");
  await visit("colors");
  assert.deepEqual(await texts("#menu [aria-current]"), ["Settings"]);
  await page.tap("#palettes [data-palette=daylight]");
  assert.deepEqual(await chosen(), ["daylight", "daylight"]);
  await page.tap("#colors .back");
  await page.until("where it is", () => !$("look").hidden);
  await page.tap("#look .back");
  await page.until("Settings", () => !$("system").hidden);
  assert.equal(await page.text("#palette-summary"), "Daylight");
  assert.deepEqual(await ground(), ["rgb(243, 240, 233)", "#f3f0e9"], "the bar around the app, too");
  assert.equal(
    await page.run(
      () => getComputedStyle(document.querySelector("[data-palette=surf] i:nth-child(2)")).backgroundColor,
    ),
    "rgb(239, 123, 108)",
    "each button shows its own colors",
  );
  await enter();
  assert.deepEqual(await chosen(), ["daylight", "daylight"], "after a reload");
  // One that is not there any more.
  await page.run(() => localStorage.setItem("palette", "gone"));
  await page.open(server.address);
  assert.deepEqual(await chosen(), ["ember", "ember"]);
});

test("an automatic backup is listed as one", async () => {
  await enterWithBackups();
  const made = { ...FULL_LIST.find((backup) => backup.full), id: "by itself", automatic: true };
  await page.run((list) => { window.answers.list = list; }, [made]);
  await page.tell({ backups: { ...NONE, version: 7 } });
  await page.until("listed", () => /^Automatic: /.test(document.querySelector("#backup-list .what")?.textContent));
  assert.match(await page.text("#backups"), /makes one by itself each day/);
});

test("backups are opened from Settings", async () => {
  await enterWithBackups();
  const current = () => texts("#menu [aria-current]");
  assert.deepEqual(await current(), ["Settings"], "still the page it belongs to");
  assert.equal(await page.shown("#system"), false);
  await page.tap("#backups .back");
  await page.until("Settings", () => !$("system").hidden);
  assert.equal(await page.shown("#backups"), false);
  assert.deepEqual(await current(), ["Settings"]);
  assert.equal(await page.text("#backup-summary"), "Nothing has been backed up yet.");
  await page.tell({ backups: { ...NONE, running: 40 } });
  assert.match(await page.text("#backup-summary"), /40%/, "how far it is can be seen here, too");
});

test("every palette can be read", async () => {
  await page.open(server.address);
  const hard = await page.run(() => {
    const brush = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
    const probe = document.body.appendChild(document.createElement("i"));
    const light = (color) => {
      probe.style.color = color;
      brush.fillStyle = getComputedStyle(probe).color;
      brush.fillRect(0, 0, 1, 1);
      const [r, g, b] = [...brush.getImageData(0, 0, 1, 1).data].map((v) => v / 255).map(
        (v) => (v <= .03928 ? v / 12.92 : ((v + .055) / 1.055) ** 2.4),
      );
      return .2126 * r + .7152 * g + .0722 * b;
    };
    const kinds = [
      "dynamics",
      "drive",
      "amp",
      "preamp",
      "cab",
      "eq",
      "modulation",
      "delay",
      "reverb",
      "wah",
      "pitch",
      "filter",
      "ir",
      "volume",
      "send",
      "looper",
      "other",
    ];
    const tile = (kind, share = 26) => `color-mix(in srgb, var(--${kind}) ${share}%, var(--raised))`;
    const pairs = [
      ...["ground", "raised", "lifted"].flatMap((on) => [["var(--text)", `var(--${on})`, 7]]),
      ...["muted", "signal", "danger"].flatMap(
        (ink) => ["ground", "raised"].map((on) => [`var(--${ink})`, `var(--${on})`, 4.5]),
      ),
      ["var(--on-signal)", "var(--signal)", 4.5], ["var(--on-danger)", "var(--danger)", 4.5],
      ["var(--on-red)", "var(--red)", 4.5], ["var(--on-active)", "var(--active)", 4.5],
      ...["ground", "raised"].map((on) => // under a mouse
        ["var(--muted)", `color-mix(in srgb, var(--text) 8%, var(--${on}))`, 4.5]),
      ...kinds.flatMap((kind) => [
        ["var(--text)", tile(kind), 4.5], ["var(--on-tint)", `var(--${kind})`, 4.5], [
          `var(--${kind})`,
          "var(--raised)",
          4.5,
        ],
        [`color-mix(in srgb, var(--${kind}) 65%, var(--text))`, tile(kind), 4.5], // the small word that names the kind
        ["var(--text)", tile(kind, 34), 4.5], // on a pedal of the board, where that word is as the rest
      ]),
    ];
    return [...document.querySelectorAll("#palettes button")].flatMap((button) => {
      button.click();
      return pairs.map(([ink, on, least]) => {
        const [low, high] = [light(ink), light(on)].sort((a, b) => a - b);
        return { palette: button.dataset.palette, ink, on, least, is: (high + .05) / (low + .05) };
      }).filter(({ is, least }) => !(is >= least));
    });
  });
  assert.deepEqual(hard, []);
  const grounds = await page.run(
    () => [...document.querySelectorAll("#palettes button")].map((b) => getComputedStyle(b).backgroundColor),
  );
  assert.equal(new Set(grounds).size, 15, "each has colors of its own");
});

test("the button and the light of a block have one color for on and red for off, whatever kind it is", async () => {
  await enter("#sound");
  const colors = await page.run(() => [...document.querySelectorAll("#palettes button")].map((button) => {
    button.click();
    const all = { true: new Set(), false: new Set() };
    for (const node of document.querySelectorAll("#pieces .switch")) {
      node.style.transition = "none";
      const { color, backgroundColor } = getComputedStyle(node);
      all[node.ariaChecked].add(backgroundColor);
      node.disabled = true; // with a server that only looks
      const now = getComputedStyle(node);
      if (now.color !== color || now.backgroundColor !== backgroundColor) all[node.ariaChecked].add("another one");
      node.disabled = false;
    }
    document.documentElement.dataset.look = "board";
    drawChain();
    const light = (where) => getComputedStyle($("chain").querySelector(`${where} .stomp`), "::before").backgroundColor;
    all.true.add(light(".block:not(.off)"));
    all.false.add(light(".off"));
    return { on: [...all.true], off: [...all.false] };
  }));
  assert.equal(colors.length, 15);
  for (const { on, off } of colors) {
    assert.equal(on.length, 1);
    assert.deepEqual(off, ["rgb(179, 38, 30)"]);
  }
});

test("each striped palette has artwork, and words never lie on it", async () => {
  /** The elements with the artwork behind them, and those with words of their own right on top of it. */
  const striped = () => page.run(() => {
    const hasArt = (node, part) => getComputedStyle(node, part).backgroundImage.includes("/stripes");
    const isBare = (node) => {
      if (hasArt(node)) return true;
      return getComputedStyle(node).backgroundColor === "rgba(0, 0, 0, 0)" && node !== document.body
        && isBare(node.parentElement);
    };
    const all = [document.body, ...document.body.querySelectorAll("*")].filter((node) => node.checkVisibility());
    const words = all.filter((node) => [...node.childNodes].some((n) => n.nodeType === 3 && n.data.trim()));
    return {
      art: all.filter((node) => [null, "::before", "::after"].some((part) => hasArt(node, part)))
        .map((node) => node.className || node.localName),
      bare: document.querySelector("[data-palette^=striped]:root")
        ? words.filter(isBare).map((n) => n.textContent) : [],
    };
  });
  await page.open(server.address);
  assert.deepEqual((await striped()).art, [], "only in those palettes");
  // The red one has main buttons in a red of their own, so the test of every palette does not see it.
  for (const [palette, file, button, words] of [
    ["striped", "stripes.svg", "rgb(200, 20, 28)", "rgb(255, 255, 255)"],
    ["striped-yellow", "stripes-yellow.svg", "rgb(255, 210, 31)", "rgb(26, 20, 0)"],
    ["striped-white", "stripes-white.svg", "rgb(244, 241, 234)", "rgb(12, 11, 11)"],
  ]) {
    await page.run((name) => remember("palette", name), palette);
    await page.open(server.address);
    assert.deepEqual(await striped(), { art: ["body"], bare: [] }, palette);
    const art = await page.run(() => getComputedStyle(document.body).backgroundImage);
    assert.ok(art.includes(`/${file}"`), `${palette} has ${art}`);
    assert.equal(await page.run(async (name) => (await fetch(name)).ok, `/${file}`), true);
    await enter();
    assert.deepEqual(await striped(), { art: ["preset", "bottom-bar"], bare: [] }, palette);
    await page.run(() => useLook("stage"));
    assert.deepEqual(await striped(), { art: ["preset", "bottom-bar"], bare: [] }, palette);
    await visit("system");
    assert.deepEqual(await striped(), { art: ["h1", "bottom-bar"], bare: [] }, palette);
    assert.deepEqual(
      await page.run(() => ["backgroundColor", "color"].map((what) => getComputedStyle($("proceed"))[what])),
      [button, words],
    );
    await page.run(() => useLook("cards"));
  }
});

test("the start page fits a phone on its side", async () => {
  await page.size(852, 393);
  // As on a Raspberry Pi. Not every computer that runs the tests knows it.
  await page.before(() => {
    const ask = window.fetch;
    const known = Response.json(26_000_000);
    window.fetch = (path, options) => (path === "/uptime" ? Promise.resolve(known.clone()) : ask(path, options));
  });
  await page.open(server.address);
  await page.until("the uptime", () => $("uptime").checkVisibility());
  // Letters are wider on some computers, and in some builds' names.
  await page.run(() => { document.querySelector(".about").style.letterSpacing = "2px"; });
  for (const palette of ["ember", "striped", "striped-yellow", "striped-white"]) {
    await page.run((name) => usePalette(name), palette);
    assert.ok(await page.run(() => $("proceed").getBoundingClientRect().bottom <= innerHeight), palette);
  }
});

test("the pedal is disconnected and connected again on the start page", async () => {
  await page.open(server.address);
  const other = await browser.phone();
  await other.enter(server.address);
  await page.until("connected", () => $("start").dataset.usb === "ready");
  assert.equal(await page.text("#switch-usb"), "Disconnect");
  await page.tap("#switch-usb");
  await page.until("let go of", () => $("start").dataset.usb === "released");
  assert.match(await page.text("#usb"), /^Disconnected\. Another program can use the pedal/);
  assert.equal(await page.run(() => $("proceed").disabled), true);
  assert.equal(await page.text("#switch-usb"), "Reconnect");
  await other.until("others are told", () => !$("start").hidden && $("start").dataset.usb === "released");
  assert.deepEqual(other.mistakes, []);
  await other.close();
  await page.tap("#switch-usb");
  await page.until("connected again", () => $("start").dataset.usb === "ready");
  await page.tap("#proceed");
  assert.equal((await state()).blocks.length, 7);
});

test("the start page blocks until the pedal is connected", async () => {
  await page.open(`${server.address}#presets`);
  await page.until("connected", () => state && !$("proceed").disabled);
  assert.equal(await page.text("#usb"), "Simulated pedal. No USB needed.");
  await page.tell({ simulated: false, problem: "Plug the pedal in." });
  assert.equal(await page.text("#usb"), "Plug the pedal in.");
  await page.run(() => $("proceed").click());
  assert.equal(await page.shown("#start"), true);
  assert.equal(await page.shown("#app"), false);
  assert.equal(await page.shown("#bottom-bar"), false);
  await page.tell({ simulated: false, problem: null });
  assert.equal(await page.text("#usb"), "Connected to the HX Stomp XL.");
  await page.tap("#proceed");
  assert.equal(await page.shown("#start"), false);
  assert.equal(await page.shown("#sound"), true, "whichever page was open last time");
  assert.equal(await page.shown("#presets"), false);
  await page.open(server.address);
  assert.equal(await page.shown("#start"), true, "every time it is opened");
});

test("a phone that is not known has to give the passcode", async () => {
  await page.before(() => {
    let known = false;
    const ask = window.fetch;
    const Socket = window.WebSocket;
    window.fetch = async (path, options) => {
      if (path === "/passcode") {
        if (options.body === "lost") throw new TypeError("no answer");
        known = options.body === "12345678";
        return new Response(null, { status: known ? 204 : 401 });
      }
      return known ? ask(path, options) : new Response(null, { status: 401 });
    };
    window.WebSocket = function refusing(address) {
      if (known) return new Socket(address);
      setTimeout(() => this.onclose?.(), 5);
      this.close = () => {};
    };
    window.WebSocket.OPEN = 1;
  });
  await page.open(server.address);
  await page.until("it asks", () => $("sign-in"));
  assert.equal(await page.shown("#start"), false);
  const guess = async (code, answer) => {
    await page.type("#sign-in input", code);
    await page.tap("#sign-in button");
    await page.until(answer, (a) => document.querySelector("#sign-in [role=status]").textContent === a, answer);
  };
  await guess("11111111", "That is not the passcode.");
  await guess("lost", "The server did not answer. Try again.");
  await sleep(1200); // another refused connection or two must not ask twice
  assert.equal(await count("#sign-in"), 1);
  await page.type("#sign-in input", "12345678");
  await page.tap("#sign-in button");
  await page.until("it is let in", () => !$("sign-in") && !$("proceed").disabled);
  await page.until("the gear arrives too", () => models.length > 0 && photos.length > 0);
  // Let in some other way, as when the server stops asking for one.
  await page.run(() => askPasscode());
  assert.equal(await page.shown("#sign-in"), true);
  await page.tell({});
  assert.equal(await count("#sign-in"), 0);
  assert.equal(await page.shown("#start"), true);
});

/* ---------- Live page ---------- */

test("a preset is shown with everything closed", async () => {
  await enter();
  assert.equal(await page.text("#slot"), "01A");
  assert.equal(await page.text("#name"), "Glass Morning");
  assert.deepEqual(await texts("#snapshots .own"), ["Verse", "Chorus", "Solo", "Dry"]);
  assert.equal(await count("#chain .block:not(.add, .begin)"), 7);
  assert.equal(await count(".piece"), 7);
  assert.equal(await count(".toggle[aria-expanded=true]"), 0);
  await openCard(0);
  assert.equal(await page.shown("#piece-0 .slider"), true);
  await openCard(0);
  assert.equal(await page.shown("#piece-0 .slider"), false);
  await openCard(0);
  await page.tap("#next");
  await page.until("the next one", () => $("slot").textContent === "01B");
  assert.equal(await count(".toggle[aria-expanded=true]"), 0);
});

test("a tap on a block in the row switches it off and on", async () => {
  await enter();
  const pressed = () => page.run(() => (
    [...document.querySelectorAll("#chain .block:not(.begin)")].map((n) => n.ariaPressed)
  ));
  assert.deepEqual(
    await pressed(),
    ["true", "false", "true", "true", "true", "true", "true", null],
    "the free place is no switch",
  );
  await page.tap("#chain [data-place='0']");
  await page.until("off", () => !state.blocks[0].enabled);
  assert.equal(await page.text(`${card(0)} .switch`), "Off");
  assert.equal((await pressed())[0], "false");
  assert.match(await page.text("#chain [data-place='0']"), /Off$/);
  assert.equal(await page.shown("#edited"), true);
  assert.equal(await count(".toggle[aria-expanded=true]"), 0, "it opens nothing");
  await page.tap("#chain [data-place='0'] .title");
  await page.until("on", () => state.blocks[0].enabled);
  assert.deepEqual(
    (await state()).blocks.map((b) => b.enabled),
    [true, false, true, true, true, true, true],
    "only that one",
  );
  // The switch on its card does the same, both ways.
  await page.tap(`${card(0)} .switch`);
  await page.until("off on the card", () => !state.blocks[0].enabled);
  await page.tap(`${card(0)} .switch`);
  await page.until("on again", () => state.blocks[0].enabled);
});

test("the snapshots are in one row, with a number and the name that somebody gave them", async () => {
  await enter();
  const names = ["SNAPSHOT 1", "Snapshot 2", "Loud", ""];
  await page.tell({ snapshots: names });
  assert.deepEqual(await texts("#snapshots .number"), ["S1", "S2", "S3", "S4"]);
  assert.deepEqual(await texts("#snapshots .own"), ["Loud"]);
  for (const [width, height] of [[320, 568], [393, 852], [820, 1180], [1180, 820]]) {
    await page.size(width, height);
    const tops = await page.run(() => [...$("snapshots").children].map((b) => b.getBoundingClientRect().top));
    assert.equal(new Set(tops).size, 1, `one row at ${width}`);
  }
  await page.run(() => { useLook("stage"); draw(); });
  assert.deepEqual(await texts("#snapshots button"), ["S1", "S2", "Loud", "S4"], "the name alone, as it is large");
});

test("a tap on a snapshot counts when news comes in before the finger is up", async () => {
  await enter();
  const { x, y } = await page.run(() => {
    const { left, top } = document.querySelector("#snapshots button:nth-child(4) .number").getBoundingClientRect();
    return { x: left + 4, y: top + 4 };
  });
  const mouse = (type) => page.ask("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1 });
  await mouse("mousePressed");
  await page.run(() => draw());
  await mouse("mouseReleased");
  await page.until("chosen", () => state.snapshot === 3);
  assert.equal(await page.text("#snapshots [aria-pressed=true] .own"), "Dry");
});

/** The middle of something, once it is on screen. */
const middle = (selector) => page.run((s) => {
  const node = document.querySelector(s);
  node.scrollIntoView({ block: "center" });
  const { x, y, width, height } = node.getBoundingClientRect();
  return { x: x + width / 2, y: y + height / 2, width };
}, selector);

const dragBy = async (selector, share) => {
  const box = await middle(selector);
  await page.mouse("mousePressed", box);
  for (let step = 1; step <= 8; step++) {
    await page.mouse("mouseMoved", { x: box.x + box.width * share * step / 8, y: box.y });
    await sleep(15);
  }
  await page.mouse("mouseReleased", { x: box.x + box.width * share, y: box.y });
};

test("a knob follows the finger from where it was", async () => {
  await enter();
  await openCard(0);
  const start = (await state()).blocks[0].params[0];
  await dragBy("#piece-0 .slider", 0.25);
  const wanted = start.value + (start.max - start.min) * 0.25;
  await page.until("it arrives", (v) => Math.abs(state.blocks[0].params[0].value - v) < 0.02, wanted);
  await page.until("it settles", (v) => {
    const at = Number(document.querySelector("#piece-0 .slider").style.getPropertyValue("--at"));
    return Math.abs(at - v) < 0.02;
  }, (wanted - start.min) / (start.max - start.min));
  // Pressing without moving changes nothing.
  const { value } = (await state()).blocks[0].params[0];
  await dragBy("#piece-0 .slider", 0);
  await sleep(500);
  assert.equal((await state()).blocks[0].params[0].value, value);
});

test("scrolling over a knob does not turn it", async () => {
  await page.ask("Emulation.setTouchEmulationEnabled", { enabled: true });
  await enter();
  await page.intercept();
  const before = await page.text("#tempo output");
  const tempos = async () => (await page.asked()).filter((c) => c.type === "set_tempo").map((c) => c.bpm);
  /** Move a finger from the middle of the knob, in steps. */
  const swipe = async (across, down) => {
    const box = await middle("#tempo .slider");
    await page.touch("touchStart", box);
    for (let step = 1; step <= 10; step++) {
      await page.touch("touchMove", { x: box.x + across * step / 10, y: box.y + down * step / 10 });
      await sleep(15);
    }
    await page.touch("touchEnd");
  };
  await swipe(40, -120);
  await sleep(300);
  assert.equal(await page.text("#tempo output"), before);
  await swipe(5, 0);
  assert.deepEqual(await tempos(), [], "nor does a finger that only trembles");
  await swipe(80, 10);
  assert.ok((await tempos()).at(-1) > 92, "sideways it turns");
  await page.until("it settles", (was) => document.querySelector("#tempo output").textContent === was, before);

  // The browser can still decide later that it was scrolling. What was sent is then taken back.
  const turnAndStop = async (wait) => page.run(async ({ x, y }, ms) => {
    const track = document.querySelector("#tempo .slider");
    track.setPointerCapture = () => {};
    const event = (type, clientX) => track.dispatchEvent(
      new PointerEvent(type, { pointerId: 7, pointerType: "touch", clientX, clientY: y }),
    );
    event("pointerdown", x);
    event("pointermove", x + 10);
    event("pointermove", x + 60);
    await new Promise((done) => setTimeout(done, ms));
    event("pointermove", x + 90);
    event("pointercancel", x + 90);
  }, await middle("#tempo .slider"), wait);
  await turnAndStop(200);
  assert.equal(await page.text("#tempo output"), before);
  assert.equal((await tempos()).at(-1), 92);
  await turnAndStop(0);
  assert.equal(await page.text("#tempo output"), before);
  await sleep(300);
  assert.equal((await tempos()).at(-1) ?? 92, 92, "nothing is sent afterward");
  await turnAndStop(600);
  assert.ok((await tempos()).at(-1) > 92, "a call in the middle of turning takes nothing back");
});

test("on its side, a phone keeps Undo and Save in the bar at the bottom", async () => {
  await enter();
  await page.size(667, 375);
  const isFree = (selector) => page.run((s) => {
    const node = document.querySelector(s);
    node.scrollIntoView({ block: "end" });
    const { x, y, width, height } = node.getBoundingClientRect();
    return node.contains(document.elementFromPoint(x + width / 2, y + height / 2));
  }, selector);
  await page.tap("#pieces .switch");
  await page.until("something to save", () => !$("open-save").hidden);
  const [bar, afloat] = await page.run(() =>
    ["bottom-bar", "afloat"].map((id) => $(id).getBoundingClientRect().toJSON()));
  assert.ok(afloat.top >= bar.top && afloat.bottom <= bar.bottom, "over nothing else");
  assert.equal(await isFree("#pieces .switch"), true);
  // They come where the pages were, so a finger on its way to one of those hits nothing at first.
  for (const moves of [true, false]) {
    await page.movement(moves);
    await page.run(() => {
      $("afloat").hidden = true;
      return $("undo").offsetHeight; // so that it is seen to go
    });
    assert.equal(await page.run(() => {
      $("afloat").hidden = false;
      const { x, y, width, height } = $("undo").getBoundingClientRect();
      return $("undo").contains(document.elementFromPoint(x + width / 2, y + height / 2));
    }), false);
    await sleep(600);
  }
  const buttons = ["#undo", "#open-save", "#open-menu", "#to-start"];
  for (const button of buttons) assert.equal(await isFree(button), true, button);
  // The pages in the bar make room, or stay beside them without moving if the phone is wide enough.
  const pages = ["#bar-sound", "#bar-presets", "#bar-tuner", "#bar-ideas"];
  const places = () => page.run((all) => all.map((s) => document.querySelector(s).getBoundingClientRect().x), pages);
  assert.equal(await page.run(() => getComputedStyle($("bar-tuner")).visibility), "hidden");
  for (const width of [800, 852, 932]) {
    await page.size(width, 393);
    for (const button of [...buttons, ...pages]) assert.equal(await isFree(button), true, `${button} at ${width}`);
    const before = await places();
    await page.run(() => { $("afloat").hidden = true; });
    assert.deepEqual(await places(), before);
    await page.run(() => { $("afloat").hidden = false; });
  }
  await page.size(667, 375);
  await page.run(() => { socket.onmessage = null; });
  await page.until("it waits for the server", () => $("app").classList.contains("late"));
  for (const button of buttons) assert.equal(await isFree(button), true, `${button} stays in sight`);
});

test("Stop is in sight while the page waits for the server", async () => {
  await enter();
  await page.run(() => show({ type: "recorder", is_on: true, seconds: 3, problem: null }));
  const sizes = [[393, 852], [852, 393], [820, 1180]];
  const before = [];
  const place = () => page.run(() => {
    const { x, y, width, height } = $("record").getBoundingClientRect();
    return { x: x + width / 2, y: y + height / 2, top: y, end: y + height };
  });
  for (const size of sizes) {
    await page.size(...size);
    before.push(await place());
  }
  await page.run(() => { socket.onmessage = null; });
  await page.until("it says so", () => $("link").checkVisibility());
  const isStop = (x, y) => page.run((...at) => $("record").contains(document.elementFromPoint(...at)), x, y);
  for (const [i, size] of sizes.entries()) {
    await page.size(...size);
    const { x, top, end } = await place();
    const words = await page.run(() => $("link").getBoundingClientRect().bottom);
    assert.ok(top >= words, `${top} is below ${words} at ${size}`);
    assert.equal(await isStop(before[i].x, before[i].y), true, "a finger on its way to where it was hits it");
    assert.equal(await isStop(x, end + 20), false, `nothing below it does at ${size}`);
    assert.equal(await isStop(x, size[1] * .7), false);
  }
  await page.run(() => { $("live-track").hidden = false; });
  assert.equal(await isStop(before[2].x, 34), false, "nor another button above it");
});

test("a question stays above the phone's keyboard", async () => {
  await enter();
  await page.run(() => { $("save-as").showModal(); });
  const end = () => page.run(() => $("confirm-save-as").getBoundingClientRect().bottom);
  const before = await end();
  /** As if a keyboard came, or somebody zoomed in. */
  const see = (seen) => page.run((now) => {
    for (const [name, value] of Object.entries(now)) {
      Object.defineProperty(visualViewport, name, { value, configurable: true });
    }
    visualViewport.dispatchEvent(new Event("resize"));
  }, seen);
  await see({ height: 420, offsetTop: 20, scale: 1 });
  assert.ok(await end() < 440, "above it");
  assert.ok(await page.run(() => $("save-as").getBoundingClientRect().top) >= 20);
  await see({ height: 200, offsetTop: 100, scale: 2 });
  assert.equal(await end(), before, "zooming in moves nothing");
});

test("a knob the pedal did not move goes back", async () => {
  await enter();
  await page.intercept();
  await dragBy("#tempo .slider", 0.25);
  assert.equal(await page.text("#tempo output"), "142 BPM");
  assert.deepEqual((await page.asked()).at(-1), { type: "set_tempo", bpm: 142, epoch: (await state()).epoch });
  await page.until("back", () => document.querySelector("#tempo output").textContent === "92 BPM");
});

test("the last of a quick movement still counts", async () => {
  await enter();
  await page.intercept();
  const box = await middle("#tempo .slider");
  await page.mouse("mousePressed", box);
  // Faster than messages are sent.
  await page.run(({ x, width }) => {
    const track = document.querySelector("#tempo .slider");
    const event = (type, share) => track.dispatchEvent(
      new PointerEvent(type, { pointerId: 1, clientX: x + width * share }),
    );
    for (const share of [0.1, 0.2, 0.5]) event("pointermove", share);
    event("pointerup", 0.5);
  }, box);
  assert.deepEqual((await page.asked()).map((c) => c.bpm), [192]);
  await page.mouse("mouseReleased", box);
});

test("a knob turns with the keyboard", async () => {
  await enter();
  await page.run(() => document.querySelector("#tempo .slider").focus());
  const keys = { ArrowRight: 93, ArrowLeft: 92, PageUp: 102, PageDown: 92, End: 240, Home: 40 };
  for (const [key, bpm] of Object.entries(keys)) {
    await page.key(key);
    await page.until(key, (b) => state.tempo === b, bpm);
  }
  assert.equal(await page.text("#tempo output"), "40 BPM");
  await page.key("a");
  assert.equal((await state()).tempo, 40);
});

test("frequencies are spread the way they are heard", async () => {
  await enter();
  const made = await page.run(() => {
    const make = (param) => slider({ name: "Cut", options: [], ...param }, false, () => {}).node;
    const cut = make({ value: 200, min: 20, max: 2000, step: 5, unit: "Hz" });
    const mix = make({ value: 24.5, min: 0, max: 100, step: 0.5, unit: "%" });
    return {
      middle: Number(cut.querySelector(".slider").style.getPropertyValue("--at")),
      texts: [cut, mix, make({ value: 5, min: 0, max: 10, step: 1, unit: "" })].map(
        (n) => n.querySelector("output").textContent,
      ),
    };
  });
  assert.ok(Math.abs(made.middle - 0.5) < 0.001);
  assert.deepEqual(made.texts, ["200 Hz", "24.5%", "5"]);
  // A quarter of the way along 20 to 2000 is about 63, not 515.
  await page.run(() => {
    const param = { name: "Cut", value: 20, min: 20, max: 2000, step: 5, unit: "Hz", options: [] };
    const cut = slider(param, false, () => {}).node;
    cut.id = "cut";
    document.body.prepend(cut);
  });
  await dragBy("#cut .slider", 0.25);
  assert.match(await page.text("#cut output"), /^6[0-9] Hz$/);
});

test("lists and buttons pick a value", async () => {
  await enter();
  const find = (long) => page.run((l) => {
    for (const { id: block, params } of state.blocks) {
      const p = params.find(({ options }) => l ? options.length > 4 : options.length > 1 && options.length <= 4);
      if (p) return { block, param: p.id, name: p.name, wanted: p.value === 0 ? 1 : 0 };
    }
    return null;
  }, long);
  const arrives = ({ block, param, wanted }) => page.until("it arrives", (b, p, v) =>
    state.blocks.find((x) => x.id === b).params.find((x) => x.id === p).value === v, block, param, wanted);

  const menu = await find(true);
  await openCard(menu.block);
  await page.run(({ block, name, wanted }) => {
    const select = document.querySelector(`#piece-${block} select[aria-label="${name}"]`);
    select.value = wanted;
    select.dispatchEvent(new Event("change"));
  }, menu);
  await arrives(menu);

  const few = await find(false);
  if (!(await page.shown(`#piece-${few.block} .param`))) await openCard(few.block);
  const group = `#piece-${few.block} [role=group][aria-label="${few.name}"]`;
  await page.tap(`${group} button:nth-child(${few.wanted + 1})`);
  await arrives(few);
  assert.equal(await page.run((g, v) => document.querySelector(g).children[v].ariaPressed, group, few.wanted), "true");
});

test("the choices in a menu are in alphabetical order, unless they are steps", async () => {
  await enter();
  const shown = await page.run(() => {
    const sent = [];
    const listed = (name, options) => {
      const { node, show } = menu({ name, options }, false, (value) => sent.push(value));
      const select = node.querySelector("select");
      show(2);
      const chosen = select.selectedOptions[0].textContent;
      select.selectedIndex = 0;
      select.onchange();
      return [chosen, ...[...select.options].map((o) => o.textContent)];
    };
    const shape = listed("Osc1 Shape", ["Saw Up", "Triangle", "Sine", "Square"]);
    const mic = listed("Mic", ["57 Dynamic", "121 Ribbon", "7 Dynamic"]);
    const steps = listed("Note Sync", ["1/1", "1/2 Dotted", "1/2"]);
    return { shape, mic, steps, sent };
  });
  assert.deepEqual(shown, {
    shape: ["Sine", "Saw Up", "Sine", "Square", "Triangle"],
    mic: ["7 Dynamic", "7 Dynamic", "57 Dynamic", "121 Ribbon"],
    steps: ["1/2", "1/1", "1/2 Dotted", "1/2"],
    sent: [0, 2, 0],
  });

  // Everywhere else in the app, whatever is in them.
  await page.choose("#gear-type", "Amp");
  const wrong = await page.run(() => {
    const byNumber = ["export-preset", "place-slot", "paths-split", "paths-join"];
    return [...document.querySelectorAll("select[id], select[data-setting]")]
      .filter((select) => !byNumber.includes(select.id))
      .filter((select) => {
        const names = [...select.options].filter((o) => !o.text.startsWith("All ") || o.value).map((o) => o.text);
        return names.join() !== names.toSorted((a, b) => a.localeCompare(b, undefined, { numeric: true })).join();
      })
      .map((select) => select.id || select.dataset.setting);
  });
  assert.deepEqual(wrong, []);
});

test("an amp is added with its cab, and both are removed", async () => {
  await enter();
  await page.tap("#chain .add");
  assert.equal(await page.shown("#models"), true);
  await page.choose("#model-type", "Amp");
  await page.type("#model-search", "marshall super lead nrm");
  assert.deepEqual(await texts("#model-list h3"), ["Amp (1)"]);
  assert.match(await page.text("#model-list .tag"), /^Matching cab: Marshall .*4x12"/);
  await page.type("#model-search", "no such thing");
  assert.equal(await page.text("#model-list"), "Nothing matches.");
  await page.type("#model-search", "marshall super lead nrm");
  assert.deepEqual(await texts("#model-list button"), ["With cab", "Amp only"]);
  await page.tap("#model-list button");
  await page.until("added", () => state.blocks.length === 9);
  const id = await page.run(() => state.blocks.find((b) => b.part_of !== null).part_of);
  assert.equal(await page.shown(`#piece-${id} .param`), true, "it opens, ready to set");
  assert.equal(await page.text(`${card(id)} .tag`), "Amp + Cab");
  assert.equal(await page.text(".piece.included .tag"), "Included cab");
  assert.equal(await count(".piece.included .switch"), 0);

  await page.tap(`${card(id)} .remove`);
  assert.match(await page.text("#remove-title"), /^Remove Marshall/);
  await page.tap("#cancel-remove");
  assert.equal((await state()).blocks.length, 9);
  await page.tap(`${card(id)} .remove`);
  await page.tap("#confirm-remove");
  await page.until("removed", () => state.blocks.length === 7);
});

test("a block is kept with its knobs, for any preset", async () => {
  await enter();
  const { id, name, params: [knob] } = (await state()).blocks.find((b) => b.category === "amp");
  await page.run((block, param, value) => edit({ type: "set_param", block, param, value }), id, knob.id, knob.min);
  await page.until("turned", (block, value) => state.blocks.find((b) => b.id === block).params[0].value === value,
    id, knob.min);
  await page.tap(card(id));
  await page.run((block) => [...document.querySelectorAll(`#piece-${block} .change`)]
    .find((row) => /^Keep for other presets/.test(row.textContent)).click(), id);
  await page.type("#keep-block-name", "My lead");
  await page.tap("#confirm-keep-block");
  await page.until("kept", () => keptBlocks.length === 1);
  assert.match(await page.text("#message"), /^My lead is kept/);
  const [kept] = await page.run(() => keptBlocks);
  assert.equal(kept.gear, name);
  const hasCab = (await state()).blocks.some((b) => b.part_of === id);
  assert.equal(kept.cab !== null, hasCab);
  assert.equal(kept.knobs.some((k) => k.on_cab), hasCab);

  // The same name again is refused, and can be typed anew.
  await page.run((block) => askToKeep(state.blocks.find((b) => b.id === block)), id);
  await page.type("#keep-block-name", "My lead");
  await page.tap("#confirm-keep-block");
  await page.until("asked again", () => $("keep-block").open && !$("message").hidden);
  assert.match(await page.text("#message"), /^There is already a kept block called My lead/);
  await page.tap("#cancel-keep-block");

  // In another preset, instead of its amp, with one tap and one undo.
  await page.run(() => send({ type: "select_preset", index: 3, discard: true }));
  await page.until("another one", () => state.preset === 3);
  const amp = () => page.run(() => {
    const block = state.blocks.find((b) => b.category === "amp");
    return block && [block.name, block.params[0].value];
  });
  const before = await amp();
  await page.run(() => {
    const block = state.blocks.find((b) => b.category === "amp");
    openModels(block ? { block, epoch: state.epoch } : { spot: state.spots[0].id, epoch: state.epoch },
      block ? othersLike(block) : undefined);
  });
  assert.equal((await texts("#model-list h3"))[0], "Kept blocks (1)");
  assert.deepEqual(await texts("#model-list .kept button"), ["Use", "Delete"]);
  await page.tap("#model-list .kept .ways button");
  await page.until("with its knob", (gear, value) => state.blocks
    .some((b) => b.name === gear && b.params[0].value === value), name, knob.min);
  await page.tap("#undo");
  await page.until("as before", (was) => {
    const block = state.blocks.find((b) => b.category === "amp");
    return JSON.stringify(block ? [block.name, block.params[0].value] : null) === JSON.stringify(was);
  }, before ?? null);

  // An effect has no use for an amp, and one that is not on this pedal can only be deleted.
  await page.run(() => openModels({ block: { ...state.blocks[0], category: "reverb" }, epoch: state.epoch }, []));
  assert.equal(await count("#model-list .kept"), 0);
  await page.tap("#close-models");
  await page.run(() => takeKept([{ ...keptBlocks[0], gear: "Other" }]));
  await page.run(() => openModels({ spot: 1, epoch: state.epoch }));
  assert.match(await page.text("#model-list .kept"), /Other is not on this pedal/);
  await page.tap("#model-list .kept button");
  await page.tap("#cancel-forget-block");
  await page.tap("#model-list .kept button");
  await page.tap("#confirm-forget-block");
  await page.until("gone", () => !keptBlocks.length && !document.querySelector("#model-list .kept"));
});

test("a kept amp brings its cab, and a kept effect can be mono or stereo", async () => {
  await enter();
  const id = await page.run(() => state.blocks.find((b) => b.category === "amp").id);
  await page.run((block) => {
    const { model, cab } = models.flatMap((m) => (m.kind === "amp" ? m.choices : [])).find((c) => c.cab !== null);
    send({ type: "change_block", epoch: state.epoch, block, model, cab });
  }, id);
  await page.until("with a cab", (block) => state.blocks.some((b) => b.part_of === block), id);
  await page.run((block) => askToKeep(state.blocks.find((b) => b.id === block)), id);
  await page.type("#keep-block-name", "With its cab");
  await page.tap("#confirm-keep-block");
  await page.until("kept", () => keptBlocks.length === 1);
  const [{ cab, knobs }] = await page.run(() => keptBlocks);
  assert.equal(cab, await page.run((block) => state.blocks.find((b) => b.part_of === block).model, id));
  assert.ok(knobs.some((knob) => knob.on_cab) && knobs.some((knob) => !knob.on_cab));

  // It comes back with the cab, instead of the same amp without one.
  await page.tap("#undo");
  await page.until("as it was", (block) => !state.blocks.some((b) => b.part_of === block), id);
  await page.run((block) => openModels({ block: state.blocks.find((b) => b.id === block), epoch: state.epoch }), id);
  assert.deepEqual(await texts("#model-list .kept button"), ["Use", "Delete"]);
  await page.tap("#model-list .kept .ways button");
  await page.until("with the cab", (block, name) => state.blocks.some((b) => b.part_of === block && b.model === name),
    id, cab);

  // An effect offers what it can be, and they are listed by name and by type.
  await page.run(() => {
    const both = models.find((m) => m.kind !== "amp" && m.choices.length === 2);
    const effect = { gear: both.name, category: both.kind, cab: null, knobs: [] };
    takeKept([...keptBlocks, { ...effect, name: "Zebra" }, { ...effect, name: "Ant" }]);
    openModels({ spot: state.spots[0].id, epoch: state.epoch });
  });
  const names = () => page.run(() => [...document.querySelectorAll("#model-list .kept > :last-child > :first-child")]
    .map((node) => node.textContent));
  assert.deepEqual(await names(), ["Ant", "With its cab", "Zebra"]);
  assert.deepEqual((await texts("#model-list .kept button")).slice(0, 3), ["Mono", "Stereo", "Delete"]);
  await page.run(() => {
    $("model-type").value = models.find((m) => m.kind === "amp").category;
    drawModelList();
  });
  assert.deepEqual(await names(), ["With its cab"]);
  await page.tap("#close-models");

  // An amp that is only to be had without a cab comes without one.
  await page.run(() => {
    const m = models.find(({ kind }) => kind === "amp");
    m.choices = m.choices.filter((choice) => choice.cab === null);
    takeKept([{ name: "Alone", gear: m.name, category: "amp", cab: "a cab", knobs: [] }]);
    openModels({ spot: state.spots[0].id, epoch: state.epoch });
  });
  assert.deepEqual(await texts("#model-list .kept button"), ["Use", "Delete"]);
  await page.tap("#close-models");

  // Another preset has other blocks, so the question goes.
  await page.run((block) => askToKeep(state.blocks.find((b) => b.id === block)), id);
  await page.run(() => send({ type: "select_preset", index: 5, discard: true }));
  await page.until("gone", () => !$("keep-block").open && state.preset === 5);

  // After a refusal, somebody else's block of that name is no news.
  await page.run(() => {
    waitingFor = "Ant";
    show({ type: "error", message: "No." });
    show({ type: "kept_blocks", blocks: [{ name: "Ant", gear: "A", category: "eq", cab: null, knobs: [] }] });
  });
  assert.equal(await page.text("#message"), "No.");
  assert.equal(await page.run(() => { offline = true; return keptFor({}, "", "").length; }), 0);
});

test("gear to add or change to is in alphabetical order", async () => {
  await enter();
  /** The categories in the list whose names are not in order. */
  const wrong = () => page.run(() => {
    const groups = [];
    for (const row of $("model-list").children) {
      if (row.matches("h3")) groups.push([row.textContent]);
      if (row.matches(".model")) groups.at(-1).push(row.querySelector(":scope > :last-child > div").textContent);
    }
    const inOrder = (names) => names.toSorted((a, b) => a.localeCompare(b, undefined, { numeric: true }));
    return groups.filter(([, ...names]) => !names.length || names.join() !== inOrder(names).join());
  });
  await page.tap("#chain .add");
  assert.ok(await count("#model-list h3") > 5);
  assert.deepEqual(await wrong(), []);
  await page.tap("#close-models");
  await page.run(() => openModels({ block: state.blocks.find((b) => b.category === "modulation"), epoch: state.epoch },
    models.filter((m) => m.kind === "modulation" && m.choices.length)));
  assert.deepEqual(await wrong(), []);
  await page.tap("#close-models");
  await visit("gear");
  await page.tap("#names-line6");
  await visit("sound");
  await page.tap("#chain .add");
  assert.deepEqual(await wrong(), [], "by Line 6's names too");
});

test("an effect is changed for another of its type", async () => {
  await enter();
  const effect = await page.run(() => state.blocks.find((b) => b.category === "modulation"));
  const [lane, position] = [effect.lane, effect.position];
  await openCard(effect.id);
  await page.until("the choice", () => document.querySelector(".change")?.checkVisibility());
  const all = await page.run(() => models.filter((m) => m.kind === "modulation" && m.choices.length).length);
  assert.equal(await page.text(".change .what"), `Modulation, ${all} to choose from`);
  await page.tap(".change");
  assert.match(await page.text("#models-title"), /^Change BOSS CE-1/);
  assert.equal(await page.shown("#model-type"), false);
  assert.deepEqual(await texts("#model-list h3"), [`Modulation (${all})`]);
  assert.match(await page.text("#model-list > p"), /^The new one starts with its own settings/);
  assert.deepEqual(await texts("#model-list .now"), ["In use now"]);
  await page.type("#model-search", "phase 90"); // Line 6 made three of it
  await page.until("found", () => document.querySelectorAll("#model-list .model").length === 3);
  await page.tap("#model-list .ways button");
  await page.until("changed", (id) => /Phase 90/.test(state.blocks.find((b) => b.id === id)?.based_on), effect.id);
  const now = await page.run((id) => state.blocks.find((b) => b.id === id), effect.id);
  assert.deepEqual([now.lane, now.position], [lane, position], "in the same place");
  assert.equal((await state()).blocks.length, 7);
  assert.equal(await page.shown(`#piece-${effect.id} .param`), true, "it stays open, ready to set");
  // Adding offers everything again.
  await page.tap("#chain .add");
  assert.equal(await page.text("#models-title"), "Add a block");
  assert.equal(await page.shown("#model-type"), true);
  assert.equal(await count("#model-list .now"), 0);
});

test("an amp can be changed for itself with its cab", async () => {
  await enter();
  await openCard(2);
  await page.tap("#piece-2 .all-amps");
  const row = "#model-list .model:has(.now)";
  assert.deepEqual(await texts(`${row} button`), ["With cab", "Amp only"]);
  await page.tap(`${row} button`);
  await page.until("with its cab", () => state.blocks.length === 8);
  assert.equal(await page.text(`${card(2)} .tag`), "Amp + Cab");
  const cab = await page.run(() => state.blocks.find((b) => b.part_of === 2).id);
  await openCard(cab);
  assert.equal(await page.shown(`#piece-${cab} .change`), false, "it goes with its amp");
});

test("an amp is changed for one of its kind first, and the list keeps its place", async () => {
  await enter();
  await openCard(2);
  const shown = async () => [await texts("#model-shelf [aria-pressed=true]"), await count("#model-list .model")];
  const has = (kind) => page.run((k) => models.filter((m) => m.kind === "amp" && m.subtypes.includes(k)).length, kind);
  await page.tap("#piece-2 .all-amps");
  assert.deepEqual(await texts("#model-shelf button"), ["Guitar", "Bass"]);
  assert.deepEqual(await shown(), [["Guitar"], await has("Guitar")]);
  await page.tap("#model-shelf button:last-child");
  assert.deepEqual(await shown(), [["Bass"], await has("Bass")]);
  // One amp may not fill the list, so it is made too low to show all of it.
  const left = await page.run(() => {
    const list = $("model-list");
    list.style.maxHeight = "80px";
    list.scrollTop = 30;
    return list.scrollTop;
  });
  assert.ok(left > 0);
  await page.tap("#close-models");

  await page.tap("#piece-2 .all-amps");
  assert.deepEqual(await shown(), [["Bass"], await has("Bass")]);
  assert.equal(await page.run(() => $("model-list").scrollTop), left);
  await page.run(() => { $("model-list").style.maxHeight = ""; });
  await page.type("#model-search", "ampeg");
  await page.run(() => $("model-shelf").lastChild.focus()); // in the search it clears that first
  await page.key("Escape");
  await page.until("closed", () => !$("models").open);
  await page.tap("#piece-2 .all-amps");
  assert.equal(await page.run(() => $("model-search").value), "ampeg");
  await page.tap("#model-list .ways button");
  await page.until("a bass amp", () => /Ampeg/.test(state.blocks.find((b) => b.id === 2).based_on));

  await page.tap("#piece-2 .all-amps");
  assert.deepEqual((await shown())[0], ["Bass"], "still there, to try the next one");
  assert.match(await page.text("#model-list h3"), /^Amp \(\d of \d+\)$/);
  await page.tap("#model-shelf button:first-child");
  assert.match(await page.text("#model-list"), /Nothing matches\.\s+Bass has \d\.$/);
  await page.tap("#close-models");
  await page.tap("#undo");
  await page.until("the first one is back", () => !/Ampeg/.test(state.blocks.find((b) => b.id === 2).based_on));
  await page.tap("#piece-2 .all-amps");
  assert.deepEqual(await shown(), [["Guitar"], await has("Guitar")], "it is about another amp now");
  await page.tap("#close-models");

  // Everything else starts afresh, and has no kinds of its own.
  await openCard(0);
  await page.tap("#piece-0 .change");
  assert.equal(await page.shown("#model-shelf"), false);
  assert.equal(await page.run(() => $("model-search").value), "");
});

test("arrows play one amp after another", async () => {
  await enter();
  await openCard(2);
  const amp = () => page.run(() => state.blocks.find((b) => b.id === 2).name);
  const first = await amp();
  const list = await page.run(() => ampsLike(state.blocks.find((b) => b.id === 2)).amps.map((m) => m.name));
  const at = list.indexOf(first);
  const after = (step) => list[(at + step + list.length) % list.length];
  const place = async () => page.text("#piece-2 .stepper .place");
  assert.equal(await place(), `${at + 1} of ${list.length} guitar amps`);
  const top = () => page.run(() => document.querySelector("#piece-2 .stepper").getBoundingClientRect().top);
  await page.run(() => scrollTo(0, 400));
  await page.run(() => document.querySelector('#piece-2 [data-step="1"]').focus());
  const before = await top();
  await page.key("Enter");
  await page.until("the next one", (name) => state.blocks.find((b) => b.id === 2).name === name, after(1));
  await page.until("done", () => !swapping);
  assert.equal(await page.run(() => document.activeElement.dataset.step), "1", "the keyboard goes on from there");
  assert.ok(Math.abs(await top() - before) < 2, `it stays under the finger: ${before} and ${await top()}`);
  await page.tap('#piece-2 [data-step="1"]');
  await page.until("the one after", (name) => state.blocks.find((b) => b.id === 2).name === name, after(2));
  for (const step of [1, 0]) {
    await page.until("done", () => !swapping);
    await page.tap('#piece-2 [data-step="-1"]');
    await page.until("back", (name) => state.blocks.find((b) => b.id === 2).name === name, after(step));
  }
  assert.equal(await page.run(() => state.edited || state.can_undo), false, "as if nothing had been tried");
  await page.until("done", () => !swapping);
  await page.tap('#piece-2 [data-step="1"]');
  await page.until("the next one", (name) => state.blocks.find((b) => b.id === 2).name === name, after(1));
  await page.until("done", () => !swapping);
  await page.tap("#undo");
  await page.until("the first one", (name) => state.blocks.find((b) => b.id === 2).name === name, first);
  await page.tap('#piece-2 [data-step="-1"]');
  await page.until("the one before", (name) => state.blocks.find((b) => b.id === 2).name === name, after(-1));

  // They go through what the list was left with.
  await page.until("done", () => !swapping);
  await page.tap("#piece-2 .all-amps");
  await page.type("#model-search", "marshall");
  await page.tap("#model-list .ways button");
  await page.until("a Marshall", () => /Marshall/.test(state.blocks.find((b) => b.id === 2).based_on));
  assert.match(await place(), /^1 of \d+ for “marshall”$/);
  await page.tap('#piece-2 [data-step="1"]');
  await page.until("the next one", () => /^2 of \d+ for/.test(document.querySelector("#piece-2 .place").textContent));
});

test("an amp comes back as it was left, whatever else was done meanwhile", async () => {
  await enter();
  await openCard(2);
  // The pretend pedal's own blocks have no number.
  const amp = () => page.run(() => ({ ...state.blocks.find((b) => b.id === 2), number: null }));
  const { name, params } = await amp();
  // The one that no other amp is given.
  const { id, min, max, value } = params.find((p) => p.name === "Master");
  await page.run((change) => edit(change), { type: "set_param", block: 2, param: id, value: min + (max - min) * 0.3 });
  await page.until("the knob is turned", ([knob, was]) => (
    state.blocks.find((b) => b.id === 2).params.find((p) => p.id === knob).value !== was
  ), [id, value]);
  const left = await amp();
  await page.tap('#piece-2 [data-step="1"]');
  await page.until("the next one", (n) => state.blocks.find((b) => b.id === 2).name !== n && !swapping, name);
  const other = await page.run(() => state.blocks.find((b) => b.id !== 2 && !b.part_of));
  await page.run((change) => edit(change), { type: "set_enabled", block: other.id, enabled: !other.enabled });
  await page.until("it is switched", (b) => state.blocks.find((o) => o.id === b.id).enabled !== b.enabled, other);
  await page.tap('#piece-2 [data-step="-1"]');
  await page.until("back", (n) => state.blocks.find((b) => b.id === 2).name === n && !swapping, name);
  assert.deepEqual(await amp(), left);
  assert.notEqual(await page.run((b) => state.blocks.find((o) => o.id === b).enabled, other.id), other.enabled);
});

test("an amp that the pedal refuses is passed over", async () => {
  await enter();
  await openCard(2);
  await page.intercept();
  const next = () => page.run(() => document.querySelector('#piece-2 [data-step="1"]').ariaLabel);
  const first = await next();
  await page.tap('#piece-2 [data-step="1"]');
  assert.equal(await page.text("#piece-2 .place"), "Changing…");
  await page.tap('#piece-2 [data-step="1"]');
  const [asked, ...more] = await page.asked();
  assert.deepEqual([asked.type, asked.block, asked.step, asked.keep, more], ["change_block", 2, true, true, []]);
  await page.run(() => receive({ type: "error", message: "The pedal has no processing power left." }));
  const said = await page.text("#message");
  assert.match(said, /^.+ was not put in\. The pedal has no processing power left\.$/);
  assert.ok(first.endsWith(said.split(" was not")[0]));
  await page.tap('#piece-2 [data-step="1"]');
  const [again] = await page.asked();
  assert.notEqual(again.model, asked.model);
  // It is not up to the amp, so that one comes next all the same.
  await page.run(() => receive({ type: "error", message: "A backup is being made." }));
  assert.equal(await next(), first);
  await page.tell({ comparing: true });
  await page.tap('#piece-2 [data-step="1"]');
  assert.deepEqual(await page.asked(), [], "the saved version is only to be heard");
  await page.tell({ comparing: false });
  await page.tap('#piece-2 [data-step="1"]');
  // Another preset was loaded meanwhile.
  await page.tell({ preset: 1, epoch: 99 });
  assert.equal(await page.run(() => swapping), null);
  await page.tell({ preset: 0, epoch: 100, read_only: true });
  assert.equal(await page.shown("#piece-2 .stepper"), false);
});

test("an amp's card tells about it", async () => {
  await enter();
  await openCard(2);
  const row = "#piece-2 > .change:nth-last-of-type(2)";
  assert.match(await page.text(row), /^About this amp\s+What it is/);
  await page.tap(row);
  assert.equal(await page.text("#details-title"), await page.run(() => title(state.blocks.find((b) => b.id === 2))));
  await page.until("its story", () => document.querySelector("#details .story .note"));
  await page.until("its knobs", () => document.querySelectorAll("#details .option .note").length > 3);
  await page.tap("#close-details");
  assert.equal(await page.shown("#piece-2 .param"), true, "back at the open card");

  // One of its presets is not loaded over unsaved changes without a question.
  await page.run(() => edit({ type: "set_enabled", block: 2, enabled: false }));
  await page.until("changed", () => state.edited);
  await page.tap(row);
  await page.run(() => goTo(1));
  await page.until("asked", () => document.querySelector("dialog[open]:not(#details)"));
  assert.equal((await state()).preset, 0);

  await page.run(() => document.querySelector("dialog[open]").close());
  await openCard(0);
  assert.doesNotMatch(await page.text("#piece-0"), /About this/, "only for amps");
});

test("what few people turn on an amp waits behind a row", async () => {
  await enter();
  await openCard(2);
  const row = "#piece-2 .more-knobs";
  const isShown = (name) => page.run((n) => [...document.querySelectorAll("#piece-2 .param")]
    .find((node) => node.textContent.startsWith(n)).checkVisibility(), name);
  assert.match(await page.text(row), /^\d more knobs\s*Sag, .*Bias/);
  assert.deepEqual([await isShown("Master"), await isShown("Sag")], [true, false]);
  assert.equal(await page.run((r) => document.querySelector(r).ariaExpanded, row), "false");

  // What a pedal moves is said there.
  await page.run(() => {
    const { params } = state.blocks.find((b) => b.id === 2);
    const { id: param } = params.find((p) => p.name === "Sag");
    const assignment = { block: 2, param, controller: { kind: "pedal", number: 1 }, travel: null };
    receive({ ...state, assignments: [...state.assignments, assignment] });
  });
  assert.match(await page.text(row), /Sag \(EXP 1\), /);

  await page.tap(row);
  await page.until("they show", () => document.querySelector("#piece-2 .seldom .param")?.checkVisibility());
  assert.equal(await page.run((r) => document.querySelector(r).ariaExpanded, row), "true");
  assert.match(await page.text(row), /^Fewer knobs/);
  // Whoever wants them has them on every amp, also the next time.
  await enter();
  await openCard(2);
  assert.equal(await isShown("Sag"), true);
  await page.tap(row);
  await page.until("they are away", () => !document.querySelector("#piece-2 .seldom .param").checkVisibility());

  await openCard(0);
  assert.equal(await count("#piece-0 .more-knobs"), 0, "only amps have those");
});

test("an effect cannot be changed while only viewing", async () => {
  await enter();
  await openCard(0);
  assert.equal(await page.shown("#piece-0 .change"), true);
  await page.tell({ read_only: true });
  assert.equal(await page.shown("#piece-0 .change"), false);
});

test("an amp says whether it has a cab", async () => {
  await enter();
  const labels = await page.run(() => {
    const amp = state.blocks.find((b) => b.category === "amp");
    return ["amp", "preamp", "cab"].map((category) => kindOf({ ...amp, category }));
  });
  assert.deepEqual(labels, ["Amp only", "Preamp", "Cab"]);
  await page.tap(`${card(2)} .switch`);
  await page.until("off", () => !state.blocks[2].enabled);
  assert.ok((await texts("#chain .kind")).includes("Amp only, off"));
});

test("unsaved changes are only lost on purpose", async () => {
  await enter();
  await page.tap("#previous");
  await page.until("round to the last", () => state.preset === 127);
  assert.equal(await page.shown("#empty"), true);
  await page.tap("#next");
  await page.until("and back", () => state.preset === 0);
  await page.tap(`${card(0)} .switch`);
  await page.until("edited", () => state.edited);
  await page.tap("#next");
  assert.equal(await page.shown("#discard"), true);
  // The buttons say which one comes next, and all of it is on a phone on its side, also with the list.
  assert.deepEqual(await texts("#discard .stack button"),
    ["Save, then load 01B", "Load 01B without saving", "Stay here"]);
  await page.size(852, 393);
  await page.tap("#show-changes");
  await page.until("the list", () => $("discard-changes").checkVisibility());
  assert.equal(await page.run(() => [...document.querySelectorAll("#discard button, #discard-note")]
    .filter((node) => node.getBoundingClientRect().bottom > innerHeight).length), 0);
  await page.size(393, 852);
  await page.tap("#keep");
  assert.equal((await state()).preset, 0);
  await page.tap("#next");
  await page.tap("#lose");
  await page.until("moved on", () => state.preset === 1 && !state.edited);
});

test("quick taps on next and previous all count", async () => {
  await enter();
  await page.intercept();
  const { epoch } = await state();
  const all = [];
  const loads = async () => {
    all.push(...(await page.asked()).filter((c) => c.type === "select_preset").map((c) => c.index));
    return all;
  };
  await page.tap("#next");
  await page.tap("#next");
  await page.tap("#next");
  assert.deepEqual(await loads(), [1], "one at a time");
  await page.tell({ tempo: 99 });
  assert.deepEqual(await loads(), [1], "other news is no answer");
  await page.tell({ preset: 1, epoch: epoch + 1 });
  assert.deepEqual(await loads(), [1, 3], "past the one in between");
  await page.tap("#previous");
  await page.tell({ preset: 3, epoch: epoch + 2 });
  assert.deepEqual(await loads(), [1, 3, 2]);
  await page.tell({ preset: 2, epoch: epoch + 3 });
  assert.deepEqual(await loads(), [1, 3, 2], "there");

  // There and back, round the end of the list.
  for (const button of ["#previous", "#previous", "#previous", "#next"]) await page.tap(button);
  await page.tell({ preset: 1, epoch: epoch + 4 });
  assert.deepEqual((await loads()).slice(3), [1, 0]);
  await page.tap("#previous");
  await page.tell({ preset: 0, epoch: epoch + 5 });
  assert.deepEqual((await loads()).slice(5), [127]);

  // Whoever chooses another one meanwhile, here or elsewhere, has the last word.
  await page.tap("#next");
  await page.tell({ preset: 40, epoch: epoch + 6 });
  assert.equal((await loads()).length, 6);
  await page.tap("#next");
  await page.tap("#next");
  await page.run(() => load(7));
  await page.tell({ preset: 41, epoch: epoch + 7 });
  assert.deepEqual((await loads()).slice(6), [41, 7]);

  // And after an error or without a connection, a tap starts anew.
  for (const end of [() => show({ type: "error", message: "No." }), () => forgetAnswers()]) {
    await page.tap("#next");
    await page.tap("#next");
    await page.run(end);
    await page.tap("#next");
    assert.deepEqual((await loads()).slice(-2), [42, 42]);
    await page.run(() => forgetAnswers());
  }

  // Nor does one that could not be sent count.
  await page.run(() => { window.noted = send; send = () => false; });
  await page.tap("#next");
  await page.run(() => { send = window.noted; });
  const before = (await loads()).length;
  await page.tap("#next");
  assert.deepEqual((await loads()).slice(before), [42]);
  await page.run(() => forgetAnswers());

  // A busy pedal loads already, but does not say yet which one.
  const since = (await loads()).length;
  await page.tell({ preset: 10, epoch: epoch + 10 });
  await page.tap("#next");
  await page.tap("#next");
  await page.tell({ preset: 10, epoch: epoch + 11 });
  assert.deepEqual((await loads()).slice(since), [11]);
  await page.tell({ preset: 11, epoch: epoch + 11 });
  assert.deepEqual((await loads()).slice(since), [11, 12]);
  await page.tell({ preset: 12, epoch: epoch + 12 });

  // A pedal that is plugged in again does not change its preset by itself.
  await page.tap("#next");
  await page.tap("#next");
  await page.run(() => show({ ...state, problem: "Plug the pedal in." }));
  await page.run(() => show({ ...state, problem: null, preset: 13, epoch: state.epoch + 1 }));
  assert.deepEqual((await loads()).slice(since + 2), [13]);

  // Taps that never got an answer are forgotten after a while, also if it comes at last.
  for (const isTold of [false, true]) {
    await page.tap("#next");
    await page.tap("#next");
    await page.run(() => { steps.since -= ANSWER + 1; });
    if (isTold) await page.run(() => show({ ...state, preset: 14, epoch: state.epoch + 1 }));
    else await page.run(() => { $("next").click(); forgetAnswers(); });
  }
  assert.deepEqual((await loads()).slice(since + 3), [14, 14, 14]);
  await page.tell({ preset: 41, epoch: epoch + 20 });

  // Changes in the preset that has just been loaded are asked about like any others.
  await page.tap("#next");
  await page.tap("#next");
  await page.tell({ preset: 42, epoch: epoch + 21, edited: true });
  assert.equal(await page.shown("#discard"), true);
  assert.equal((await loads()).at(-1), 42);
});

test("what was changed just before a tap on another preset is asked about", async () => {
  await enter();
  const other = await browser.phone();
  await other.enter(server.address);
  /** Change something elsewhere, and tap here before the news of it has arrived. */
  const race = async (value, arrow = "#next", isRefusedFirst = true) => {
    await page.run(() => {
      window.late = [];
      window.hear = socket.onmessage;
      socket.onmessage = (event) => window.late.push(event);
    });
    await other.until("up to date", (epoch) => state.epoch === epoch, await page.run(() => state.epoch));
    await other.run((v) => edit({ type: "set_param", block: 0, param: 0, value: v }), value);
    await other.until("changed", (v) => state.edited && state.blocks[0].params[0].value === v, value);
    await page.tap(arrow);
    assert.equal(await page.shown("#discard"), false, "it does not know yet");
    await page.until("refused", () => window.late.some(({ data }) => JSON.parse(data).type === "error"));
    // Either can come first.
    await page.run((isFirst) => {
      const isRefusal = ({ data }) => JSON.parse(data).type === "error";
      socket.onmessage = window.hear;
      window.late.sort((a, b) => (isRefusal(b) - isRefusal(a)) * (isFirst ? 1 : -1)).forEach(window.hear);
    }, isRefusedFirst);
    assert.equal(await page.shown("#discard"), true);
    if (isRefusedFirst) assert.equal(await page.shown("#message"), false, "the question is enough");
    assert.match(await page.text("#discard-text"), /If you load 01B .+ without saving, they are lost\.$/);
    assert.equal((await state()).preset, 0);
  };
  await race(0.25);
  await page.tap("#keep");
  await page.tap("#next");
  await page.tap("#lose");
  await page.until("loaded", () => state.preset === 1 && !state.edited);
  assert.equal(await page.shown("#discard"), false);
  await page.tap("#previous");
  await page.until("back", () => state.preset === 0);
  await race(0.75);
  await page.tap("#save-first");
  await page.until("saved and loaded", () => state.preset === 1 && !state.edited);

  // The next song of a set list is on after that, whichever comes first.
  await page.run(() => send({ type: "add_setlist", name: "Friday" }));
  await page.until("the list", () => setlists.length);
  await page.run(() => [0, 1].forEach((preset) => {
    send({ type: "add_song", setlist: setlists[0].id, name: "", preset });
  }));
  await page.until("both songs", () => setlists[0].songs.length === 2);
  for (const [value, isRefusedFirst] of [[0.35, true], [0.65, false]]) {
    await page.run(() => playSong(setlists[0], setlists[0].songs[0]));
    await page.until("the first song", () => state.preset === 0 && $("set-song").textContent.startsWith("1 of 2"));
    await race(value, "#set-on", isRefusedFirst);
    await page.tap("#lose");
    await page.until("the second song", () => state.preset === 1 && $("set-song").textContent.startsWith("2 of 2"));
  }
  await other.close();

  // An answer that never came is no reason to ask much later.
  await page.intercept();
  await page.tap("#next");
  await page.run(() => { requested.since -= ANSWER + 1; });
  await page.tell({ edited: true });
  assert.equal(await page.shown("#discard"), false);
});

test("changes can be saved on the way to another preset", async () => {
  await enter();
  await page.tap(`${card(0)} .switch`);
  await page.until("edited", () => state.edited);
  const enabled = (await state()).blocks[0].enabled;
  await page.tap("#next");
  assert.match(await page.text("#discard-text"),
    /^“Glass Morning” has changes .* If you load 01B .+ without saving, they are lost\.$/);
  await page.tap("#save-first");
  await page.until("moved on", () => state.preset === 1 && !state.edited);
  await page.tap("#previous");
  await page.until("back", () => state.preset === 0);
  assert.equal((await state()).blocks[0].enabled, enabled, "it was saved");

  // If saving goes wrong, nothing is loaded.
  await page.tap(`${card(0)} .switch`);
  await page.until("edited again", () => state.edited);
  await page.intercept();
  await page.tap("#next");
  await page.tap("#save-first");
  assert.deepEqual((await page.asked()).map((c) => c.type), ["save"]);
  await page.run(() => show({ type: "error", message: "No." }));
  await page.tell({ edited: false });
  assert.deepEqual((await page.asked()).map((c) => c.type).filter((type) => type !== "save"), []);

  // The saved version is playing, so there is nothing to save.
  await page.tell({ edited: true, comparing: true });
  await page.tap("#next");
  assert.equal(await page.run(() => $("save-first").disabled), true);
});

test("changes can be saved on the way to another preset offline", async () => {
  await page.open(server.address);
  await page.until("the placeholder", () => !$("go-offline").disabled);
  await page.tap("#go-offline");
  await page.tap(`${card(0)} .switch`);
  await page.tap("#next");
  await page.tap("#save-first");
  assert.equal((await state()).preset, 1);
  assert.equal(await page.shown("#open-save"), false);
});

test("words of a note stay if the connection is lost while somebody writes", async () => {
  await enter();
  await page.intercept();
  const shown = () => page.run(() => [$("note-text").value, !$("note-draft").hidden]);
  await page.tap("#add-note");
  assert.deepEqual(await shown(), ["", false]);
  await page.type("#note-text", "Neck pickup");
  await page.tell({ problem: "Plug the pedal in." });
  assert.equal(await page.shown("#note"), false);
  await page.tell({ problem: null });
  await page.until("back", () => started);
  await page.tap("#add-note");
  assert.deepEqual(await shown(), ["Neck pickup", true]);
  // Somebody else wrote one meanwhile, which these words are not to replace unasked.
  await page.run(() => { notes = { 0: "Capo 2" }; });
  await page.tap("#confirm-note");
  assert.match(await page.text("#message"), /changed this note to “Capo 2”/);
  assert.equal(await page.run(() => $("note").open), true);
  await page.run(() => { notes = {}; [...drafts.values()][0].over = about.note = ""; $("message").click(); });
  // Also if it was sent and never arrived.
  await page.tap("#confirm-note");
  await page.tap("#add-note");
  assert.deepEqual(await shown(), ["Neck pickup", true]);
  // Another preset has nothing to do with it.
  await page.tap("#cancel-note");
  await page.tap("#add-note");
  assert.deepEqual(await shown(), ["", false], "somebody did not want it");
  await page.type("#note-text", "Tune down");
  await page.run(() => { $("note").close(); state.preset = 1; $("add-note").onclick(); });
  assert.deepEqual(await shown(), ["", false]);
  await page.type("#note-text", "Loud");
  await page.run(() => { $("note").close(); state.preset = 0; $("add-note").onclick(); });
  assert.deepEqual(await shown(), ["Tune down", true]);
  await page.run(() => { $("note").close(); state.preset = 1; $("add-note").onclick(); });
  assert.deepEqual(await shown(), ["Loud", true], "each preset has its own");
  await page.tap("#cancel-note");
  await page.run(() => { state.preset = 0; $("add-note").onclick(); });
  // Once it is kept, that is what counts.
  await page.run(() => { notes = { 0: "Tune down" }; drawNote(); $("note").close(); $("open-note").onclick(); });
  assert.deepEqual(await shown(), ["Tune down", false]);
  await page.type("#note-text", "Tune down ");
  await page.tap("#confirm-note");
  assert.equal(await page.run(() => drafts.size), 0, "nothing new");
});

test("a note never goes to another preset or over what somebody else wrote", async () => {
  await enter();
  await page.intercept();
  await page.tap("#add-note");
  await page.type("#note-text", "Neck pickup");
  const call = (name) => page.run((to) => { presets = presets.map((p) => (p.index ? p : { ...p, name: to })); }, name);
  await call("Brick House");
  await page.tap("#confirm-note");
  assert.match(await page.text("#message"), /^01A has “Brick House” now\. Copy your words/);
  assert.equal(await page.run(() => $("note").open && $("note-text").value), "Neck pickup");
  await page.type("#note-text", "Neck pickup, D");
  assert.deepEqual(await page.run(() => [...drafts.keys()]), ["0 Glass Morning"],
    "the words stay with the preset they are about");
  await call("Glass Morning");
  await page.run(() => { notes = { 0: "Capo 2" }; });
  await page.tap("#confirm-note");
  assert.match(await page.text("#message"), /changed this note to “Capo 2”/);
  // However long that is, the button is in sight.
  await page.run(() => { notes = { 0: "Wide ".repeat(40) }; });
  for (const size of [[320, 568], [852, 393]]) {
    await page.size(...size);
    await page.run(() => { about.note = ""; });
    await page.tap("#confirm-note");
    const isCovered = await page.run(() => {
      const [words, button] = ["message", "confirm-note"].map((id) => $(id).getBoundingClientRect());
      return words.height === 0 || words.top < button.bottom || words.bottom > innerHeight || button.top < 0;
    });
    assert.equal(isCovered, false, size.join("x"));
  }
  await page.size(375, 812);
  await page.run(() => { notes = {}; });
  await page.tap("#confirm-note");
  assert.match(await page.text("#message"), /deleted this note/);
  assert.deepEqual(await page.asked(), []);
  await page.tap("#confirm-note");
  assert.deepEqual(await page.asked(), [{ type: "set_note", index: 0, note: "Neck pickup, D", was: "" }]);
});

test("a note that somebody else keeps in the same moment is not replaced", async () => {
  await enter();
  await page.tap("#add-note");
  await page.type("#note-text", "Neck pickup");
  // The news of theirs is still on its way here.
  await page.run(() => {
    send({ type: "set_note", index: 0, note: "Capo 2" });
    $("note-form").requestSubmit();
  });
  await page.until("refused", () => /^Somebody else just changed/.test($("message").textContent));
  assert.equal(await page.run(() => $("note").open && $("note-text").value), "Neck pickup");
  await page.until("theirs", () => notes[0] === "Capo 2");
  await page.tap("#confirm-note");
  assert.match(await page.text("#message"), /changed this note to “Capo 2”/);
  await page.tap("#confirm-note");
  await page.until("kept", () => notes[0] === "Neck pickup");
  // That question is over, whatever goes wrong later.
  await page.run(() => {
    const line = socket;
    socket = null;
    send({ type: "set_favorite", index: 0, starred: true });
    socket = line;
  });
  assert.match(await page.text("#message"), /^There is no connection right now/);
  assert.equal(await page.run(() => $("note").open), false);
  await page.run(() => send({ type: "set_note", index: 0, note: "" }));
  await page.until("clean again", () => !notes[0]);
});

test("a preset can have a note", async () => {
  await enter();
  assert.equal(await page.shown("#open-note"), false);
  await page.tap("#add-note");
  assert.equal(await page.text("#note-title"), "Note for 01A Glass Morning");
  await page.type("#note-text", "Neck pickup, tune down to D");
  await page.tap("#cancel-note");
  assert.equal(await page.shown("#open-note"), false);
  await page.tap("#add-note");
  await page.type("#note-text", "Neck pickup, tune down to D");
  await page.tap("#confirm-note");
  await page.until("it is there", () => $("open-note").textContent.startsWith("Neck pickup"));
  // It was written far below. What was kept is in sight, and the keyboard is there.
  const isAt = (id) => page.run((i) => {
    const { top, bottom } = $(i).getBoundingClientRect();
    return document.activeElement === $(i) && top >= 0 && bottom <= innerHeight;
  }, id);
  assert.equal(await isAt("open-note"), true);
  await page.tap("#next");
  await page.until("another has none", () => $("open-note").hidden && !$("add-note").hidden);
  await page.tap("#previous");
  await page.until("still there", () => $("open-note").textContent.startsWith("Neck pickup"));
  assert.equal(await page.shown("#add-note"), false);

  // If it only shows once another preset plays, the page stays where it is, also on the way back.
  await page.run(() => { noted = 0; state.preset = 1; drawNote(); });
  assert.equal(await page.run(() => { state.preset = 0; drawNote(); return noted; }), null);

  // Without one, that is where another can be written.
  await page.tap("#open-note");
  await page.type("#note-text", "");
  await page.tap("#confirm-note");
  await page.until("it is gone", () => $("open-note").hidden);
  assert.equal(await isAt("add-note"), true);
  await page.tap("#add-note");
  await page.type("#note-text", "Bridge pickup");
  await page.tap("#confirm-note");
  await page.until("another one", () => $("open-note").textContent === "Bridge pickup");

  // One that is refused can be corrected, and the same one again is not sent.
  await page.tap("#open-note");
  await page.run(() => { $("note-text").value = "a".repeat(201); });
  await page.tap("#confirm-note");
  await page.until("refused", () => $("message").checkVisibility() && $("note").open);
  await page.tap("#cancel-note");
  await page.intercept();
  await page.tap("#open-note");
  await page.tap("#confirm-note");
  assert.deepEqual(await page.asked(), []);
});

test("notes go along offline too", async () => {
  await page.open(server.address);
  await page.until("the placeholder", () => !$("go-offline").disabled);
  await page.tap("#go-offline");
  await page.tap("#add-note");
  await page.type("#note-text", "Drop D");
  await page.tap("#confirm-note");
  assert.equal(await page.text("#open-note"), "Drop D");
  assert.equal(await page.shown("#full"), false, "nothing can be added here, but not for want of room");
  await page.run(() => send({ type: "move_preset", from: 0, to: 2, swap: false, name: presets[0].name }));
  assert.deepEqual(await page.run(() => notes), { 2: "Drop D" });
  await page.run(() => send({ type: "set_note", index: 2, note: "" }));
  assert.deepEqual(await page.run(() => notes), {});
});

test("something can be added at the start", async () => {
  await enter();
  const names = () => page.run(() => state.blocks.toSorted((a, b) => a.position - b.position).map((b) => b.name));
  const before = await names();
  await page.tap("#chain .begin");
  assert.equal(await page.text("#models-title"), "Add a block at the start");
  await page.type("#model-search", "klon");
  await page.until("found", () => document.querySelectorAll("#model-list .model").length === 1);
  await page.tap("#model-list .ways button");
  await page.until("it is there", (count) => state.blocks.length === count + 1, before.length);
  assert.deepEqual((await names()).slice(1), before);
  assert.equal(await page.shown("#full"), true, "that was the last place");
  assert.deepEqual(await texts('.toggle[aria-expanded=true] .piece-name'), ["Klon Centaur"], "ready to set");
  assert.equal(await page.shown("#chain .begin"), false);
  assert.equal(await count("#chain .add"), 0);
  await page.tap("#undo");
  await page.until("both in one step", (count) => state.blocks.length === count, before.length);
  assert.deepEqual(await names(), before);
  assert.equal(await page.shown("#full"), false);

  // A block can be moved there too. The keyboard stays with it, and not with its neighbor.
  const third = `#chain [data-place='${await page.run(() => state.blocks[2].id)}']`;
  const start = (id) => page.run((block) => { moving = { block, epoch: state.epoch }; draw(); }, id);
  await start(0);
  const label = await page.run(() => document.querySelector("#chain .begin").ariaLabel);
  assert.equal(label, "Leave MXR Dyna Comp at the start");
  await page.run((place) => { const tile = document.querySelector(place); tile.focus(); tile.click(); }, third);
  const isFirst = (name) => state.blocks.toSorted((a, b) => a.position - b.position)[0].name === name;
  await page.until("moved", isFirst, before[1]);
  assert.match(await page.run(() => document.activeElement.textContent), /^MXR Dyna Comp/);
  await start(await page.run((name) => state.blocks.find((b) => b.name === name).id, before[0]));
  await page.tap("#chain .begin");
  await page.until("back", isFirst, before[0]);
  assert.deepEqual(await names(), before);

  // Other news that comes first opens nothing: it is not there yet.
  await page.intercept();
  await page.tap("#chain .begin");
  await page.tap("#model-list .ways button");
  const [asked] = await page.asked();
  assert.deepEqual([asked.type, asked.before], ["add_block", 0]);
  await page.tell({ tempo: 91 });
  assert.equal(await count(".toggle[aria-expanded=true]"), 0);
  // If the pedal cannot move it, it is the last one that opens, and that is said.
  await page.run((spot) => {
    const last = state.blocks.at(-1);
    const added = { ...last, id: spot, name: "Minotaur", based_on: "Klon Centaur", position: last.position + 1 };
    receive({ ...state, blocks: [...state.blocks, added], spots: [] });
  }, asked.spot);
  assert.deepEqual(await texts(".toggle[aria-expanded=true] .piece-name"), ["Klon Centaur"]);
  assert.match(await page.text("#message"), /^It could only be added at the end/);
});

test("the keyboard stays with its block when there is room at the start again", async () => {
  await enter();
  await page.intercept();
  const was = await state();
  const last = was.blocks.at(-1);
  const eighth = { ...last, id: last.id + 1, position: last.position + 1, part_of: null };
  await page.tell({ blocks: [...was.blocks, eighth], spots: [] });
  await page.run(() => document.querySelector("#chain [data-place='2']").focus());
  const isOn = () => page.run(() => document.activeElement.dataset.place);
  await page.tell({ blocks: was.blocks, spots: was.spots });
  assert.equal(await page.shown("#chain .begin"), true);
  assert.equal(await isOn(), "2");
  await page.tell({ blocks: [...was.blocks, eighth], spots: [] });
  assert.equal(await isOn(), "2");
});

test("words that not everybody knows are explained", async () => {
  await enter();
  await page.tap("#chain .add");
  assert.match(await page.text("#model-list > p"), /^Stereo keeps left and right apart/);
  await page.choose("#model-type", "Amp");
  assert.equal(await count("#model-list > p"), 0, "amps have no two versions");
});

test("the keyboard keeps its place", async () => {
  await enter();
  const focused = () => page.run(() => document.activeElement.id || document.activeElement.dataset.index
    || document.activeElement.textContent);
  await page.tap(`${card(0)} .switch`);
  await page.until("edited", () => state.can_undo);
  await page.run(() => { $("undo").focus(); $("undo").click(); });
  await page.until("undone", () => state.can_redo && !$("redo").disabled);
  assert.equal(await focused(), "redo", "there is no more to undo");
  await visit("system");
  assert.equal(await focused(), "system-title", "the menu has gone");
  await page.run(() => { $("open-files").focus(); $("open-files").click(); });
  assert.equal(await focused(), "files-title");
  assert.equal(await page.run(() => document.title), "Files – Firewalker");
  await visit("presets");
  await page.run(() => { document.querySelector("[data-index='2']").focus(); });
  await page.run(() => document.activeElement.click());
  await page.until("the Live page", () => !$("sound").hidden);
  assert.equal(await focused(), "open-presets");
  assert.equal(await page.run(() => document.title), "Firewalker");

  // What is in its place takes over when a favorite goes.
  await page.run(() => { for (const index of [0, 1, 2]) send({ type: "set_favorite", index, starred: true }); });
  await page.until("starred", () => favorites.size === 3);
  await visit("presets");
  await page.tap("#show-favorites");
  await page.run(() => { const star = document.querySelector("[data-star='1']"); star.focus(); star.click(); });
  await page.until("gone", () => document.querySelectorAll("[data-star]").length === 2);
  assert.equal(await page.run(() => $("preset-list").contains(document.activeElement)), true);
  // With nothing left there is nowhere to go.
  for (const index of [0, 2]) {
    await page.run((i) => {
      const star = document.querySelector(`[data-star='${i}']`);
      star.focus();
      star.click();
    }, index);
    await page.until("gone too", (i) => !favorites.has(i), index);
  }
});

test("the Presets page fits when it is enlarged", async () => {
  await page.size(262, 568);
  await enter();
  await visit("presets");
  assert.equal(await page.run(() => document.documentElement.scrollWidth), 262);
  const right = await page.run(() => $("choose-deleted").getBoundingClientRect().right);
  assert.ok(right <= 262, `Delete… ends at ${right}`);
});

test("an amp keeps its knobs when it is changed for another, if wanted", async () => {
  await enter();
  await page.intercept();
  const choose = async (category) => {
    await page.run((kind) => {
      const block = state.blocks.find((b) => b.category === kind);
      openModels({ block, epoch: state.epoch }, othersLike(block));
    }, category);
    const isOffered = await page.shown("#keep-knobs-row");
    const note = await page.text("#model-list .helix");
    await page.tap("#model-list .ways button");
    return [isOffered, note.slice(0, 5), (await page.asked()).at(-1).keep];
  };
  assert.deepEqual(await choose("amp"), [true, "Knobs", true]);
  await page.run(() => openModels({ block: state.blocks.find((b) => b.category === "amp"), epoch: 1 }));
  await page.tap("#keep-knobs");
  assert.match(await page.text("#model-list .helix"), /^The new one starts/);
  await page.tap("#close-models");
  assert.deepEqual(await choose("amp"), [true, "The n", false]);
  assert.deepEqual(await choose("drive"), [false, "The n", false]);
  await page.run(() => openModels({ block: state.blocks.find((b) => b.category === "amp"), epoch: 1 }));
  await page.tap("#keep-knobs");
  assert.match(await page.text("#model-list .helix"), /^Knobs that both have/);
});

test("changes from before the pedal was off can be brought back", async () => {
  await enter();
  await page.intercept();
  assert.equal(await page.shown("#unsaved"), false);
  const unsaved = { index: 0, name: "Glass Morning", taken: 1766700000 };
  await page.tell({ unsaved });
  const text = await page.text("#unsaved-text");
  assert.match(text, /^Unsaved changes from [^.]*\.$/);
  await page.tap("#bring-back");
  assert.deepEqual((await page.asked()).at(-1), { type: "bring_back", wanted: true });

  await page.tell({ unsaved: { ...unsaved, index: 5, name: "Other" } });
  assert.match(await page.text("#unsaved-text"), /^02B Other has unsaved changes from .*\. Bringing them .* 02B\.$/);
  await page.tap("#leave-unsaved");
  assert.deepEqual((await page.asked()).at(-1), { type: "bring_back", wanted: false });
  await page.tell({ unsaved: null });
  assert.match(await page.text("#message"), /^They are kept under Earlier versions/);
  await page.run(() => { $("message").hidden = true; });
  // If that failed, bringing them back says so, and not that they were left.
  await page.tell({ unsaved });
  await page.tap("#leave-unsaved");
  await page.run(() => receive({ type: "error", message: "The disk is full." }));
  await page.tap("#bring-back");
  await page.tell({ unsaved: null });
  assert.match(await page.text("#message"), /^Your changes are back/);
  await page.run(() => { $("message").hidden = true; });

  // Other changes come first.
  const first = async (index) => {
    await page.tell({ unsaved: { ...unsaved, index }, edited: true });
    assert.equal(await page.run(() => $("bring-back").disabled), true);
    return (await page.text("#unsaved-text")).split(". ").at(-1);
  };
  assert.equal(await first(0), "To bring them back, first undo what you just changed.");
  assert.equal(await first(5), "To bring them back, first save or undo what you just changed.");
  await page.tell({ unsaved, edited: false });
  assert.equal(await page.shown("#message"), false);
  await page.tap("#bring-back");
  await page.tell({ unsaved: null, edited: true });
  assert.equal(await page.text("#message"), "Your changes are back. Save to keep them.");
});

test("a change is saved after a question", async () => {
  await enter();
  assert.equal(await page.shown("#open-save"), false, "there is nothing to save");
  await page.tap(`${card(0)} .switch`);
  await page.until("offered", () => !$("open-save").hidden && $("open-save").textContent === "Save…");
  await page.tap("#open-save");
  await lookedUp();
  assert.equal(await page.text("#save-title"), "Save your changes?");
  assert.equal(await page.text("#confirm-save"), "Save to 01A");
  assert.equal(await page.text("#open-save-as"), "Save as new…");
  assert.doesNotMatch(await page.text("#save-text"), /old version/, "nothing keeps one here");
  await page.tap("#cancel-save");
  assert.equal((await state()).edited, true);
  await page.tap("#open-save");
  await page.tap("#confirm-save");
  await page.until("saved", () => !state.edited && $("open-save").hidden);
  await page.tap("#next");
  await page.until("away", () => state.preset === 1);
  await page.tap("#previous");
  await page.until("back", () => state.preset === 0);
  assert.equal((await state()).blocks[0].enabled, false);
});

/** What the question before saving lists. */
const listed = () => page.run(() => [...$("save-changes").children].map((li) =>
  [...li.children].map((part) => part.textContent).join(": ")));
const lookedUp = () => page.until("looked up", () => $("save").open);

test("what was changed is listed before saving", async () => {
  await enter();
  const name = await page.run(() => title(state.blocks[0]));
  await page.tap(`${card(0)} .switch`);
  await page.run(() => {
    const { id, params: [knob] } = state.blocks[0];
    edit({ type: "set_param", block: id, param: knob.id, value: knob.value === knob.max ? knob.min : knob.max });
    edit({ type: "set_tempo", bpm: 133 });
  });
  await page.until("changed", () => state.tempo === 133);
  await page.tap("#open-save");
  await lookedUp();
  const [first, second, ...more] = await listed();
  assert.match(first, /^Tempo: [\d.]+ → 133$/);
  assert.ok(second.startsWith(`${name}: off, `), second);
  assert.match(second, /, .+ \S+ → \S+/);
  assert.deepEqual(more, []);
  assert.equal(await page.text("#save-note"), "");
  await page.tap("#confirm-save");
  await page.until("saved", () => !state.edited);
});

test("what would be lost is listed when going to another preset", async () => {
  await enter();
  const shown = () => page.run(() => [!$("discard-changes").hidden, $("show-changes").textContent,
    $("show-changes").getAttribute("aria-expanded"), [...$("discard-changes").children].map((li) => li.textContent)]);
  await page.run(() => edit({ type: "set_tempo", bpm: 133 }));
  await page.until("changed", () => state.tempo === 133);
  await page.tap("#next");
  assert.deepEqual((await shown()).slice(0, 3), [false, "Show what changed", "false"]);
  await page.tap("#show-changes");
  await page.until("listed", () => !$("discard-changes").hidden);
  const [, label, expanded, [tempo, ...others]] = await shown();
  assert.deepEqual([label, expanded, others], ["Hide what changed", "true", []]);
  assert.match(tempo, /^Tempo[\d.]+ → 133$/);
  assert.equal(await page.text("#discard-note"), "");
  // Somebody still turns something, on the pedal or on another phone.
  await page.tell({ tempo: 144 });
  assert.match((await shown())[3][0], /→ 144$/);
  await page.tap("#show-changes");
  assert.deepEqual((await shown()).slice(0, 3), [false, "Show what changed", "false"]);

  // It is about one snapshot, and closed again when the question is asked anew.
  await page.tap("#show-changes");
  await page.until("listed again", () => !$("discard-changes").hidden);
  await page.tell({ snapshot: 1 });
  assert.equal((await shown())[0], false);
  await page.tell({ snapshot: 0 });
  await page.tap("#show-changes");
  await page.until("and again", () => !$("discard-changes").hidden);
  await page.tap("#keep");
  await page.tap("#next");
  assert.equal((await shown())[0], false);

  // The answer comes too late, or not at all.
  await page.run(() => {
    window.reallyAsk = ask;
    window.answers = [];
    ask = () => new Promise((resolve) => { window.answers.push(resolve); });
  });
  const answer = () => page.run(async () => {
    window.answers.shift()(await window.reallyAsk("/saved"));
    await new Promise((resolve) => { setTimeout(resolve, 50); });
    return !$("discard-changes").hidden;
  });
  await page.tap("#show-changes");
  await page.tap("#keep");
  assert.equal(await answer(), false, "the question is closed");
  await page.tap("#next");
  await page.tap("#show-changes");
  await page.tap("#keep");
  await page.tap("#next");
  assert.equal(await answer(), false, "it was for the question before");
  await page.tap("#show-changes");
  await page.run(() => $("lose").focus());
  assert.equal(await answer(), true);
  assert.equal(await page.run(() => document.activeElement.id), "lose");
  await page.tap("#keep");
  // Only one of the two questions is asked.
  await page.run(() => { $("open-save").click(); $("next").click(); });
  await answer();
  assert.deepEqual(await page.run(() => [$("save").open, $("discard").open]), [false, true]);
  await page.tap("#keep");
  await page.run(() => { ask = async () => undefined; });
  await page.tap("#next");
  await page.tap("#show-changes");
  await page.until("told", () => !$("discard-note").hidden);
  assert.match(await page.text("#discard-note"), /cannot be shown right now/);
  await page.run(() => { ask = window.reallyAsk; });
  await page.tap("#keep");

  // The saved version is what is playing, so there is nothing to compare it with.
  await page.tell({ comparing: true });
  await page.tap("#next");
  assert.equal(await page.run(() => $("show-changes").hidden), true);
});

test("every kind of change is told apart", async () => {
  await enter();
  const kinds = await page.run(async () => {
    const saved = await ask("/saved");
    const now = structuredClone(state);
    const of = (change) => {
      state = structuredClone(now);
      change(state);
      const found = changesSince(saved).map((pair) => pair.join(": "));
      state = now;
      return found;
    };
    const { name } = now.blocks[1];
    const knobs = now.blocks[0].params;
    const swap = (s) => {
      const [a, b] = s.blocks;
      [a.position, b.position] = [b.position, a.position];
      // As the pedal numbers them, by place.
      for (const one of s.assignments) one.block = { [a.id]: b.id, [b.id]: a.id }[one.block] ?? one.block;
      [a.id, b.id] = [b.id, a.id];
    };
    // Offline, how far a pedal moves a knob can be without its words.
    const wordless = (s) => {
      const travel = { min: 0, max: 1 };
      const one = { block: s.blocks[0].id, param: knobs[0].id, controller: { kind: "midi", number: 7 } };
      saved.assignments.push({ ...one, travel: { ...travel, min_text: "0.0", max_text: "10.0" } });
      s.assignments.push({ ...one, travel: { ...travel, min_text: null, max_text: null } });
    };
    const byHair = (s) => { s.blocks[0].params[0].value += 1e-6; };
    const isKnob = now.blocks[0].params[0].options.length === 0;
    return {
      title: title(now.blocks[1]), first: title(now.blocks[0]), name, isKnob, knob: knobs[0].name,
      nothing: of(() => {}),
      on: of((s) => { s.blocks[1].enabled = true; }),
      removed: of((s) => s.blocks.splice(1, 1)),
      added: of((s) => s.blocks.push({ ...s.blocks[1], id: 99, position: 60 })),
      moved: of(swap),
      hair: of(byHair),
      isRecalledSaid: (() => {
        savedVersion = { ...saved, snapshot: 1 };
        state = structuredClone(now);
        state.assignments.push({ controller: { kind: "snapshots" } });
        const said = comparedInWords(0);
        state = now;
        return said;
      })(),
      assigned: of((s) => s.assignments.push({ block: s.blocks[0].id, param: null, travel: null,
        controller: { kind: "midi", number: 7 } })),
      renamed: of((s) => { s.snapshots[0] = "Loud"; }),
      divided: of((s) => { saved.fork = { split: 0, join: 60 }; s.fork = { split: 60, join: 60 }; }),
      recalled: of((s) => {
        saved.fork = s.fork;
        s.snapshot = 1;
        s.blocks[0].params[0].value += 1;
        s.assignments.push({ block: s.blocks[0].id, param: s.blocks[0].params[0].id, travel: null,
          controller: { kind: "snapshots" } });
      }),
      wordless: of(wordless),
      split: of((s) => { s.assignments = structuredClone(saved.assignments); s.blocks[0].lane = 1; }),
      joined: of((s) => { s.assignments = structuredClone(saved.assignments); saved.blocks[0].lane = 1; }),
    };
  });
  assert.ok(kinds.isKnob);
  assert.deepEqual(kinds.nothing, []);
  assert.deepEqual(kinds.wordless, []);
  assert.match(kinds.isRecalledSaid, /^Knobs that snapshots change are not compared/);
  assert.deepEqual(kinds.on, [`${kinds.title}: on`]);
  assert.deepEqual(kinds.removed, [`${kinds.title}: removed`]);
  assert.deepEqual(kinds.added, [`${kinds.title}: added`]);
  assert.deepEqual(kinds.moved, ["Blocks: in other places"]);
  assert.deepEqual(kinds.hair, [`${kinds.first}: ${kinds.knob} slightly different`]);
  assert.deepEqual(kinds.assigned, ["Footswitches and pedals: do something else"]);
  assert.match(kinds.renamed.join(), /^Snapshot 1: .+ → Loud$/);
  assert.deepEqual(kinds.divided, ["Blocks: in other places"]);
  assert.deepEqual(kinds.recalled, ["Footswitches and pedals: do something else"], "the snapshot moved the knob");
  assert.deepEqual(kinds.split, ["Blocks: now on two paths"]);
  assert.deepEqual(kinds.joined, ["Blocks: now on one path"]);
});

/** Change something in the third snapshot and go back to the first. Then change it back. */
const changeElsewhere = async () => {
  const play = async (index) => {
    await page.tap(`#snapshots button:nth-child(${index + 1})`);
    await page.until("it plays", (wanted) => state.snapshot === wanted, index);
  };
  const isOn = () => page.run(() => state.blocks[0].enabled);
  const turn = async () => {
    const before = await isOn();
    await page.tap(`${card(0)} .switch`);
    await page.until("switched", (was) => state.blocks[0].enabled !== was, before);
  };
  await play(2);
  const name = await page.run(() => title(state.blocks[0]));
  await turn();
  const now = await isOn();
  await play(0);
  assert.equal(await page.shown("#open-save"), true);
  await page.tap("#open-save");
  await lookedUp();
  assert.deepEqual(await listed(), [`In snapshot 3: ${name} ${now ? "on" : "off"}`]);
  assert.equal(await page.text("#save-note"), "");
  await page.tap("#cancel-save");
  await play(2);
  await turn();
  await page.until("nothing is unsaved", () => !state.edited);
  assert.equal(await page.shown("#open-save"), false);
};

test("what is different in another snapshot is listed, and nothing once it is changed back", async () => {
  await enter();
  // One that never played takes over from the one before, and would then be new.
  for (const index of [2, 0]) {
    await page.run((wanted) => edit({ type: "select_snapshot", index: wanted }), index);
    await page.until("it plays", (wanted) => state.snapshot === wanted, index);
  }
  await changeElsewhere();
  // A knob that only this snapshot moves has no name here, and a block may be gone by now.
  const [name, said] = await page.run(() => {
    const [{ id }] = state.blocks;
    return [title(state.blocks[0]),
      changesElsewhere({ snapshot: 1, switched: [[99, true], [id, true]], has_more: true })];
  });
  assert.deepEqual(said, ["In snapshot 2", `${name} on, some settings changed`]);
});

test("changes in another snapshot are listed offline too", async () => {
  await page.open(server.address);
  await page.until("the placeholder", () => !$("go-offline").disabled);
  await page.tap("#go-offline");
  await changeElsewhere();
});

test("the list keeps up while the question is open, and nothing moves", async () => {
  await enter();
  await page.run(() => edit({ type: "set_tempo", bpm: 133 }));
  await page.until("changed", () => state.tempo === 133);
  await page.tap("#open-save");
  await lookedUp();
  const place = () => page.run(() => $("confirm-save").getBoundingClientRect().top);
  const before = await place();
  await page.run(() => {
    for (const { id, params: [knob] } of state.blocks.slice(0, 4)) {
      edit({ type: "set_param", block: id, param: knob.id, value: knob.value === knob.max ? knob.min : knob.max });
    }
  });
  await page.until("listed too", () => $("save-changes").children.length > 3);
  assert.equal(await place(), before);
  await page.run(() => draw()); // news that changes nothing here
  assert.equal(await place(), before);
  // The list is about one snapshot.
  await page.run(() => edit({ type: "select_snapshot", index: 1 }));
  await page.until("closed", () => !$("save").open);
});

test("nobody is asked to save what cannot be saved any more", async () => {
  await enter();
  await page.tell({ edited: true });
  await page.run(() => {
    window.fetch = () => new Promise((resolve) => { window.answerSaved = resolve; });
  });
  await page.tap("#open-save");
  await page.tell({ problem: "Plug the pedal in." });
  await page.run(() => window.answerSaved(new Response("{}")));
  await page.until("said", () => /Nothing was saved/.test($("message").textContent));
  assert.equal(await page.run(() => $("save").open), false);
});

test("a knob that is turned offline shows and lists its new value", async () => {
  await page.open(server.address);
  await page.until("ready", () => isOnline && !$("go-offline").disabled);
  await page.tap("#go-offline");
  await openCard(0);
  const { name, max } = await page.run(() => {
    const { id, params: [knob] } = state.blocks[0];
    edit({ type: "set_param", block: id, param: knob.id, value: knob.max });
    return knob;
  });
  const shown = await page.text("#piece-0 .param output");
  assert.equal(parseFloat(shown), max);
  await page.tap("#open-save");
  await lookedUp();
  const [change] = await listed();
  assert.ok(change.includes(`${name} `) && change.endsWith(`→ ${shown}`), change);
});

test("a browser asks the server how a knob that was turned offline is written", async () => {
  await withOwnPresets(TAKEN);
  await page.run(() => {
    const before = window.fetch;
    window.asked = [];
    window.fetch = (path, options) => {
      if (path !== "/offline-edits/values") return before(path, options);
      window.asked.push(options.body);
      return Promise.resolve(new Response(JSON.stringify(JSON.parse(options.body).map(() => "5.8"))));
    };
  });
  await page.tap("#go-offline");
  const turn = (value) => page.run((v) => {
    const block = state.blocks.find((b) => b.model && b.params.some((p) => !p.options.length));
    const knob = block.params.find((p) => !p.options.length);
    send({ type: "set_param", epoch: state.epoch, block: block.id, param: knob.id, value: v });
    window.now = () => state.blocks.find((b) => b.id === block.id).params.find((p) => p.id === knob.id).text;
  }, value);
  await turn(0.5);
  await turn(0.58);
  await page.until("it says it as the pedal does", () => window.now() === "5.8");
  const asked = await page.run(() => window.asked);
  assert.equal(asked.length, 1, "only once it rests");
  assert.match(asked[0], /,0\.58\]/);
  // Undo can go back to a step from before the answer.
  await turn(0.4);
  await page.run(() => {
    offline.turned = null;
    send({ type: "set_tempo", epoch: state.epoch, bpm: 99 });
  });
  await page.until("it knows that one too", () => window.now() === "5.8");
  await page.run(() => send({ type: "undo", epoch: state.epoch }));
  assert.equal(await page.run(() => window.now()), "5.8");
  // So can A/B, and a preset that was saved and left at once.
  await page.run(() => asWritten.clear());
  await turn(0.45);
  await page.run(() => {
    send({ type: "compare", epoch: state.epoch, saved: true });
    send({ type: "compare", epoch: state.epoch, saved: false });
  });
  await page.until("after going back", () => window.now() === "5.8");
  await page.run(() => asWritten.clear());
  await turn(0.35);
  const at = (await state()).preset;
  await page.run((index) => {
    send({ type: "save", epoch: state.epoch });
    send({ type: "select_preset", epoch: state.epoch, index: index + 1 });
    send({ type: "select_preset", epoch: state.epoch, index });
  }, at);
  await page.until("after coming back", () => window.now() === "5.8");
  assert.equal((await state()).edited, false, "that is no change");
  // Whoever goes on to the next preset meanwhile is left alone.
  await turn(0.6);
  await page.run(() => { offline.playing = structuredClone(offline.playing); });
  await turn(0.7);
  await page.run(() => $("leave-offline").click());
});

test("saving works when the changes cannot be listed", async () => {
  await page.before(() => {
    const ask = window.fetch;
    window.fetch = (path, options) => {
      if (path !== "/saved") return ask(path, options);
      return new Promise((resolve) => { window.answerSaved = resolve; });
    };
  });
  await enter();
  await page.tell({ edited: true });
  await page.tap("#open-save");
  assert.equal(await page.run(() => $("open-save").disabled && !$("save").open), true, "it looks first");
  await page.run(() => window.answerSaved(new Response(null, { status: 404 })));
  await lookedUp();
  assert.match(await page.text("#save-note"), /You can still save/);
  await page.tap("#cancel-save");

  // Nor does one have to wait forever.
  await page.tap("#open-save");
  await lookedUp();
  assert.match(await page.text("#save-note"), /You can still save/);
  await page.tap("#cancel-save");

  // What is different is nothing that the app knows.
  await page.tap("#open-save");
  await page.run(() => window.answerSaved(new Response(JSON.stringify({ ...state, elsewhere: [] }))));
  await lookedUp();
  assert.match(await page.text("#save-note"), /^No difference was found that can be shown here\./);
  await page.tap("#cancel-save");

  // Another preset was loaded meanwhile.
  await page.tap("#open-save");
  await page.tell({ epoch: 99 });
  await page.run(() => window.answerSaved(new Response(JSON.stringify(state))));
  await page.until("done looking", () => !$("open-save").disabled);
  assert.equal(await page.run(() => $("save").open), false);
});

test("a long list of changes leaves the buttons in sight", async () => {
  await page.before(() => {
    const ask = window.fetch;
    window.fetch = async (path, options) => {
      if (path !== "/saved") return ask(path, options);
      const saved = { ...structuredClone(state), elsewhere: [] };
      for (const param of saved.blocks.flatMap((block) => block.params)) {
        param.value = param.value === param.max ? param.min : param.max;
      }
      return new Response(JSON.stringify(saved));
    };
  });
  await enter();
  await page.tell({ edited: true });
  for (const [width, height] of [[320, 568], [393, 852], [1180, 820]]) {
    await page.size(width, height);
    await page.tap("#open-save");
    await lookedUp();
    assert.ok((await listed()).length > 3);
    const [dialog, save] = await page.run(() =>
      ["save", "confirm-save"].map((id) => $(id).getBoundingClientRect().toJSON()));
    assert.ok(dialog.top >= 0 && save.bottom <= height, `at ${width}`);
    assert.ok(await page.run(() => $("save").scrollWidth <= $("save").clientWidth), `at ${width}`);
    await page.tap("#cancel-save");
  }
});

test("changes are undone and redone", async () => {
  await enter();
  assert.equal(await page.shown("#undo"), false, "nothing has changed");
  await openCard(0);
  const value = () => page.run(() => state.blocks[0].params[0].value);
  const before = await value();
  await dragBy("#piece-0 .slider", 0.25);
  await page.until("offered", () => state.can_undo && !$("undo").disabled && $("redo").disabled);
  // The pedal hears of a few places on the way before the last one.
  await page.until("turned all the way", () => (
    state.blocks[0].params[0].value === Number(document.querySelector("#piece-0 .slider").ariaValueNow)
  ));
  await page.still();
  const turned = await value();
  assert.notEqual(turned, before);
  await page.tap(`${card(0)} .switch`);
  await page.until("off", () => !state.blocks[0].enabled);

  await page.tap("#undo");
  await page.until("on again", () => state.blocks[0].enabled && !$("undo").disabled);
  assert.equal(await value(), turned, "one change at a time");
  await page.tap("#undo");
  await page.until("all undone", () => !state.edited && $("undo").disabled && !$("redo").disabled);
  assert.equal(await value(), before);
  assert.equal(await page.shown("#open-save"), false, "there is nothing to save");
  await page.tap("#redo");
  await page.until("redone", () => state.edited && !$("open-save").hidden);
  assert.equal(await value(), turned);

  // Two taps in a row take one step, and a refusal lets go of the buttons.
  await page.intercept();
  await page.run(() => { $("undo").click(); $("undo").click(); });
  assert.deepEqual((await page.asked()).map((command) => command.type), ["undo"]);
  await page.run(() => show({ type: "error", message: "The pedal did not answer." }));
  assert.equal(await page.run(() => $("undo").disabled), false);
  await page.tell({ read_only: true });
  assert.equal(await page.shown("#undo"), false);
});

test("the saved version is compared with the changes", async () => {
  await enter();
  assert.equal(await page.shown("#compare"), false, "nothing has changed");
  await page.tap(`${card(0)} .switch`);
  await page.until("offered", () => !$("compare").hidden && $("compare").textContent === "A/BHear saved");
  await page.tap("#compare");
  await page.until("the saved one", () => state.comparing && state.blocks[0].enabled && !$("compare").disabled);
  assert.equal(await page.text("#compare"), "Back to your changes");
  assert.match(await page.run(() => $("edited").textContent), /Saved version/);
  for (const gone of ["#undo", "#redo", "#open-save"]) assert.equal(await page.shown(gone), false, gone);
  await page.tap(`${card(1)} .switch`);
  await page.until("explained", () => /Go back to your changes/.test($("message").textContent));
  await page.tap("#compare");
  await page.until("the changes", () => !state.comparing && !state.blocks[0].enabled);
  assert.match(await page.run(() => $("edited").textContent), /Edited/);
  await page.size(320, 568);
  assert.equal(await page.run(() => [...document.querySelectorAll("#afloat button")]
    .some((button) => button.scrollWidth > button.clientWidth)), false, "all of it fits");
});

test("what is asked for without a connection is not done, and says so", async () => {
  await enter();
  await page.tap(`${card(0)} .switch`);
  await page.until("there is something to save", () => state.edited);
  await page.tap("#open-save");
  await page.until("the question", () => $("save").open);
  await page.run(() => {
    window.old = socket;
    socket.onclose = null; // nobody has noticed yet
    socket.close();
    $("confirm-save").click();
  });
  assert.match(await page.text("#message"), /^There is no connection right now/);
  assert.equal(await page.run(() => saving), false);
  await page.run(() => { $("open-snapshot").click(); document.querySelector("#snapshot-copies button").click(); });
  assert.match(await page.text("#message"), /^There is no connection right now/);
  await page.run(() => { $("open-copy").click(); $("confirm-copy").click(); });
  assert.match(await page.text("#message"), /^There is no connection right now/);
  // What was typed is still there, below what is said about it.
  await page.run(() => {
    $("add-note").click();
    $("note-text").value = "Drop D";
    $("confirm-note").click();
  });
  assert.deepEqual(
    await page.run(() => [$("note").open, $("note-text").value, $("note").contains($("message"))]),
    [true, "Drop D", true],
  );
  await page.run(() => connect());
  await page.until("a fresh connection", () => socket !== window.old && socket.readyState === 1);
  assert.equal((await state()).edited, true);
  await page.tap("#confirm-note");
  await page.until("it is kept", () => $("open-note").textContent === "Drop D");
  // What goes wrong later is not about the note.
  await page.run(() => receive({ type: "error", message: "The disk is full." }));
  assert.equal(await page.run(() => $("note").open), false);
});

test("a question about lost edits closes when another preset is loaded or they are saved", async () => {
  await enter();
  for (const more of [{ preset: 1, epoch: 99, edited: true }, { edited: false }]) {
    await page.tell({ edited: true });
    await page.tap("#next");
    assert.equal(await page.run(() => $("discard").open), true);
    await page.tell(more);
    assert.equal(await page.run(() => $("discard").open), false);
  }
  await openCard(0);
  await page.tap("button[aria-label^='Remove MXR']");
  await page.tell({ preset: 1, epoch: 100 });
  assert.equal(await page.run(() => $("remove").open), false);
});

test("undo works again after the connection was lost on the way", async () => {
  await enter();
  await page.tap(`${card(0)} .switch`);
  await page.until("something to undo", () => !$("undo").disabled);
  await page.run(() => {
    socket.send = () => {}; // it never arrives
    $("undo").click();
  });
  assert.equal(await page.run(() => $("undo").disabled), true);
  await page.run(() => { window.old = socket; socket.close(); });
  await page.until("a fresh connection", () => socket !== window.old && isOnline);
  await page.until("ready again", () => !$("undo").disabled);
});

test("changes are undone offline too", async () => {
  await page.open(server.address);
  await page.until("ready", () => isOnline && !$("go-offline").disabled);
  await page.tap("#go-offline");
  const tempo = (await state()).tempo;
  await page.run(() => { for (const bpm of [90, 95]) edit({ type: "set_tempo", bpm }); });
  await page.tap(`${card(0)} .switch`);
  await page.tap("#undo");
  assert.deepEqual([(await state()).tempo, (await state()).blocks[0].enabled], [95, true]);
  await page.tap("#undo");
  assert.deepEqual([(await state()).tempo, (await state()).edited], [tempo, false]);
  await page.tap("#redo");
  assert.deepEqual([(await state()).tempo, (await state()).edited], [95, true]);
  await page.tap("#compare");
  assert.deepEqual([(await state()).tempo, (await state()).comparing], [tempo, true]);
  await page.run(() => edit({ type: "set_tempo", bpm: 80 }));
  await page.run(() => edit({ type: "save" }));
  assert.match(await page.text("#message"), /Go back to your changes/);
  assert.equal((await state()).tempo, tempo);
  await page.tap("#compare");
  assert.deepEqual([(await state()).tempo, (await state()).comparing], [95, false]);
  await page.run(() => send({ type: "select_preset", index: 1 }));
  assert.equal(await page.shown("#undo"), false, "it was another preset");
});

test("the button to save comes and goes without moving anything", async () => {
  await enter();
  const places = () => page.run(() => [...document.querySelectorAll("#live button, #live .slider")]
    .filter((n) => n.checkVisibility()).map((n) => Math.round(n.getBoundingClientRect().y)));
  for (const look of ["cards", "board"]) {
    await page.run((name) => { useLook(name); scrollTo(0, 0); }, look);
    await page.tell({ edited: false });
    const before = await places();
    await page.tell({ edited: true });
    await page.until("it has come up", () => $("open-save").getAnimations().every((a) => a.playState !== "running"));
    assert.deepEqual(await places(), before, look);
    const { save, tabs } = await page.run(() => ({
      save: $("open-save").getBoundingClientRect().toJSON(), tabs: $("bottom-bar").getBoundingClientRect().toJSON(),
    }));
    assert.ok(save.bottom <= tabs.top && save.top > tabs.top - 80, `right above the bar with ${look}`);
  }
  await page.tell({ read_only: true });
  assert.equal(await page.shown("#open-save"), false, "it cannot be saved from here");
});

test("renaming and deleting are red in every palette, and below the tempo", async () => {
  await enter();
  const found = await page.run(() => palettes.map(({ dataset }) => {
    usePalette(dataset.palette);
    return ["open-rename", "open-delete"].map((id) => getComputedStyle($(id)).backgroundColor);
  }).flat());
  assert.deepEqual([...new Set(found)], ["rgb(179, 38, 30)"]);
  for (const look of ["cards", "board"]) {
    for (const [width, height] of [[320, 568], [820, 1180], [1180, 820]]) {
      await page.size(width, height);
      const [tempo, rename, remove] = await page.run((name) => {
        useLook(name);
        return ["tempo", "open-rename", "open-delete"].map((id) => $(id).getBoundingClientRect().toJSON());
      }, look);
      assert.ok(rename.top >= tempo.bottom && rename.top === remove.top, `${look} at ${width}`);
    }
  }
});

/** Change something, and open the question for a new preset. */
async function askSaveAs() {
  await page.tap("#open-save");
  await lookedUp();
  await page.tap("#open-save-as");
  assert.equal(await page.run(() => $("save").open), false, "one question at a time");
  return page.run(() => [...$("save-as-slot").options].map((o) => Number(o.value)));
}

test("changes are saved as a new preset", async () => {
  await enter();
  const saved = (await state()).tempo;
  await page.run(() => { edit({ type: "select_snapshot", index: 1 }); edit({ type: "set_tempo", bpm: 91 }); });
  await page.until("changed", () => state.edited && state.snapshot === 1);
  const slots = await askSaveAs();
  assert.equal(await page.run((all) => all.every((i) => presets[i].unused), slots), true, "never one with a sound");
  assert.match(await page.text("#save-as-text"), /01A stays as it was last saved/);
  assert.equal(await page.run(() => $("save-as-name").value), "Glass Morning");
  await page.choose("#save-as-slot", String(slots[1]));
  const label = await page.run((i) => presets[i].label, slots[1]);
  assert.equal(await page.text("#confirm-save-as"), `Save to ${label}`);
  await page.tap("#cancel-save-as");
  assert.equal((await state()).preset, 0);

  // A name that is refused can be corrected.
  const [first] = await askSaveAs();
  await page.type("#save-as-name", "New Preset");
  await page.tap("#confirm-save-as");
  await page.until("refused", () => /Choose another name/.test($("message").textContent) && $("save-as").open);
  await page.type("#save-as-name", "Glass Evening");
  await page.tap("#confirm-save-as");
  await page.until("the new one", (to) => state.preset === to && !state.edited, first);
  const now = await state();
  assert.deepEqual([now.tempo, now.snapshot], [91, 1]);
  assert.equal(await page.text("#name"), "Glass Evening");
  assert.match(await page.text("#message"), /^Glass Evening is in \w+ now, and playing\.$/);
  await page.run(() => send({ type: "select_preset", index: 0 }));
  await page.until("the old one", () => state.preset === 0);
  assert.equal((await state()).tempo, saved);
});

test("a new preset is asked about only while there are changes, and room", async () => {
  await enter();
  await page.tell({ edited: true });
  await askSaveAs();
  await page.tell({ edited: true, epoch: 99, preset: 1 });
  assert.equal(await page.run(() => $("save-as").open), false, "another one is playing");

  // A slot can get a sound while the question is open, also when saving there went wrong late.
  const use = (slots) => page.run((used) => {
    const now = presets.map((p) => (used.includes(p.index) ? { ...p, name: `Song ${p.index}`, unused: false } : p));
    show({ type: "presets", presets: now });
  }, slots);
  const chosen = () => page.run(() => Number($("save-as-slot").value));
  const [first, second, third] = await askSaveAs();
  await use([first]);
  assert.notEqual(await chosen(), first);
  await page.choose("#save-as-slot", String(third));
  await use([second]);
  assert.equal(await chosen(), third);
  assert.equal(await page.text("#confirm-save-as"), `Save to ${await page.run((i) => presets[i].label, third)}`);
  await page.tap("#cancel-save-as");
  await use(await page.run(() => presets.map((p) => p.index)));
  assert.deepEqual(await askSaveAs(), []);
  assert.match(await page.text("#save-as-text"), /^Every slot has a preset/);
  assert.equal(await page.shown("#confirm-save-as") || await page.shown("#save-as-name"), false);
});

test("changes are saved as a new preset offline too", async () => {
  await page.open(server.address);
  await page.until("ready", () => isOnline && !$("go-offline").disabled);
  await page.tap("#go-offline");
  await page.run(() => { edit({ type: "select_snapshot", index: 1 }); edit({ type: "set_tempo", bpm: 91 }); });
  const [first] = await askSaveAs();
  await page.type("#save-as-name", "Glass Evening");
  await page.tap("#confirm-save-as");
  const now = await state();
  assert.deepEqual([now.preset, now.edited, now.tempo, now.snapshot], [first, false, 91, 1]);
  assert.match(await page.text("#message"), /^Glass Evening is in/);
  assert.equal(await page.text("#name"), "Glass Evening");
  assert.notEqual(await page.run(() => offline.stored[0].tempo), 91);
});

test("a save is never sent for another preset", async () => {
  await enter();
  await page.tell({ edited: true, simulated: false });
  await page.tap("#open-save");
  await lookedUp();
  assert.match(await page.text("#save-text"), /old version is copied to the server first/);
  await page.tell({ epoch: 99, preset: 1 });
  await page.still();
  assert.equal(await page.shown("#save"), false, "the question is withdrawn");
});

test("what somebody does on the pedal shows up", async () => {
  await enter();
  await page.tap("[data-panel=next_snapshot]");
  await page.until("snapshot", () => state.snapshot === 1);
  await page.tap("[data-panel=next_preset]");
  await page.until("preset", () => $("name").textContent === "Brick House");
});

/** Open the app with a server that says it is this version, and says another one when told to. */
const enterVersioned = async () => {
  await page.before(() => {
    const ask = window.fetch;
    window.fetch = (path, options) => (path === "/build"
      ? Promise.resolve(new Response(sessionStorage.getItem("version") ?? "older"))
      : ask(path, options));
  });
  await enter();
  await page.until("the version", () => $("build").textContent === "older");
};

/** Update the server: the connection is lost, and what comes back is newer. */
const update = () => page.run(() => {
  window.isOld = true;
  sessionStorage.setItem("version", "newer");
  // Afterwards, as the page may load itself again before it has answered.
  setTimeout(() => {
    socket.close();
    socket.onclose();
  });
});
const isReloaded = () => !window.isOld && document.readyState === "complete" && $("build").textContent === "newer";

test("the app loads itself again after an update, and is where it was", async () => {
  await enterVersioned();
  await page.size(393, 400);
  await visit("system");
  await page.run(() => scrollTo(0, 60));
  // What it does last is forgotten when it loads itself again, so refuse that once and look.
  const kept = await page.stay(() => {
    refresh();
    return takePlace();
  });
  assert.deepEqual([kept.page, kept.scrolled], ["system", 60]);
  await page.keepCoverage();
  await update();
  await page.until("loaded again", isReloaded);
  await page.until("back", () => started && pageNow() === "system");
  assert.equal(await page.text("#message"), "The app was updated.");
  assert.equal(await page.run(() => scrollY), 60);
  // The same version is no reason to do it again, and neither is no answer.
  await page.run(async () => {
    const ask = window.fetch;
    window.fetch = () => Promise.reject(new TypeError("no answer"));
    await checkBuild();
    window.fetch = () => Promise.resolve(new Response("trouble", { status: 500 }));
    await checkBuild();
    window.fetch = ask;
  });
  await page.run(() => { window.isOld = true; return checkBuild(); });
  assert.equal(await page.run(() => window.isOld), true);
});

test("an update waits until nobody is in the middle of something", async () => {
  await enterVersioned();
  await page.tap("#open-rename");
  await update();
  await page.until("it is known", () => refreshTimer);
  assert.equal(await page.run(() => isAtWork()), true);
  await page.keepCoverage();
  await page.run(() => document.querySelector("dialog[open]").close());
  await page.until("loaded again", isReloaded);
});

test("open cards are open again after an update", async () => {
  await enterVersioned();
  await openCard(0);
  await page.run(() => { useLook("stage"); isEditing = true; draw(); });
  await update();
  await page.until("loaded again", isReloaded);
  await page.until("back", () => started);
  assert.equal(await page.run(() => isEditing && open.has(state.blocks[0].id)), true);
});

test("after an update that took longer, the app waits for the pedal and then goes back", async () => {
  await enterVersioned();
  await visit("presets");
  await page.tell({ problem: "Plug the pedal in." });
  assert.equal(await page.shown("#start"), true);
  const kept = await page.stay(() => {
    refresh();
    return takePlace();
  });
  assert.equal(kept.page, "presets");
  // Private browsing can refuse to keep anything.
  const refused = await page.stay(() => {
    const { setItem } = Storage.prototype;
    Storage.prototype.setItem = () => { throw new Error("no"); };
    refresh();
    Storage.prototype.setItem = setItem;
    return takePlace();
  });
  assert.equal(refused, null);
  await page.keepCoverage();
  await update();
  await page.until("loaded again", isReloaded);
  await page.until("back", () => started && pageNow() === "presets");

  // Somebody who left it for longer begins at the start.
  await page.run(() => {
    place = { page: "gear", scrolled: 0, at: Date.now() - 2 * STILL_THERE };
    toStart();
    goBack();
  });
  assert.equal(await page.shown("#start"), true);
});

test("a mistake is explained for a while", async () => {
  await enter();
  await page.run(() => send({ type: "set_enabled", epoch: 0, block: 0, enabled: false }));
  await page.until("explained", () => !$("message").hidden);
  assert.match(await page.text("#message"), /was not applied/);
  assert.equal(await page.text(`${card(0)} .switch`), "On");
  await page.until("gone again", () => $("message").hidden);
});

test("viewing only offers no changes", async () => {
  await enter();
  await openCard(0);
  await page.intercept();
  // A knob made while changes were allowed is stopped too.
  await page.tell({ read_only: true });
  await dragBy("#piece-0 .slider", 0.25);
  await page.run(() => document.querySelector("#piece-0 .slider").focus());
  await page.key("ArrowRight");
  assert.deepEqual(await page.asked(), []);
  assert.equal(await page.shown("#viewing"), true);
  for (const gone of ["#previous", "#next", "#open-save", "#chain .add", ".remove"]) {
    assert.equal(await page.shown(gone), false, gone);
  }
  assert.equal(
    await page.run(
      () => [...document.querySelectorAll(".switch, #snapshots button, #chain button")].every((b) => b.disabled),
    ),
    true,
  );
  await page.tell({ read_only: true, epoch: 50 });
  assert.notEqual(await count("#piece-0 .slider.locked"), 0);
});

/* ---------- Backups page ---------- */

const NONE = { running: null, restoring: null, latest: null, problem: null, restored: null, version: 0,
  dropped: 0 };
const slot = (index, name) => ({ index, label: `01${"ABCD"[index]}`, name, file: name && `${name}.hxpreset` });
const STORED = {
  whole: [slot(0, "Glass Morning"), slot(1, "Old House"), slot(2, "Two Amps"), slot(3, null)],
  part: [slot(1, "Brick House"), slot(3, null)],
  full: [slot(0, "Glass Morning"), slot(1, "Old House")],
  undo: [],
};
const JUST_PRESETS = { full: false, settings: 0, responses: [], favorites: [] };
const LIST = [
  { id: "part", taken: 1766450000, replaced: true, presets: 1, slots: ["01B", "01D"], ...JUST_PRESETS },
  { id: "whole", taken: 1766440000, replaced: false, presets: 3, slots: Array(128).fill("x"), ...JUST_PRESETS },
];
const FULL_LIST = [
  {
    id: "undo",
    taken: 1766450000,
    replaced: true,
    full: false,
    presets: 0,
    slots: [],
    settings: 1,
    responses: [],
    favorites: [],
  },
  {
    id: "full",
    taken: 1766440000,
    replaced: false,
    full: true,
    presets: 2,
    slots: Array(128).fill("x"),
    settings: 151,
    responses: ["Room", "Hall"],
    favorites: ["Clean"],
  },
  {
    id: "part",
    taken: 1766430000,
    replaced: true,
    full: false,
    presets: 7,
    slots: Array(7).fill("x"),
    settings: 0,
    responses: ["Room"],
    favorites: [],
  },
];

/** The pretend pedal has no backups, so stand in for the server here. */
const enterWithBackups = async (more = {}) => {
  await page.before(() => {
    const ask = window.fetch;
    window.fetch = async (path, options) => {
      if (!String(path).startsWith("/backups")) return ask(path, options);
      if (window.answers === "none") throw new TypeError("no answer");
      const answer = path === "/backups" ? window.answers.list : window.answers.stored[path.split("/")[2]];
      return answer ? new Response(JSON.stringify(answer)) : new Response(null, { status: 404 });
    };
  });
  await enter();
  await page.run((list, stored) => { window.answers = { list, stored }; }, LIST, STORED);
  await page.intercept();
  await page.tell({ backups: NONE, ...more });
  await visit("backups");
  await page.until("the list", () => document.querySelector("#backup-list").children.length);
};

test("a pretend pedal has no backups", async () => {
  await enter();
  await visit("system");
  assert.equal(await page.text("#backup-summary"), "Backups need a real pedal.");
  await visit("backups");
  assert.equal(await page.text("#backup-status"), "Backups need a real pedal.");
  assert.equal(await page.shown("#back-up"), false);
});

test("it says when the server looked and found nothing new", async () => {
  await enterWithBackups();
  await page.tell({ backups: { ...NONE, latest: 1766460000, checked: 1766560000 } });
  assert.match(await page.text("#backup-status"), /^Last backed up .+\. Nothing was new .+\.$/);
  await page.tell({ backups: { ...NONE, latest: 1766660000, checked: 1766560000 } });
  assert.doesNotMatch(await page.text("#backup-status"), /Nothing was new/);
});

/** A pedal with these earlier versions of what is playing. `null` for a server that has no answer. */
const enterWithVersions = async (versions) => {
  await page.before(() => {
    const ask = window.fetch;
    window.fetch = async (path, options) => {
      if (!String(path).startsWith("/versions/")) return ask(path, options);
      if (path.split("/").length > 3) {
        const compared = window.compared?.[decodeURIComponent(path.split("/")[3])];
        return new Response(JSON.stringify(compared ?? null), { status: compared ? 200 : 404 });
      }
      window.askedFor = path;
      await window.wait;
      return new Response(JSON.stringify(window.versions), { status: window.versions ? 200 : 404 });
    };
  });
  await enter();
  await page.run((list) => { window.versions = list; }, versions);
  await page.intercept();
  await page.tell({ backups: NONE, simulated: false });
};
const VERSIONS = [
  { id: "01A Glass 2026-12-20 20.15.00.000.hxpreset", taken: 1766460000, name: "Glass Morning" },
  { id: "2026-12-01 full system", taken: 1765460000, name: "Glass Evening" },
];

test("an earlier version is put back after a question", async () => {
  await enterWithVersions(VERSIONS);
  await page.tap("#open-versions");
  assert.equal(await page.text("#versions-title"), "Earlier versions of 01A");
  await page.until("listed", () => $("version-list").children.length === 2);
  assert.equal(await page.run(() => window.askedFor), "/versions/0");
  const about = await page.text("#versions-text");
  assert.match(about, /just before that time.*not when you save on the pedal itself/);
  await page.tap("#version-list button:last-child");
  await page.until("asked", () => $("restore").open);
  assert.match(await page.text("#restore-title"), /^01A as it was before .*2025/);
  const text = await page.text("#restore-text");
  assert.match(await page.text("#hear-text"), /saves nothing/);
  assert.match(text, /^“Put back” saves “Glass Evening” in 01A, in place of “Glass Morning”\./);
  assert.equal(await page.text("#confirm-restore"), "Put back");
  await page.tap("#cancel-restore");
  assert.deepEqual(await page.asked(), []);

  await page.tell({ backups: NONE, simulated: false, edited: true });
  await page.tap("#version-list button:first-child");
  await page.until("asked", () => $("restore").open);
  assert.match(await page.text("#restore-text"),
    /unsaved changes .* will only be kept under Earlier versions of 01A\.$/);
  await page.tap("#confirm-restore");
  assert.deepEqual(await page.asked(), [
    { type: "restore", backup: VERSIONS[0].id, parts: ["presets"], index: 0, discard: true },
  ]);
  assert.equal(await page.run(() => $("versions").open), false);
  await page.tell({ backups: { ...NONE, restoring: 40 }, simulated: false });
  assert.match(await page.text("#message"), /^Writing to the pedal/);
  const restored = "1 preset was restored and checked.";
  await page.tell({ backups: { ...NONE, version: 1, restored }, simulated: false });
  assert.equal(await page.text("#message"), "1 preset was restored and checked.");
});

test("an earlier version is heard first", async () => {
  await enterWithVersions(VERSIONS);
  await page.tap("#open-versions");
  await page.until("listed", () => $("version-list").children.length === 2);
  await page.tap("#version-list button:last-child");
  await page.until("asked", () => $("restore").open);
  await page.tap("#hear-version");
  const { epoch } = await state();
  assert.deepEqual(await page.asked(), [{ type: "hear_version", epoch, backup: VERSIONS[1].id }]);
  assert.equal(await page.run(() => $("restore").open), false);
  assert.equal(await page.shown("#message"), false, "it does not play yet");

  // The list stays, to try the next one, and has what joined it.
  await page.run((list) => { window.versions = list; }, [{ ...VERSIONS[0], id: "mine", unsaved: true }, ...VERSIONS]);
  await page.tell({ backups: NONE, simulated: false, edited: true, version: VERSIONS[1].id });
  const said = /^This is 01A as it was before .* Save keeps it\. Undo goes back one step\.$/;
  assert.match(await page.text("#message"), said);
  await page.until("listed again", () => $("version-list").children.length === 3);
  const marked = () => page.run(() =>
    [...$("version-list").children].map((row) => row.innerText.includes("Playing now")));
  assert.deepEqual(await marked(), [false, false, true]);
  await page.tell({ backups: NONE, simulated: false, edited: true, version: null });
  assert.deepEqual(await marked(), [false, false, false]);

  // Only putting it back loses something, and the saved version has to be left first.
  await page.tap("#version-list button:last-child");
  await page.until("asked", () => $("restore").open);
  assert.doesNotMatch(await page.text("#hear-text"), /lost/);
  assert.match(await page.text("#restore-text"),
    /^“Put back” saves .* will only be kept under Earlier versions of 01A\.$/);
  await page.tap("#cancel-restore");
  await page.tell({ backups: NONE, simulated: false, comparing: true, version: null });
  await page.tap("#version-list button:last-child");
  await page.until("asked", () => $("restore").open);
  assert.equal(await page.run(() => $("hear-version").disabled), true);
  assert.match(await page.text("#hear-text"), /go back to your changes first/);
  await page.tap("#cancel-restore");

  // Something from a whole backup can only be restored.
  await page.run(() => confirmRestore("Restore 02A?", "", { index: 4, id: "x" }));
  assert.equal(await page.shown("#hear-version"), false);
  assert.equal(await page.text("#confirm-restore"), "Restore");
});

test("an earlier version that was never saved says so", async () => {
  await enterWithVersions([{ ...VERSIONS[0], unsaved: true }]);
  await page.tap("#open-versions");
  await page.until("listed", () => $("version-list").children.length === 1);
  assert.equal(await page.text("#version-list .what"), "Glass Morning · Never saved");
  assert.match(await page.text("#versions-text"), /One that was never saved is how it was at that time\./);
  await page.tap("#version-list button");
  await page.until("asked", () => $("restore").open);
  assert.match(await page.text("#restore-title"), /^01A as it was on /);
});

test("an earlier version says what putting it back would change", async () => {
  await enterWithVersions(VERSIONS);
  await page.run(([newer, older]) => {
    const now = { ...structuredClone(state), elsewhere: [] };
    const then = structuredClone(now);
    then.tempo = 99;
    then.blocks[0].enabled = !then.blocks[0].enabled;
    then.blocks.pop();
    window.compared = { [newer.id]: { now, then }, [older.id]: { now, then: now } };
  }, VERSIONS);
  await page.tap("#open-versions");
  await page.until("compared", () => [...document.querySelectorAll("#version-list .how")]
    .filter((how) => how.textContent).length === 2);
  const said = () => page.run(() => [...document.querySelectorAll("#version-list .how")].map((how) => how.textContent));
  const [first, second] = await said();
  assert.match(first, /^Tempo: 92 → 99; .+: (on|off); and 1 more$/);
  assert.equal(second, "Changes that cannot be shown here");

  // The question after a tap has all of them.
  await page.tap("#version-list button:first-child");
  await page.until("asked", () => $("restore").open);
  assert.equal(await count("#restore-changes li"), 3);
  assert.match(await page.text("#restore-changes"), /removed/);
  const fits = () => $("restore").scrollHeight <= $("restore").clientHeight;
  assert.equal(await page.run(fits), true, "the buttons are there");
  await page.tap("#cancel-restore");
  await page.tap("#version-list button:last-child");
  await page.until("asked", () => $("restore").open);
  assert.equal(await page.text("#restore-changes"), "Changes that cannot be shown here");
});

test("the earlier versions are listed again once another phone saves", async () => {
  await enterWithVersions(VERSIONS);
  const compare = (tempo) => page.run(([list, was]) => {
    const now = { ...structuredClone(state), elsewhere: [], tempo: was };
    window.compared = Object.fromEntries(list.map(({ id }) => [id, { now, then: { ...now, tempo: 99 } }]));
  }, [VERSIONS, tempo]);
  const first = (words) => page.until(words, (text) =>
    document.querySelector("#version-list .how")?.textContent === text, words);
  await compare(92);
  await page.tap("#open-versions");
  await first("Tempo: 92 → 99");
  await page.tell({ backups: NONE, simulated: false, edited: true });
  await compare(150);
  await page.tell({ backups: NONE, simulated: false, edited: false });
  await first("Tempo: 150 → 99");

  // So does a question that is open, and the keyboard stays where it was. Nobody had unsaved changes this time.
  const asked = (words) => page.until(words, (text) =>
    $("restore").open && $("restore-changes").textContent.includes(text), words);
  await page.run(() => document.querySelector("#version-list button:last-child").focus());
  await page.tap("#version-list button:last-child");
  await asked("150 → 99");
  await compare(77);
  await page.tell({ backups: { ...NONE, version: 1 }, simulated: false });
  await asked("77 → 99");
  await page.tap("#cancel-restore");
  await page.run(() => document.querySelector("#version-list button:last-child").focus());
  await compare(66);
  await page.tell({ backups: { ...NONE, version: 2 }, simulated: false });
  await first("Tempo: 66 → 99");
  assert.equal(await page.run(() => document.activeElement.dataset.version), VERSIONS[1].id);

  // A question that is turned down while it is looked up again does not come back.
  await page.tap("#version-list button:first-child");
  await asked("66 → 99");
  await compare(55);
  await page.tell({ backups: { ...NONE, version: 3 }, simulated: false });
  await page.tap("#cancel-restore");
  await first("Tempo: 55 → 99");
  assert.equal(await page.run(() => $("restore").open), false);

  // A tap that still waits for its answer counts for the new list.
  await page.run((id) => differences.set(id, new Promise(() => {})), VERSIONS[1].id);
  await page.run(() => document.querySelector("#version-list button:last-child").click());
  await compare(44);
  await page.tell({ backups: { ...NONE, version: 4 }, simulated: false });
  await asked("44 → 99");
  await page.tap("#cancel-restore");

  // One about a version that is gone is over.
  await page.tap("#version-list button:last-child");
  await asked("44 → 99");
  await page.run((list) => { window.versions = list; }, VERSIONS.slice(0, 1));
  await page.tell({ backups: { ...NONE, version: 5 }, simulated: false });
  await page.until("closed", () => !$("restore").open && $("version-list").children.length === 1);
});

test("only the versions on the screen are compared", async () => {
  const many = Array.from({ length: 40 }, (_, i) => ({ ...VERSIONS[1], id: `backup ${i}`, taken: 1765460000 - i }));
  await enterWithVersions(many);
  await page.run((versions) => {
    const now = { ...structuredClone(state), elsewhere: [] };
    window.compared = Object.fromEntries(versions.map(({ id }) => [id, { now, then: { ...now, tempo: 99 } }]));
  }, many);
  await page.tap("#open-versions");
  await page.until("compared", () => document.querySelector("#version-list .how")?.textContent === "Tempo: 92 → 99");
  assert.equal(await page.text("#version-list button:last-child .how"), "");

  // Whoever closes the list before the answer is there is not asked any more.
  await page.run(() => {
    window.compared = {};
    document.querySelector("#version-list button:last-child").click();
    $("versions").close();
  });
  await page.run(() => new Promise((resolve) => { setTimeout(resolve, 100); }));
  assert.equal(await page.shown("#restore"), false);
});

test("the question is about the version that was tapped last", async () => {
  await enterWithVersions(VERSIONS);
  await page.tap("#open-versions");
  await page.until("listed", () => document.querySelectorAll("#version-list button").length === 2);
  await page.run(async ([newer, older]) => {
    differences.clear();
    // The first one takes longer than the second.
    differences.set(newer.id, new Promise((resolve) => { window.first = () => resolve([["Tempo", "92 → 99"]]); }));
    differences.set(older.id, Promise.resolve([["Hall", "removed"]]));
    for (const row of [...$("version-list").children]) row.click();
  }, VERSIONS);
  await page.until("asked", () => $("restore").open);
  const asked = await page.text("#restore-text");
  assert.match(asked, /“Glass Evening” in 01A/);
  await page.run(() => window.first());
  await page.run(() => new Promise((resolve) => { setTimeout(resolve, 50); }));
  assert.equal(await page.text("#restore-text"), asked);
  assert.match(await page.text("#restore-changes"), /^Hall/);
});

test("a save that the connection was lost in says how it went", async () => {
  await enter();
  for (const [isEdited, index, words] of [
    [false, 0, /but everything is saved\.$/],
    [false, 1, /so look whether that preset was saved\.$/],
  ]) {
    await page.run(([edited, preset]) => {
      saving = true;
      forgetAnswers();
      show({ ...state, type: "state", edited, preset });
    }, [isEdited, index]);
    assert.match(await page.text("#message"), words);
    await page.run(() => show({ ...state, type: "state", edited: false, preset: 0 }));
  }
  // The server may still be saving when the phone is back.
  const lost = () => page.run(() => {
    say("");
    saving = true;
    forgetAnswers();
    for (let i = 0; i < 2; i += 1) show({ ...state, type: "state", edited: true });
    return $("message").textContent;
  });
  assert.equal(await lost(), "", "it does not know yet");
  await page.run(() => show({ ...state, type: "state", edited: false }));
  assert.match(await page.text("#message"), /but everything is saved\.$/);
  await lost();
  const isLost = () => /your changes are not saved\. Save again\.$/.test($("message").textContent);
  await page.until("it was not saved", isLost);
});

test("several tries are kept, played and compared", async () => {
  await enter();
  assert.equal(await page.shown("#tries"), false);
  await page.tap("#keep-first");
  await page.until("the first", () => !$("tries").hidden && state.trying === 1);
  assert.equal(await page.shown("#keep-first"), false);
  assert.equal(await page.run(() => $("keep-try").disabled), true, "it is one already");
  await page.run(() => edit({ type: "set_tempo", bpm: 99 }));
  await page.until("another sound", () => state.trying === null && state.tempo === 99);
  await page.tap("#keep-try");
  await page.until("the second", () => state.trying === 2);
  assert.deepEqual(await texts("#try-list button"), ["1", "2"]);

  // A tap plays the other one. Until it does, more taps do nothing.
  await page.run(() => {
    const [first] = $("try-list").children;
    first.click();
    first.click();
  });
  await page.until("the first again", () => state.trying === 1 && state.tempo === 92);
  assert.deepEqual(await texts("#try-list [aria-pressed=true]"), ["1"]);
  await page.tap("#undo");
  await page.until("back", () => state.trying === 2);

  await page.tap("#open-tries");
  await page.until("compared", () => $("tries-compared").textContent.includes("→"));
  const rows = () => texts("#tries-compared .what");
  assert.deepEqual(await rows(), ["Tempo: 99 → 92", "Playing now"]);
  // Other news from the pedal does not make the list anew, and opening it again does.
  await page.run(() => { $("tries-compared").firstElementChild.dataset.same = "yes"; });
  const isSame = () => page.run(() => Boolean(document.querySelector("#tries-compared [data-same]")));
  await page.tell({});
  assert.equal(await isSame(), true);
  await page.tap("#close-tries");
  assert.equal(await page.run(() => $("compare-tries").open), false);
  await page.tap("#open-tries");
  assert.equal(await isSame(), false);
  await page.tap("#tries-compared button");
  await page.until("the other way round", () => $("tries-compared").textContent.includes("Tempo: 92 → 99"));
  assert.deepEqual(await rows(), ["Playing now", "Tempo: 92 → 99"]);

  // There is nothing to compare after the last one is deleted.
  for (const left of [1, 0]) {
    await page.tap("#tries-compared [aria-label^=Delete]");
    await page.until("deleted", (count) => state.tries.length === count, left);
  }
  assert.deepEqual([await page.shown("#tries"), await page.run(() => $("compare-tries").open)], [false, false]);
});

test("a surprise is another amp, drive and reverb, and one undo takes it back", async () => {
  await enter();
  const names = () => page.run(() => wholeBlocks().sort((a, b) => a.position - b.position).map((b) => b.name));
  const kinds = () => page.run(() => ["amp", "drive", "reverb"]
    .map((kind) => state.blocks.find((b) => b.category === kind)?.name));
  for (const preset of [3, 0]) { // the first one plays already, so there would be nothing to wait for
    await page.run((index) => send({ type: "select_preset", index, discard: true }), preset);
    await page.until("there", (index) => state.preset === index, preset);
    const before = await names();
    const were = await kinds();
    await page.run(() => { $("message").textContent = ""; });
    await page.run(() => { $("surprise").click(); $("surprise").click(); }); // two quick taps are one
    await page.until("a surprise", () => /^Surprise: .+ Undo brings/.test($("message").textContent));
    const now = await kinds();
    now.forEach((name, i) => assert.ok(name && name !== were[i], `${name} instead of ${were[i]}`));
    await page.tap("#undo");
    await page.until("as before", (list) => JSON.stringify(list) === JSON.stringify(
      wholeBlocks().sort((a, b) => a.position - b.position).map((b) => b.name),
    ), before);
  }
});

test("a surprise fits what is there", async () => {
  await enter();
  await page.intercept();
  const amp = await page.run(() => structuredClone(state.blocks.find((b) => b.category === "amp")));
  const asked = async (blocks) => {
    await page.tell({ blocks, epoch: Math.floor(Math.random() * 1e9) });
    await page.run(() => { stepping = null; $("surprise").disabled = false; $("surprise").click(); });
    return (await page.asked()).at(-1).parts;
  };
  const cabOf = (parts) => page.run(({ model, cab }) => {
    const m = models.find(({ choices }) => choices.some((c) => c.model === model));
    return { kind: m.kind, hasCab: cab !== null, shelves: m.subtypes };
  }, parts.find((part) => part.isAmp ?? true));

  // Nothing there: an amp with its cab, a reverb and a drive, none of them in place of another.
  const all = await asked([]);
  assert.deepEqual(all.map(({ block, before }) => [block, before]), [[null, null], [null, null], [null, null]]);
  assert.deepEqual((await cabOf(all)).hasCab, true);

  // An amp without a cab stays without one, and the drive goes right before it.
  const front = { ...amp, id: 1, position: 1, category: "eq", name: "Front" };
  const [other, reverb, drive] = await asked([front, { ...amp, id: 2, position: 2 }]);
  assert.deepEqual([other.block, other.cab], [2, null]);
  assert.deepEqual([reverb.block, reverb.before, drive.block, drive.before], [null, null, null, 2]);

  // A bass amp makes way for another one.
  const bass = await page.run(() => models.find((m) => m.kind === "amp" && m.subtypes.includes("Bass")));
  const [another] = await asked([{ ...amp, id: 2, model: bass.id, name: bass.name }]);
  assert.ok((await cabOf([another])).shelves.includes("Bass"));

  // It makes do with what there is: no reverb, and an amp that is only to be had without its cab.
  await page.run(() => {
    models = models.filter((m) => m.kind !== "reverb").map((m) =>
      ({ ...m, choices: m.kind === "amp" ? m.choices.filter((choice) => choice.cab === null) : m.choices }));
  });
  const less = await asked([]);
  assert.deepEqual([less.length, less[0].cab], [2, null]);
});

test("dropped changes are kept, and it says so if they are not", async () => {
  await enter();
  await page.run(() => { socket.send = () => {}; });
  const tell = (dropped, more) => page.tell({ backups: { ...NONE, dropped }, simulated: false, ...more });
  const drop = async () => {
    await tell(0, { edited: true, preset: 0, epoch: 50 });
    await page.tap("#next");
    assert.match(await page.text("#discard-text"),
      /If you load 01B .+ without saving, they are kept under Earlier versions of 01A\.$/);
    await page.tap("#lose");
    assert.equal(await page.shown("#message"), false);
  };
  await drop();
  await tell(1, { edited: false, preset: 1, epoch: 51 });
  assert.equal(await page.shown("#message"), false);
  await drop();
  await tell(0, { edited: false, preset: 1, epoch: 51 });
  assert.match(await page.text("#message"), /^Your unsaved changes could not be kept\./);

  // Nothing was dropped if the pedal refused, so a save after that is no reason to say so.
  await page.run(() => { $("message").hidden = true; });
  await drop();
  await page.run(() => show({ type: "error", message: "The pedal is busy." }));
  await tell(0, { edited: false, preset: 0, epoch: 50 });
  assert.doesNotMatch(await page.text("#message"), /could not be kept/);
});

test("a slot without earlier versions says so", async () => {
  await enterWithVersions([]);
  await page.tap("#open-versions");
  await page.until("said", () => /^There are none yet/.test($("versions-text").textContent));
  await page.tap("#close-versions");
  await page.run(() => { window.versions = null; });
  await page.tap("#open-versions");
  await page.until("said", () => /could not be loaded/.test($("versions-text").textContent));

  // Another preset is playing before the answer comes.
  await page.tap("#close-versions");
  await page.run((list) => {
    window.versions = list;
    window.wait = new Promise((resolve) => { window.answer = resolve; });
  }, VERSIONS);
  await page.tap("#open-versions");
  await page.tell({ backups: NONE, simulated: false, preset: 1, epoch: 99 });
  assert.equal(await page.run(() => $("versions").open), false);
  await page.run(() => window.answer());
  await page.still();
  assert.equal(await count("#version-list button"), 0);

  await page.tell({ backups: NONE, simulated: false, read_only: true });
  assert.equal(await page.shown("#open-versions"), false, "nothing can be put back");
  await page.tell({ backups: null });
  assert.equal(await page.shown("#open-versions"), false, "the pretend pedal has none");
});

test("how many backups to keep is chosen, and asked about before any goes", async () => {
  await enterWithBackups();
  await page.run(() => {
    const ask = window.fetch;
    Object.assign(window, { most: null, going: 7, chosen: [], onS3: false, mayNot: false });
    window.fetch = async (path, options) => {
      if (window.isAway) throw new TypeError("no answer");
      if (path === window.lost) throw new TypeError("no answer");
      if (path === "/remote") return Response.json({ enabled: window.onS3, may_not_delete: window.mayNot });
      if (path.startsWith("/most-backups/")) {
        return Response.json({ going: window.going, until: window.going ? "2026-12-12T23:30:00" : null });
      }
      if (path !== "/most-backups") return ask(path, options);
      if (options?.method !== "POST") return Response.json({ most: window.most });
      if (window.refuses) return Response.json({ problem: "The disk is full." }, { status: 422 });
      window.most = JSON.parse(options.body).most;
      window.chosen.push(window.most);
      return new Response(null, { status: 204 });
    };
  });
  const choose = (value) => page.run((most) => {
    $("most-backups").value = most;
    $("most-backups").dispatchEvent(new Event("change"));
  }, value);
  const words = () => page.text("#fewer-backups-text");
  const shown = () => page.run(() => $("most-backups").value);
  const isOpen = (wanted) => page.until(`the question ${wanted}`, (w) => $("fewer-backups").open === w, wanted);
  const isKept = (wanted) => page.until(`kept ${wanted}`, (w) => $("most-backups").value === w, wanted);
  await page.until("how many are kept", () => $("keep-most").checkVisibility());
  assert.equal(await shown(), "");

  await choose("10");
  await isOpen(true);
  assert.equal(await page.text("#fewer-backups-title"), "Keep only 10 backups?");
  assert.match(await words(), /deletes 7 old backups from the server, up to Dec 12, 2026\. From then on/);
  assert.equal(await shown(), "", "not before the yes");
  await page.tap("#cancel-fewer");
  assert.deepEqual(await page.run(() => window.chosen), []);

  await page.run(() => { window.onS3 = true; window.going = 1; });
  await choose("10");
  await isOpen(true);
  assert.match(await words(), /an old backup from the server, up to .+\. On S3 only 10 /);
  assert.equal(await page.text("#confirm-fewer"), "Delete 1");
  await page.tap("#confirm-fewer");
  await isKept("10");
  // S3 can have more than there are here.
  await page.run(() => { window.going = 0; window.mayNot = true; });
  await choose("5");
  await isOpen(true);
  assert.match(await words(), /^Nothing is deleted from the server now\. On S3/);
  await page.tap("#confirm-fewer");
  await isKept("5");
  await page.until("what is missing", () => !$("keep-most-problem").hidden);
  assert.match(await page.text("#keep-most-problem"), /s3:DeleteObject/);

  // Nothing to lose, nothing to ask.
  await choose("20");
  await isKept("20");
  await choose("");
  await isKept("");
  await page.run(() => { window.onS3 = false; });
  await choose("50");
  await isKept("50");
  await choose("");
  await isKept("");
  assert.deepEqual(await page.run(() => window.chosen), [10, 5, 20, null, 50, null]);

  // Another phone chose something else meanwhile, so that more than was shown here is less than there are.
  await page.run(() => { window.most = 5; loadMost(); });
  await isKept("5");
  for (const [going, onS3] of [[30, false], [0, true]]) {
    await page.run((...news) => { [window.going, window.onS3] = news; window.most = null; }, going, onS3);
    await choose("20");
    await isOpen(true);
    await page.tap("#cancel-fewer");
  }
  assert.equal((await page.run(() => window.chosen)).length, 6, "nothing without a yes");
  await page.run(() => { window.going = 0; window.onS3 = false; loadMost(); });
  await isKept("");
  assert.equal(await page.run(() => $("fewer-backups").open), false);

  const answers = await page.run(() => window.chosen.length);
  for (const lost of ["/most-backups/5", "/remote"]) {
    await page.run((path) => { window.lost = path; $("message").textContent = ""; }, lost);
    await choose("5");
    await page.until("words", () => /did not answer/.test($("message").textContent));
  }
  assert.equal(await page.run(() => window.chosen.length), answers, "nothing goes if one answer is lost");
  await page.run(() => { window.lost = null; });
  await page.run(() => { window.refuses = true; });
  await choose("");
  await page.until("why", () => /The disk is full/.test(document.body.textContent));
  await page.run(() => { window.isAway = true; });
  await choose("");
  await page.still();
  assert.equal(await shown(), "");
  // Another number, chosen in some other way.
  await page.run(() => { window.isAway = false; window.most = 12; loadMost(); });
  await isKept("12");
});

test("how many earlier versions to keep is chosen, and nothing goes before somebody said so", async () => {
  await enterWithBackups();
  await page.run(() => {
    const ask = window.fetch;
    const count = { going: 42, presets: 3, until: "2026-12-30T23:30:00" };
    Object.assign(window, { kept: { most: 10, chosen: false }, count, chosen: [], onS3: false });
    window.fetch = async (path, options) => {
      if (path === window.lost) throw new TypeError("no answer");
      if (path === "/remote") return Response.json({ enabled: window.onS3 });
      if (path.startsWith("/most-versions/")) return Response.json(window.count);
      if (path === "/versions/0") return Response.json([]);
      if (path !== "/most-versions") return ask(path, options);
      if (options?.method !== "POST") return Response.json(window.kept);
      if (window.refuses) return Response.json({ problem: "The disk is full." }, { status: 422 });
      const { most } = JSON.parse(options.body);
      window.kept = { most, chosen: true };
      window.chosen.push(most);
      return new Response(null, { status: 204 });
    };
    loadMostVersions();
  });
  const choose = (value) => page.run((most) => {
    $("most-versions").value = most;
    $("most-versions").dispatchEvent(new Event("change"));
  }, value);
  const words = () => page.text("#fewer-backups-text");
  const isOpen = (wanted) => page.until(`the question ${wanted}`, (w) => $("fewer-backups").open === w, wanted);
  const isKept = (wanted) => page.until(`kept ${wanted}`, (w) => $("most-versions").value === w, wanted);
  await isKept("ask");
  const open = "#keep-versions .too-many-versions";
  assert.match(await page.text(open), /more than 10 earlier versions\. Nothing is deleted until you choose\./);
  await page.tap(`${open} button`);
  await isOpen(true);
  assert.equal(await page.text("#fewer-backups-title"), "Keep only 10 versions of each preset?");
  assert.match(await words(), /deletes 42 old versions of 3 presets .+ The newest .+ Dec 30, 2026\. The pre/);
  assert.equal(await page.text("#confirm-fewer"), "Delete 42");
  await page.tap("#cancel-fewer");
  assert.deepEqual(await page.run(() => window.chosen), []);
  await isKept("ask");
  await page.tap(`${open} button:last-child`);
  await isKept("");
  await page.until("no question", () => $("keep-versions").querySelector(".too-many-versions").hidden);

  await page.run(() => { window.onS3 = true; window.count = { ...window.count, going: 1, presets: 1 }; });
  await choose("5");
  await isOpen(true);
  assert.match(await words(), /^This deletes one old version .+ Dec 30, 2026\. .+ copied to S3 stays there\./);
  await isKept("");
  // More came while the question was open.
  await page.run(() => { window.count = { ...window.count, going: 9 }; });
  await page.tap("#confirm-fewer");
  await page.until("the new number", () => $("confirm-fewer").textContent === "Delete 9" && $("fewer-backups").open);
  assert.deepEqual(await page.run(() => window.chosen), [null]);
  await page.run(() => { window.lost = "/most-versions/5"; $("message").textContent = ""; });
  await page.tap("#confirm-fewer");
  await page.until("words", () => /did not answer/.test($("message").textContent));
  assert.deepEqual(await page.run(() => window.chosen), [null], "it cannot know how many there are now");
  await page.run(() => { window.lost = null; });
  await choose("5");
  await isOpen(true);
  await page.tap("#confirm-fewer");
  await isKept("5");
  // Nothing to lose, nothing to ask.
  await page.run(() => { window.count = { going: 0, presets: 0, until: null }; });
  await choose("20");
  await isKept("20");
  assert.deepEqual(await page.run(() => window.chosen), [null, 5, 20]);

  for (const lost of ["/most-versions/5", "/remote"]) {
    await page.run((path) => { window.lost = path; $("message").textContent = ""; }, lost);
    await choose("5");
    await page.until("words", () => /did not answer/.test($("message").textContent));
  }
  await page.run(() => { window.lost = null; window.refuses = true; });
  await choose("");
  await page.until("why", () => /The disk is full/.test(document.body.textContent));
  await page.run(() => { window.lost = "/most-versions"; $("message").textContent = ""; });
  await choose("");
  await page.until("words", () => /did not answer/.test($("message").textContent));
  // Another number, chosen in some other way.
  await page.run(() => { window.lost = null; window.kept = { most: 1, chosen: true }; loadMostVersions(); });
  await isKept("1");
  assert.equal(await page.run(() => $("most-versions").selectedOptions[0].text), "1 version");
  await page.run(() => { window.lost = null; window.kept = { most: 12, chosen: true }; loadMostVersions(); });
  await isKept("12");
  await page.run(() => { versionsOf = 0; $("versions").showModal(); listVersions(); });
  await page.until("how many are kept", () => /newest 12 of each/.test($("versions-text").textContent));
  await page.run(() => $("versions").close());
  // Whoever may only look cannot answer.
  await page.tell({ backups: NONE, simulated: false, read_only: true });
  await page.run(() => { window.kept = { most: 10, chosen: false }; loadMostVersions(); });
  await isKept("ask");
  assert.equal(await page.shown(open), false);
});

test("a backup is started and followed", async () => {
  await enterWithBackups();
  assert.equal(await page.text("#backup-status"), "Nothing has been backed up yet.");
  assert.equal(await page.shown("#backup-progress"), false);
  await page.tap("#back-up-presets");
  assert.deepEqual(await page.asked(), [{ type: "back_up" }]);
  await page.tap("#back-up-all");
  assert.deepEqual(await page.asked(), [{ type: "back_up", full: true }]);
  await page.tell({ backups: { ...NONE, running: 42 } });
  assert.match(await page.text("#backup-status"), /42%/);
  assert.equal(await page.run(() => $("backup-progress").value), 42);
  assert.equal(await page.run(() => $("back-up-presets").disabled && $("back-up-all").disabled), true);
  // A new one is listed as soon as it is there.
  await page.run(
    () => { window.answers.list = [
      {
        id: "new",
        taken: 1766460000,
        replaced: false,
        full: false,
        presets: 9,
        slots: [],
        settings: 0,
        responses: [],
        favorites: [],
      },
    ]; },
  );
  await page.tell({ backups: { ...NONE, latest: 1766460000, version: 1 } });
  await page.until("listed", () => document.querySelectorAll("#backup-list button").length === 1);
  assert.match(await page.text("#backup-status"), /^Last backed up .*2025/);
  await page.tell(
    { backups: { ...NONE, latest: 1766460000, version: 1, problem: "The backup was not finished. It was unplugged." } },
  );
  assert.match(await page.text("#backup-status"), /^The backup was not finished\. It was unplugged\. Last backed up /);
});

test("backups are listed and one preset is restored", async () => {
  await enterWithBackups();
  const list = await texts("#backup-list button");
  assert.match(list[0], /2025.*\s+Replaced or deleted: 01B, 01D$/);
  assert.match(list[1], /2025.*\s+All presets \(3\)$/);
  await page.tap("#backup-list button:nth-child(2)");
  await page.until("its presets", () => document.querySelectorAll(".stored").length);
  assert.deepEqual((await texts(".stored > div")).map((t) => t.split(/\n+/)), [
    ["01A", "Glass Morning"], ["01B", "Old House", "Now: Brick House"], ["01C", "Two Amps"],
  ]);
  assert.equal(
    await page.text("#backup-presets .empty"),
    "Not listed: 1 unused slot. Restoring everything includes them.",
  );
  await page.tap("[data-restore='1']");
  assert.equal(await page.text("#restore-title"), "Restore 01B?");
  assert.match(
    await page.text("#restore-text"),
    /puts \u201cOld House\u201d in 01B, in place of \u201cBrick House\u201d\. What is replaced is copied/,
  );
  assert.doesNotMatch(await page.text("#restore-text"), /unsaved/);
  await page.tap("#cancel-restore");
  assert.deepEqual(await page.asked(), []);
  // Another phone saves something else there while the question is open.
  const put = (name, unused = false) => page.run((...there) => {
    presets = presets.map((p) => (p.index === 1 ? { ...p, name: there[0], unused: there[1] } : p));
  }, name, unused);
  await page.tap("[data-restore='1']");
  await put("Mine");
  await page.tap("#confirm-restore");
  assert.match(await page.text("#message"), /^01B has “Mine” now\./);
  assert.deepEqual(await page.asked(), []);
  await put("Brick House");
  await page.tap("#backup-list button:nth-child(2)");
  await page.until("its presets again", () => $("backup").open && document.querySelectorAll(".stored").length);
  await page.tap("[data-restore='1']");
  await page.tap("#confirm-restore");
  assert.deepEqual(
    await page.asked(),
    [{ type: "restore", backup: "whole", parts: ["presets"], index: 1, discard: false }],
  );
  assert.equal(await page.shown("#backup"), false);
  await page.tell({ backups: { ...NONE, restoring: 60 } });
  assert.match(await page.text("#backup-status"), /^Writing to the pedal\u2026 60%\. Leave it alone/);
  assert.equal(await page.run(() => $("back-up-all").disabled), true);
  await page.tap("#backup-list button");
  await page.until("its presets", () => document.querySelectorAll(".stored").length === 2);
  assert.equal(await page.run(() => [...document.querySelectorAll("[data-restore]")].every((b) => b.disabled)), true);
  await page.tell({ backups: { ...NONE, restored: "1 preset was restored and checked." } });
  assert.match(await page.text("#backup-status"), /^1 preset was restored and checked\./);
  assert.equal(await page.run(() => $("restore-all").disabled), false);
});

test("restoring everything says what is lost", async () => {
  await enterWithBackups({ edited: true });
  await page.tap("#backup-list button:nth-child(2)");
  await page.tap("#restore-all");
  assert.equal(await page.text("#restore-title"), "Restore every preset?");
  assert.match(
    await page.text("#restore-text"),
    /puts 4 slots back .* emptied: 1 slot\. .* unsaved changes to the preset that is playing will only be kept/,
  );
  await page.tap("#confirm-restore");
  assert.deepEqual(
    await page.asked(),
    [{ type: "restore", backup: "whole", parts: ["presets"], index: null, discard: true }],
  );

  // Another phone loads something else and changes that while the question is open.
  await page.tap("#backup-list button:nth-child(2)");
  await page.tap("#restore-all");
  await page.tell({ epoch: 99, preset: 3 });
  await page.tap("#confirm-restore");
  assert.equal((await page.asked()).at(-1).discard, false, "the question did not say that");

  // Undoing one.
  await page.tap("#backup-list button");
  await page.until("its presets", () => document.querySelectorAll(".stored").length === 2);
  await page.tap("[data-restore='3']");
  assert.match(await page.text("#restore-text"), /^This empties 01D, which now has \u201cVelvet Room\u201d\./);
  await page.tap("#cancel-restore");
  await page.tap("#restore-all");
  assert.equal(await page.text("#restore-title"), "Put back 2 presets?");
  await page.tap("#cancel-restore");
  await page.run(() => { window.answers.stored.part.pop(); });
  await page.tap("#close-backup");
  await page.tap("#backup-list button");
  await page.until("just one", () => document.querySelectorAll(".stored").length === 1);
  assert.equal(await page.text("#restore-all"), "Restore all of it");
});

test("a copy of just the impulse responses is listed, and put back", async () => {
  await enterWithBackups();
  await page.run(() => {
    window.answers.list = [{
      id: "irs", taken: 1700000000, replaced: false, full: false, presets: 0, slots: [], settings: 0,
      responses: ["Mesa", "Orange"], favorites: [],
    }];
    window.answers.stored.irs = [];
  });
  await page.tell({ backups: { ...NONE, version: 5 } });
  await page.until("the new list", () => document.querySelectorAll("#backup-list button").length === 1);
  assert.deepEqual(await texts("#backup-list .what"), ["Impulse responses (2)"]);
  await page.tap("#backup-list button");
  await page.until("what is in it", () => !$("restore-all").hidden);
  await page.tap("#restore-all");
  await page.tap("#confirm-restore");
  assert.deepEqual((await page.asked()).at(-1).parts, ["responses"]);
});

test("a full backup can be restored whole or in parts", async () => {
  await enterWithBackups({ edited: true });
  await page.run((list) => { window.answers.list = list; }, FULL_LIST);
  await page.tell({ edited: true, backups: { ...NONE, version: 5 } });
  await page.until("the new list", () => document.querySelectorAll("#backup-list button").length === 3);
  const list = (await texts("#backup-list .what"));
  assert.deepEqual(list, [
    "Replaced or deleted: 1 global setting",
    "Full system: 2 presets, 151 global settings, 2 impulse responses, 1 favorite block",
    "Replaced or deleted: 7 slots, 1 impulse response",
  ]);
  const restore = async (what, title, words) => {
    await page.tap("#backup-list button:nth-child(2)");
    await page.until("its parts", () => document.querySelectorAll("#backup-parts .stored").length === 4);
    await page.tap(`[data-restore=${what}]`);
    assert.equal(await page.text("#restore-title"), title);
    assert.match(await page.text("#restore-text"), words);
    await page.tap("#confirm-restore");
    const [{ parts, index, discard, backup }] = await page.asked();
    assert.deepEqual({ index, backup }, { index: null, backup: "full" });
    return { parts, discard };
  };
  const safe = "What is replaced is copied to the server first, so you can put it back from here.";
  const settings = new RegExp(`as they were, .* footswitches do\\. ${safe}$`);
  assert.deepEqual(await restore("settings", "Restore 151 global settings?", settings),
    { parts: ["settings"], discard: false }, "no preset is touched, so no edit is lost");
  assert.deepEqual(
    await restore("responses", "Restore 2 impulse responses?", /Ones added since then stay/),
    { parts: ["responses"], discard: false },
  );
  assert.deepEqual(
    await restore("favorites", "Restore 1 favorite block?", /missing or changed/),
    { parts: ["favorites"], discard: false },
  );
  assert.deepEqual(
    await restore("presets", "Restore every preset?", /puts 2 slots back/),
    { parts: ["presets"], discard: true },
  );
  const all = /puts 2 slots back .* footswitches do\. .* unsaved changes/;
  assert.deepEqual(await restore("all", "Restore all of it?", all),
    { parts: ["presets", "settings", "responses", "favorites"], discard: true });
  await page.tap("#backup-list button:nth-child(2)");
  await page.until("its parts", () => document.querySelectorAll("#backup-parts .stored").length === 4);
  assert.match(await page.text("#backup-parts"), /Room, Hall/);
  await page.tap("#close-backup");

  // One with settings alone.
  await page.tap("#backup-list button");
  await page.until("its part", () => document.querySelectorAll("#backup-parts .stored").length === 1);
  await page.tap("#restore-all");
  await page.tap("#confirm-restore");
  assert.deepEqual((await page.asked())[0].parts, ["settings"]);
});

test("a backup as big as a real one can be read on every screen", async () => {
  await enterWithBackups();
  const big = {
    ...FULL_LIST[1], id: "big", presets: 128,
    responses: ["Mesa 4x12 Oversize", "Vox 2x12 Blue Bright", "Fender 1x12 Deluxe", "Marshall 4x12 Greenback"],
    favorites: ["My Favorite Lead", "Clean With Compression"],
  };
  const all = Array.from({ length: 128 }, (_, i) => ({
    index: i, label: `${i}`, name: `A Long Name ${i}`, file: "x", has_sound: true,
  }));
  await page.run((list, stored) => { window.answers = { list, stored: { big: stored } }; }, [big], all);
  await page.tell({ backups: { ...NONE, version: 9 } });
  await page.until("the big one", () => document.querySelectorAll("#backup-list button").length === 1);
  for (const read_only of [false, true]) {
    await page.tell({ backups: { ...NONE, version: 9 }, read_only });
    await page.tap("#backup-list button");
    await page.until("all of it", () => document.querySelectorAll("#backup .stored").length === 132);
    for (const [device, [width, height]] of Object.entries(SCREENS)) {
      await page.size(width, height);
      const wrong = await page.run(() => {
        const box = (node) => node.getBoundingClientRect();
        const below = (nodes) => nodes.every((node, i) => !i || box(node).top >= box(nodes[i - 1]).bottom - 1);
        const list = document.querySelector("#backup .list");
        const said = [];
        if (!below([...document.querySelectorAll("#backup .stored")])) said.push("text is on top of other text");
        if (!below([...$("backup").children].filter((node) => !node.hidden))) said.push(
          "one part is on top of another",
        );
        if (box(list).bottom > box($("backup")).bottom + 1) said.push("the list goes past the end");
        if (box(list).height < 150) said.push("there is no room for the list");
        list.scrollTo(0, list.scrollHeight);
        if (box([...document.querySelectorAll("#backup .stored")].at(-1)).bottom > box(list).bottom + 1) said.push(
          "the end cannot be reached",
        );
        list.scrollTo(0, 0);
        return said;
      });
      assert.deepEqual(wrong, [], `${device}, ${read_only ? "only looking" : "with buttons"}`);
    }
    await page.size(375, 812);
    await page.tap("#close-backup");
  }
});

test("an unused slot is listed only if it is used now", async () => {
  await enterWithBackups();
  await page.run(() => { window.answers.stored.whole = [
    { index: 1, label: "01B", name: "New Preset", file: "a", has_sound: true }, {
      index: 9,
      label: "03B",
      name: "New Preset",
      file: "b",
      has_sound: false,
    }, { index: 10, label: "03C", name: "New Preset", file: "c", has_sound: true }]; });
  await page.tap("#backup-list button:nth-child(2)");
  await page.until("its presets", () => document.querySelectorAll(".stored").length);
  assert.deepEqual(
    (await texts(".stored > div")).map((t) => t.split(/\n+/)),
    [["01B", "New Preset", "Now: Brick House"], ["03C", "New Preset"]],
  );
});

test("backups can be looked at when nothing may change", async () => {
  await enterWithBackups({ read_only: true });
  await page.tap("#backup-list button");
  await page.until("its presets", () => document.querySelectorAll(".stored").length === 2);
  assert.equal(await page.shown("[data-restore]"), false);
  assert.equal(await page.shown(".stored button"), false);
});

test("backups that cannot be loaded are explained", async () => {
  await enterWithBackups();
  await page.run(() => { window.answers.stored = {}; });
  await page.tap("#backup-list button");
  await page.until("explained", () => $("backup-presets").textContent === "It could not be loaded. Try again.");
  await page.tap("#close-backup");
  // A slow answer for one must not end up under another.
  const shown = await page.run(async () => {
    const ask = window.fetch;
    const answers = [];
    window.fetch = () => new Promise((done) => { answers.push(done); });
    const both = [
      openBackup({ id: "a", taken: 1, responses: [], favorites: [] }),
      ($("backup").close(), openBackup({ id: "b", taken: 2, responses: [], favorites: [] })),
    ];
    const one = (name) => new Response(JSON.stringify([{ index: 0, label: "01A", name, file: "x" }]));
    answers[1](one("second"));
    await both[1];
    answers[0](one("first"));
    await both[0];
    window.fetch = ask;
    return $("backup-presets").textContent;
  });
  assert.match(shown, /second/);
  await page.tap("#close-backup");
  await page.run(() => { window.answers = "none"; });
  await page.tap("#backup-list button");
  await page.until("explained", () => $("backup-presets").textContent === "It could not be loaded. Try again.");
  await page.tap("#close-backup");
  await visit("sound");
  await visit("backups");
  await page.until("explained", () => $("backup-list").textContent.startsWith("The list could not be loaded."));
});

/* ---------- Presets page ---------- */

test("presets are listed, found and loaded", async () => {
  await enter();
  await page.tap("#open-presets");
  await page.until("the page opens", () => $("menu-presets").ariaCurrent === "page");
  assert.deepEqual(await texts(".bank .title"), ["Glass Morning", "Brick House", "Two Amps", "Velvet Room"]);
  await page.type("#search", "01c");
  assert.deepEqual(await texts(".bank .title"), ["Two Amps"]);
  await page.type("#search", "new");
  assert.equal(await page.text("#no-match"), "Only New Presets match, and they are hidden.");
  await page.type("#search", "zzz");
  assert.equal(await page.text("#no-match"), "No presets match.");
  for (const typed of ["house brick", "BRICK", "1b hou"]) {
    await page.type("#search", typed);
    assert.deepEqual(await texts(".bank .title"), ["Brick House"], typed);
  }
  await page.type("#search", "velvet");
  await page.tap("[data-index='3']");
  await page.until("it is on the Live page", () => !$("sound").hidden);
  assert.equal(await page.text("#name"), "Velvet Room");
  assert.equal((await state()).preset, 3);
  await visit("presets");
  await page.tap("[data-index='3']");
  await page.until("the one playing goes there too", () => !$("sound").hidden);
});

test("loading from the list asks about unsaved changes", async () => {
  await enter();
  await page.tap(`${card(0)} .switch`);
  await page.until("edited", () => state.edited);
  await visit("presets");
  await page.tap("[data-index='2']");
  assert.equal(await page.shown("#discard"), true);
  await page.tap("#keep");
  assert.equal(await page.shown("#presets"), true, "nothing was chosen");
  await page.tap("[data-index='0']");
  await page.until("the one playing", () => !$("sound").hidden);
  assert.equal((await state()).edited, true, "looking at it keeps the edits");
  await visit("presets");
  await page.tap("[data-index='2']");
  await page.tap("#lose");
  await page.until("it is on the Live page", () => state.preset === 2 && !$("sound").hidden);
  assert.equal(await page.text("#name"), "Two Amps");
});

test("the Live page waits until the pedal has loaded the preset", async () => {
  await enter("#presets");
  await page.intercept();
  await page.tap("[data-index='1']");
  assert.deepEqual(await page.asked(), [{ type: "select_preset", index: 1 }]);
  await page.tell({ tempo: 99 });
  assert.equal(await page.shown("#presets"), true, "not before it is there");
  // It could not be loaded, so what somebody does on the pedal later is no answer.
  await page.run(() => show({ type: "error", message: "The pedal did not answer." }));
  await page.tell({ preset: 1 });
  assert.equal(await page.shown("#presets"), true);
  await page.tell({ preset: 0 });
  // Gone to another page meanwhile, and back.
  await page.tap("[data-index='1']");
  await visit("gear");
  await visit("presets");
  await page.tell({ preset: 1 });
  assert.equal(await page.shown("#presets"), true, "nobody is moved later on");
  await page.tap("[data-index='2']");
  await page.tell({ preset: 2 });
  await page.until("there", () => !$("sound").hidden);
});

test("New Presets are hidden until asked for", async () => {
  await enter("#presets");
  assert.equal(await page.text("#toggle-new"), "Show 124 New Presets");
  await page.tap("#toggle-new");
  assert.equal(await count("[data-index]"), 128);
  assert.equal(await count(".bank"), 32);
  await enter("#presets");
  assert.equal(await page.text("#toggle-new"), "Hide 124 New Presets", "remembered");
  await page.tap("#toggle-new");
  await visit("sound");
  await page.tap("#previous");
  await page.until("an unnamed one", () => state.preset === 127);
  await visit("presets");
  assert.equal((await texts(".bank .label")).at(-1), "32D", "the one playing always shows");
  await page.run(() => send({ type: "select_preset", index: 0 }));
  await page.until("and hides once left", () => document.querySelectorAll("[data-index]").length === 4);
});

test("starred presets have a view of their own", async () => {
  await enter("#presets");
  await page.tap("#show-favorites");
  assert.match(await page.text("#no-match"), /^No favorites yet/);
  await page.tap("#show-all");
  for (const index of [1, 3]) {
    await page.tap(`[data-star='${index}']`);
    await page.until("starred", (i) => document.querySelector(`[data-star='${i}']`).ariaPressed === "true", index);
  }
  assert.equal(await page.run(() => document.activeElement.dataset.star), "3", "the star keeps its place");
  assert.equal((await state()).preset, 0, "a star does not load anything");
  await page.tap("#show-favorites");
  assert.deepEqual(await texts(".bank .title"), ["Brick House", "Velvet Room"]);
  await page.type("#search", "two");
  assert.equal(await page.text("#no-match"), "No favorites match.");

  // Another phone has the same stars, and its own idea of what to show.
  const other = await browser.phone();
  await other.enter(server.address);
  await other.goTo("presets");
  await other.until("the presets", () => !document.querySelector("#presets").hidden);
  assert.equal(await other.run(() => document.querySelectorAll(".star[aria-pressed=true]").length), 2);
  assert.equal(await other.run(() => document.querySelectorAll("[data-index]").length), 4);
  await other.tap("[data-star='1']");
  await page.type("#search", "");
  await page.until("gone here too", () => document.querySelectorAll("[data-index]").length === 1);
  await other.close();
  await enter("#presets");
  assert.deepEqual(await texts(".bank .title"), ["Velvet Room"], "remembered");
});

test("a preset is deleted, once that is confirmed", async () => {
  await enter("#presets");
  await page.tap("#choose-deleted");
  assert.equal(await page.text("#choose-deleted"), "Done");
  assert.equal(await page.shown("#deleting"), true);
  assert.equal(await count("#preset-list .star"), 0);
  await page.tap("[data-index='1']");
  assert.equal(await page.text("#delete-title"), "Delete 01B Brick House?");
  await page.tap("#cancel-delete");
  assert.equal(await count("[data-index='1']"), 1);
  await page.tap("[data-index='1']");
  await page.tap("#confirm-delete");
  await page.until("deleted", () => presets[1].name === "New Preset");
  await page.until("off the list", () => !document.querySelector("[data-index='1']"));
  assert.equal((await state()).preset, 0, "tapping it did not load it");
  await page.tap("#toggle-new");
  assert.equal(await page.run(() => document.querySelector("[data-index='1']").disabled), true, "nothing to delete");

  // The one that is playing takes its unsaved changes along.
  await page.run(() => edit({ type: "set_tempo", bpm: 99 }));
  await page.until("edited", () => state.edited);
  await page.tap("[data-index='0']");
  assert.match(await page.text("#delete-text"), /unsaved changes to the .* will (be lost|only be kept under)/);
  await page.tap("#confirm-delete");
  await page.until("an empty one", () => !state.blocks.length && !state.edited && presets[0].name === "New Preset");
  await page.tap("#choose-deleted");
  assert.equal(await page.text("#choose-deleted"), "Delete…");
  assert.ok(await count("#preset-list .star"));

  // It is not still on when the page is opened again.
  await page.tap("#choose-deleted");
  await visit("sound");
  await visit("presets");
  assert.equal(await page.shown("#deleting"), false);
  await page.tell({ simulated: false });
  await page.tap("#choose-deleted");
  await page.tap("[data-index='2']");
  assert.match(await page.text("#delete-text"), /copy is kept on the server first/);
  await page.tap("#cancel-delete");
  await page.tell({ read_only: true });
  assert.equal(await page.shown("#choose-deleted"), false);
});

test("the preset that is playing is deleted from the Live page", async () => {
  await enter();
  await page.tap("#open-delete");
  assert.equal(await page.text("#delete-title"), "Delete 01A Glass Morning?");
  await page.tap("#cancel-delete");
  assert.equal(await page.text("#name"), "Glass Morning");
  // The question was about a preset that is no longer playing.
  await page.tap("#open-delete");
  await page.run(() => send({ type: "select_preset", index: 1 }));
  await page.until("closed", () => state.preset === 1 && !$("delete").open);
  await page.run(() => edit({ type: "set_tempo", bpm: 99 }));
  await page.until("edited", () => state.edited);
  await page.tap("#open-delete");
  assert.match(await page.text("#delete-text"), /unsaved changes to the .* will (be lost|only be kept under)/);
  await page.tap("#confirm-delete");
  await page.until("empty", () => $("name").textContent === "New Preset" && !state.blocks.length);
  assert.equal(await page.run(() => $("open-delete").disabled), true, "nothing to delete");
  assert.deepEqual(await page.run(() => presets.slice(0, 3).map((p) => p.name)),
    ["Glass Morning", "New Preset", "Two Amps"]);
  // From the list it can be about another one, whatever is loaded meanwhile.
  await visit("presets");
  await page.tap("#choose-deleted");
  await page.tap("[data-index='2']");
  await page.run(() => send({ type: "select_preset", index: 0 }));
  await page.until("another is playing", () => state.preset === 0);
  assert.equal(await page.shown("#delete"), true);
  await page.tap("#cancel-delete");
  await visit("sound");
  await page.tell({ read_only: true });
  assert.equal(await page.shown("#open-delete"), false);
});

test("a preset is copied to a slot that nobody uses", async () => {
  await enter();
  await page.intercept();
  await page.tell({ backups: NONE, simulated: false, edited: true });
  await page.tap("#open-copy");
  assert.equal(await page.text("#copy-title"), "Copy 01A Glass Morning?");
  assert.match(await page.text("#copy-text"), /unsaved changes do not go along/);
  const slots = await page.run(() => [...$("copy-slot").options].map((o) => presets[o.value].name));
  assert.deepEqual([...new Set(slots)], ["New Preset"], "never one with a sound");
  const first = await page.run(() => {
    const { value, selectedOptions } = $("copy-slot");
    return { index: Number(value), label: selectedOptions[0].text };
  });
  assert.equal(await page.text("#confirm-copy"), `Copy to ${first.label}`);
  await page.tap("#cancel-copy");
  assert.deepEqual(await page.asked(), []);

  await page.tap("#open-copy");
  await page.run(() => {
    $("copy-slot").selectedIndex = 1;
    $("copy-slot").dispatchEvent(new Event("change"));
  });
  assert.notEqual(await page.text("#confirm-copy"), `Copy to ${first.label}`);
  await page.tap("#confirm-copy");
  assert.deepEqual(await page.asked(), [
    { type: "copy_preset", from: 0, to: first.index + 1, name: "Glass Morning" },
  ]);
  const restored = "Glass Morning is in 32D now too.";
  await page.tell({ backups: { ...NONE, version: 1, restored }, simulated: false });
  assert.equal(await page.text("#message"), restored);

  // Refused, so what is said about backups later is not about this.
  await page.tap("#open-copy");
  await page.tap("#confirm-copy");
  await page.run(() => show({ type: "error", message: "There is a sound in 32D." }));
  await page.tell({ backups: { ...NONE, version: 2 }, simulated: false });
  assert.equal(await page.text("#message"), "There is a sound in 32D.");
  // The server has looked inside by now.
  await page.run((i) => show({
    type: "presets", presets: presets.map((p) => (p.index === i ? { ...p, unused: false } : p)),
  }), first.index);
  await page.tap("#open-copy");
  const others = await page.run(() => [...$("copy-slot").options].map((o) => Number(o.value)));
  assert.equal(others.includes(first.index), false, "not offered again");
  assert.equal(others.length, slots.length - 1);

  await page.tap("#confirm-copy");
  await page.tell({ backups: { ...NONE, version: 0 }, simulated: false });
  assert.match(await page.text("#message"), /^The server was restarted/);

  await page.tap("#open-copy");
  await page.tell({ backups: NONE, simulated: false, preset: 1, epoch: 99 });
  assert.equal(await page.run(() => $("copy").open), false, "another one is playing");
});

test("a preset cannot be copied if every slot is in use", async () => {
  await enter();
  await page.run(() => {
    show({ type: "presets", presets: presets.map((p) => ({ ...p, name: `Song ${p.index}`, unused: false })) });
  });
  await page.tap("#open-copy");
  assert.match(await page.text("#copy-text"), /^Every slot has a preset/);
  assert.equal(await page.shown("#confirm-copy"), false);
  assert.equal(await page.shown("#copy-slot"), false);
});

test("a preset can be copied offline", async () => {
  await page.open(server.address);
  await page.tap("#go-offline");
  await page.tap("#open-copy");
  const to = await page.run(() => Number($("copy-slot").value));
  const name = await page.text("#name");
  await page.tap("#confirm-copy");
  assert.equal(await page.run((index) => presets[index].name, to), name);
  assert.match(await page.text("#message"), /now too\.$/);
  assert.equal(await page.run(() => $("message").classList.contains("good")), true);

  // Somebody built a sound and never gave it a name.
  await page.tell({ edited: false });
  await page.run((i) => show({
    type: "presets",
    presets: presets.map((p) => (p.index === i ? { ...p, name: "New Preset", unused: false } : p)),
  }), to);
  await page.tap("#open-copy");
  const offered = await page.run(() => [...$("copy-slot").options].map((o) => Number(o.value)));
  assert.ok(offered.length && !offered.includes(to), "it is not offered");
  await page.tap("#cancel-copy");
  await visit("presets");
  assert.equal(await page.shown(`[data-index='${to}']`), true, "it is listed");
  await page.tap("#choose-deleted");
  assert.equal(await page.run((i) => document.querySelector(`[data-index='${i}']`).disabled, to), false);
});

test("the striped palettes come first, and Ember is there until one is chosen", async () => {
  await enter();
  const names = await page.run(() => palettes.slice(0, 4).map((b) => b.dataset.palette));
  assert.deepEqual(names, ["striped", "striped-yellow", "striped-white", "ember"]);
  assert.equal(await page.run(() => document.documentElement.dataset.palette), "ember");
});

test("a preset can be deleted offline", async () => {
  await page.open(server.address);
  await page.tap("#go-offline");
  await visit("presets");
  await page.tap("#choose-deleted");
  for (const index of [1, 0]) {
    await page.tap(`[data-index='${index}']`);
    await page.tap("#confirm-delete");
    assert.equal(await page.run((i) => presets[i].name, index), "New Preset");
  }
  assert.equal((await state()).blocks.length, 0);
});

/** The first names in the list, as the app knows them. */
const firstNames = () => page.run(() => presets.slice(0, 5).map((p) => p.name));
/** Where a preset in the list is. */
const slotAt = (index) => page.run((i) => {
  const box = document.querySelector(`[data-index='${i}']`).getBoundingClientRect();
  return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
}, index);
/** Hold a finger on a preset, and take it to the place of another. */
const carryPreset = async (from, to) => {
  const at = await slotAt(from);
  await page.touch("touchStart", at);
  await page.until("it lifts", () => document.querySelector(".bank.ghost"));
  await slide(at, await slotAt(to));
};

test("a preset is dragged to another slot", async () => {
  await page.ask("Emulation.setTouchEmulationEnabled", { enabled: true });
  await enter("#presets");
  await page.tap("[data-star='1']");
  await page.until("starred", () => favorites.has(1));
  await carryPreset(1, 3);
  assert.equal(await page.run(() => document.querySelector(".target [data-index]").dataset.index), "3");
  await drop();
  assert.equal(await page.shown("#move"), true);
  assert.equal(await count(".ghost, .lifted, .target, .carrying"), 0);
  assert.equal(await page.text("#move-title"), "Move 01B Brick House to 01D?");
  const words = await page.text("#move-text");
  assert.match(words, /everything from 01C to 01D goes up one slot.*“Velvet Room” moves, to 01B/);
  await page.tap("#cancel-move-preset");
  assert.deepEqual((await firstNames()).slice(0, 4), ["Glass Morning", "Brick House", "Two Amps", "Velvet Room"]);
  await carryPreset(1, 3);
  await drop();
  await page.tap("#confirm-move");
  await page.until("moved", () => presets[3].name === "Brick House");
  assert.deepEqual((await firstNames()).slice(0, 4), ["Glass Morning", "Two Amps", "Velvet Room", "Brick House"]);
  await page.until("its star went along", () => favorites.has(3) && !favorites.has(1));
  assert.equal((await state()).preset, 0, "letting go is not a tap");

  // The one that is playing takes its unsaved changes along, unless it is called off.
  await page.run(() => edit({ type: "set_tempo", bpm: 99 }));
  await page.until("edited", () => state.edited);
  await carryPreset(1, 0);
  await drop();
  assert.match(await page.text("#move-text"), /^It changes places with “Glass Morning”.*changes.*will be lost/);
  assert.equal(await page.shown("#confirm-swap"), false);
  await page.tap("#confirm-move");
  await page.until("it plays where it is now", () => state.preset === 1 && !state.edited);
  await page.run(() => edit({ type: "set_tempo", bpm: 98 }));
  await page.until("edited", () => state.edited);
  await carryPreset(0, 2);
  await drop();
  assert.match(await page.text("#move-text"), /If you make room: Your unsaved changes .* will be lost/);
  await page.tap("#confirm-swap");
  await page.until("swapped", () => presets[0].name === "Velvet Room" && presets[2].name === "Two Amps");
  assert.equal((await state()).edited, true, "this one was not in the way");
});

test("a preset is only carried while the list stays as it is", async () => {
  await page.ask("Emulation.setTouchEmulationEnabled", { enabled: true });
  await enter("#presets");
  await page.intercept();
  await page.tap("#toggle-new");
  await page.run(() => scrollTo(0, 0));
  const at = await slotAt(1);
  await page.touch("touchStart", at);
  await page.until("it lifts", () => document.querySelector(".ghost"));
  await slide(at, { x: at.x, y: await page.run(() => $("bottom-bar").getBoundingClientRect().top - 5) });
  await page.until("the list goes by", () => scrollY > 300);
  await page.run(() => show({ type: "favorites", presets: [2] }));
  assert.equal(await count(".ghost, .target, .carrying"), 0, "somebody changed the list");
  await drop();
  assert.equal(await page.shown("#move"), false);
  // Nor while choosing one to delete.
  await page.run(() => scrollTo(0, 0));
  await page.tap("#choose-deleted");
  await page.touch("touchStart", await slotAt(1));
  await sleep(400);
  assert.equal(await count(".ghost"), 0);
  await drop();
  assert.deepEqual(await page.asked(), []);
});

test("a preset is moved by tapping", async () => {
  await enter("#presets");
  await page.tap("#choose-moved");
  assert.equal(await count("[data-index]"), 128, "empty slots are places too");
  assert.equal(await page.text("#moving-preset"), "Tap the preset to move.");
  await page.tap("[data-index='2']");
  assert.match(await page.text("#moving-preset"), /^Tap the slot for Two Amps/);
  assert.equal(await page.run(() => document.activeElement.dataset.index), "2", "the focus stays");
  await page.tap("[data-index='2']");
  assert.equal(await page.text("#moving-preset"), "Tap the preset to move.");
  await page.tap("[data-index='2']");
  await page.tap("[data-index='4']");
  assert.equal(await page.text("#move-title"), "Move 01C Two Amps to 02A?");
  await page.tap("#confirm-swap");
  await page.until("moved", () => presets[4].name === "Two Amps" && presets[2].name === "New Preset");
  assert.equal(await page.text("#moving-preset"), "Tap the preset to move.");
  await page.tap("[data-index='4']");
  await page.tap("[data-index='0']");
  assert.match(await page.text("#move-text"), /everything from 01A to 01D goes down one slot/);
  await page.tap("#confirm-move");
  await page.until("what is playing made room", () => state.preset === 1);
  assert.deepEqual(await firstNames(), ["Two Amps", "Glass Morning", "Brick House", "New Preset", "Velvet Room"]);
  await page.tap("#choose-deleted");
  assert.equal(await page.shown("#moving-preset"), false, "one or the other");
  await page.tap("#choose-moved");
  assert.equal(await page.shown("#deleting"), false);
  await page.tap("#choose-moved");
  assert.equal(await count("[data-index]"), 4);
});

test("moving on a real pedal says how far it is", async () => {
  await enter("#presets");
  await page.intercept();
  const backups = { running: null, restoring: null, latest: null, problem: null, restored: "Old news.", version: 4 };
  await page.tell({ simulated: false, backups });
  assert.equal(await page.shown("#move-status"), false);
  await page.tap("#choose-moved");
  await page.tap("[data-index='1']");
  await page.tap("[data-index='3']");
  assert.match(await page.text("#move-text"), /copied to the server first/);
  // Another phone turns a knob while the question is open. It did not say that this is lost.
  await page.tap("#cancel-move-preset");
  await page.tell({ simulated: false, backups, edited: false, preset: 2 });
  await page.tap("[data-index='3']");
  assert.doesNotMatch(await page.text("#move-text"), /unsaved/);
  await page.tell({ simulated: false, backups, edited: true, preset: 2 });
  await page.tap("#confirm-move");
  assert.deepEqual(await page.asked(), [
    { type: "move_preset", from: 1, to: 3, swap: false, name: "Brick House", discard: false },
  ]);
  assert.equal(await page.shown("#move-status"), false, "not what an earlier one said");
  // The slot it goes to has something else by the time of the answer.
  await page.tap("[data-index='1']");
  await page.tap("[data-index='3']");
  await page.run(() => { presets = presets.map((p) => (p.index === 3 ? { ...p, name: "Theirs" } : p)); });
  await page.tap("#confirm-swap");
  assert.match(await page.text("#message"), /^01D has “Theirs” now\. Look again/);
  assert.deepEqual(await page.asked(), []);
  await page.tell({ backups: { ...backups, restoring: 40 } });
  assert.equal(await page.text("#move-status"), "Writing to the pedal… 40%. Leave it alone until this is done.");
  await page.tell({ backups: { ...backups, version: 5, restored: "Brick House is in 01D now." } });
  assert.equal(await page.text("#move-status"), "Brick House is in 01D now.");
  await visit("sound");
  await visit("presets");
  assert.equal(await page.shown("#move-status"), false);
  await page.tell({ read_only: true });
  assert.equal(await page.shown("#choose-moved"), false);
});

test("a preset can be moved offline", async () => {
  await page.open(server.address);
  await page.tap("#go-offline");
  await visit("presets");
  const [first, second, third] = await firstNames();
  await page.tap("[data-star='0']");
  await page.tap("#choose-moved");
  await page.tap("[data-index='0']");
  await page.tap("[data-index='2']");
  await page.tap("#confirm-move");
  assert.deepEqual((await firstNames()).slice(0, 3), [second, third, first]);
  assert.equal((await state()).preset, 2, "still playing");
  assert.equal(await page.run(() => favorites.has(2)), true);
});

/* ---------- Gear page ---------- */

/** What the tiles say, also those out of sight, which are not drawn. */
const tiles = () => page.run(() => [...document.querySelectorAll(".gear > button")].map(
  (tile) => [...tile.querySelectorAll("div")].map((line) => line.textContent).filter(Boolean).join(" | "),
));

test("all gear is listed, in order, and can be found", async () => {
  await enter();
  await visit("gear");
  const wrong = await page.run(() => [...document.querySelectorAll("#gear-list section")].flatMap((section) => {
    const names = [...section.querySelectorAll(".gear > button > div:not(.helix, .tag)")].map((n) => n.textContent);
    const inOrder = names.toSorted((a, b) => a.localeCompare(b, undefined, { numeric: true }));
    return names.length && names.join() === inOrder.join() ? [] : [section.querySelector("h3").textContent];
  }));
  assert.deepEqual(wrong, []);
  assert.equal(await count(".gear > button"), await page.run(() => models.length));
  await page.type("#gear-search", "klon");
  assert.deepEqual(await tiles(), ["Klon Centaur | Helix: Minotaur"]);
  // However somebody types it.
  for (const [typed, wanted] of [["ac30", /AC-30/], ["ts-808", /TS808/], ["rams head", /Ram.s Head/],
    ["ram’s head", /Ram.s Head/], ["centaur klon", /Klon/]]) {
    await page.type("#gear-search", typed);
    const found = await tiles();
    assert.ok(found.length && found.every((said) => wanted.test(said)), `${typed}: ${found}`);
  }
  await page.type("#gear-search", "");
  await page.choose("#gear-type", "Preamp");
  assert.equal(await count("#gear-list h3"), 1);
  assert.ok((await tiles()).every((said) => said.endsWith(" | Preamp, no cab")));
  await page.type("#gear-search", "klon");
  assert.equal(await page.text("#gear-list"), "Nothing matches.");
});

test("gear shows who plays it and a video, if its notes have them", async () => {
  await enter("#gear");
  await page.run(() => {
    const ask = window.fetch;
    window.fetch = async (path, options) => {
      const answer = await ask(path, options);
      if (!path.startsWith("/models/")) return answer;
      const details = await answer.json();
      const about = { about: "Loud.", users: ["Somebody", "Somebody else"], videos: ["abcdefghijk"] };
      return Response.json({ ...details, about });
    };
  });
  await page.type("#gear-search", "whowatt");
  await page.tap(".gear > button");
  await page.until("the link", () => document.querySelector(".story a"));
  assert.match(await page.text(".story"), /^Loud\..*Notable users: Somebody, Somebody else/s);
  const link = await page.run(() => {
    const { href, rel, target } = document.querySelector(".story a");
    return { href, rel, target };
  });
  assert.deepEqual(link, { href: "https://www.youtube.com/watch?v=abcdefghijk", rel: "noreferrer", target: "_blank" });
});

test("gear shows its options, each described", async () => {
  await enter("#gear");
  await page.type("#gear-search", "whowatt");
  await page.choose("#gear-type", "Amp");
  await page.tap(".gear > button");
  await page.until("they arrive", () => document.querySelectorAll(".option").length);
  assert.match(await page.text("#details-title"), /^Hiwatt/);
  const options = await page.run(() => [...document.querySelectorAll(".option")].map((o) => ({
    name: o.querySelector("span").textContent,
    starts: o.querySelector("output").textContent,
    note: o.querySelector(".note")?.textContent,
    range: o.lastChild.textContent,
  })));
  assert.equal(options.length, 12);
  assert.equal(options[0].name, "Drive");
  assert.equal(options[0].range, "0.0 to 10.0");
  assert.ok(options.every((o) => o.starts && o.note));
  assert.match(await page.text(".story"), /chiming/);
  assert.doesNotMatch(await page.text(".story"), /Notable users|video/);
  await page.tap("#close-details");
  assert.equal(await page.shown("#details"), false);
});

test("every microphone has a picture, always the same one with Line 6's names", async () => {
  await enter("#gear");
  await page.choose("#gear-type", "Microphone");
  const pictures = await page.run(() => [...document.querySelectorAll(".gear > button")]
    .map((tile) => tile.querySelector(".picture")?.getAttribute("src")));
  assert.ok(pictures.every(Boolean), JSON.stringify(pictures));
  assert.ok(pictures.every((src) => src.startsWith("/pictures/")));
  await page.tap("#names-line6"); // who drew no microphones
  assert.ok(await count('.gear img[src="/microphone.svg"]'));
  assert.equal(await count('.gear img:not([src="/microphone.svg"])'), 0);
  await page.tap("#names-real");
});

test("microphones are listed by the cabs that have them", async () => {
  await enter("#gear");
  await page.choose("#gear-type", "Microphone");
  assert.equal(await count(".gear > button"), 23);
  await page.choose("#gear-subtype", "Legacy cabs");
  assert.equal(await count(".gear > button"), 16);
  assert.ok(await count('.gear img[src$="shure-sm57.jpg"]'), "photos of those that have one");
  await page.type("#gear-search", "sm57");
  await page.tap(".gear > button");
  await page.until("the text", () => document.querySelector(".story .note"));
  assert.equal(await page.text("#details-title"), "Shure SM57");
  assert.match(await page.text("#details-body"), /Helix: 57 Dynamic.*choose it under Mic\./s);
  assert.equal(await count("#details-body .option"), 0);
  await page.tap("#close-details");
  // Line 6 has no drawing of one, so all get the same.
  await page.tap("#names-line6");
  await page.until("the other name", () => document.querySelector(".gear > button").textContent === "57 Dynamic");
  await page.type("#gear-search", "");
  assert.equal(await count(".gear > button"), 16);
  assert.equal(await count('.gear img[src="/microphone.svg"]'), 16);
  await page.tap(".gear > button");
  await page.until("another one", () => /Dynamic|Cond|Ribbon/.test($("details-title").textContent));
  await page.tap("#close-details");
  await page.tap("#names-real");
});

test("gear says which presets have it, and leads to them", async () => {
  await enter();
  const [name, there] = await page.run(() => {
    const block = state.blocks[0];
    return [models.findIndex((m) => m.name === block.name && m.kind === block.category), state.preset];
  });
  const openIt = async () => {
    await visit("gear");
    await page.run((at) => { showDetails(models[at]); }, name);
    await page.until("the presets", () => document.querySelector(".used button"));
  };
  await openIt();
  const first = await page.text(".used button");
  assert.match(first, /^01A Glass Morning$/);
  await page.tap(".used button");
  assert.equal(await page.run(() => pageNow()), "sound");
  assert.equal(await page.run(() => $("details").open), false);

  // From another preset, it is loaded first.
  await page.run(() => send({ type: "select_preset", index: 1, discard: true }));
  await page.until("another", () => state.preset === 1);
  await openIt();
  await page.tap(".used button");
  await page.until("back", (index) => state.preset === index && pageNow() === "sound", there);

  // It keeps looking until every slot is known, and says what went wrong.
  await page.run(() => {
    const ask = window.fetch;
    window.fetch = async (path, options) => {
      if (!String(path).endsWith("/presets")) return ask(path, options);
      if (window.found === null) throw new TypeError("no answer");
      return new Response(JSON.stringify(window.found));
    };
    window.found = { slots: [], unknown: 3 };
    showDetails(models[0]);
  });
  await page.until("it says so", () => /Still looking through 3 presets/.test($("details-body").textContent));
  await page.run(() => { window.found = { slots: [], unknown: 0 }; });
  await page.until("none", () => /None of them has it/.test($("details-body").textContent));
  await page.run(() => {
    window.found = null;
    $("details").close();
    showDetails(models[0]);
  });
  await page.until("no answer", () => /could not be looked through/.test($("details-body").textContent));
});

test("answers for something that was closed or left change nothing", async () => {
  await enter();
  const [versions, bucket] = await page.run(async () => {
    const ask = window.fetch;
    const answers = [];
    window.fetch = () => new Promise((done) => { answers.push(done); });
    const list = $("open-versions").onclick();
    $("versions").close();
    answers.pop()(new Response('{"most":10,"chosen":true}'));
    answers.pop()(new Response("[]"));
    await list;
    const form = openRemote(); // which is on another page than this one
    answers.pop()(new Response('{"enabled":true,"bucket":"late"}'));
    await form;
    window.fetch = ask;
    return [$("versions-text").textContent, $("remote-bucket").value];
  });
  assert.equal(versions, "Looking for them…");
  assert.equal(bucket, "");
});

test("the presets with some gear are not shown once its sheet is closed", async () => {
  await enter();
  await visit("gear");
  await page.tap(".gear > button");
  await page.until("its presets", () => !/Looking/.test(document.querySelector("#details .used").textContent));
  const shown = await page.run(async () => {
    const ask = window.fetch;
    let answer;
    window.fetch = () => new Promise((done) => { answer = done; });
    const used = document.createElement("div");
    const late = drawUsed(detailed, used);
    $("details").close();
    answer(new Response('{"slots":[0],"unknown":0}'));
    await late;
    window.fetch = ask;
    return used.childElementCount;
  });
  assert.equal(shown, 0);
});

test("gear is found in the presets that are there offline", async () => {
  await page.open(server.address);
  await page.until("the placeholder", () => !$("go-offline").disabled);
  await page.tap("#go-offline");
  await page.until("gear", () => models.length);
  await page.run(() => {
    const block = state.blocks[0];
    showDetails(models.find((m) => m.name === block.name && m.kind === block.category));
  });
  await page.until("the presets", () => document.querySelector(".used button"));
  assert.match(await page.text(".used button"), /^01A /);
});

test("what is said can be tapped away, and is never behind a sheet or over Undo", async () => {
  await enter();
  await page.tell({ edited: true, can_undo: true });
  await page.run(() => say("Something went wrong."));
  const [message, undo] = await page.run(() =>
    ["message", "undo"].map((id) => $(id).getBoundingClientRect().toJSON()));
  assert.ok(message.bottom <= undo.top, "Undo can be tapped");
  await page.tap("#message");
  assert.equal(await page.shown("#message"), false);

  const isOnTop = () => page.run(() => {
    const { left, top, width, height } = $("message").getBoundingClientRect();
    return document.elementFromPoint(left + width / 2, top + height / 2) === $("message");
  });
  await page.run(() => {
    $("credits").showModal();
    say("Something else went wrong.");
  });
  assert.equal(await isOnTop(), true, "in front of the sheet");
  await page.run(() => $("credits").close());
  await page.until("it is still there", () => $("message").checkVisibility());
  assert.equal(await isOnTop(), true, "after closing it");
});

test("a name that is refused can be corrected", async () => {
  await enter();
  await page.tap("#open-rename");
  await page.type("#new-name", "Caf\u00e9");
  await page.tap("#confirm-rename");
  await page.until("refused", () => $("message").checkVisibility() && $("rename").open);
  assert.equal(await page.run(() => $("new-name").value), "Caf\u00e9");
  assert.match(await page.text("#message"), /plain letters/);
  await page.type("#new-name", "Cafe");
  await page.tap("#confirm-rename");
  await page.until("taken", () => $("name").textContent === "Cafe");

  await page.tap("#open-snapshot");
  await page.type("#snapshot-name", "\u00e9");
  await page.tap("#rename-snapshot");
  await page.until("refused", () => $("snapshot").open);
  await page.tap("#close-snapshot");
  // What is refused later is not about the name.
  await page.run(() => {
    edit({ type: "set_tempo", bpm: 100 });
    show({ type: "error", message: "No." });
  });
  assert.equal(await page.run(() => $("rename").open || $("snapshot").open), false);

  await visit("responses");
  await page.until("the list", () => document.querySelector("#response-list button"));
  await page.tap("#response-list button");
  await page.type("#response-name", "\u00e9");
  await page.tap("#rename-response");
  await page.until("refused", () => $("response").open);
  await page.tap("#close-response");
  await page.run(() => {
    coming = [{ id: 5, slot: 7, name: "Mesa" }];
    drawComing();
  });
  await page.run(() => $("new-responses").requestSubmit());
  await page.until("the choice is back", () => document.querySelectorAll(".new-response").length === 1);
});

test("the Live page says so when backups have stopped", async () => {
  await page.before(() => {
    const ask = window.fetch;
    window.fetch = async (path, options) => {
      const answer = await ask(path, options);
      if (path !== "/remote") return answer;
      return new Response(JSON.stringify({ ...await answer.json(), stopped: true, problem: "No key." }));
    };
  });
  await enter();
  await page.until("copying to S3", () => $("backups-stopped").checkVisibility());
  assert.match(await page.text("#backups-stopped"), /^Copying to S3 has stopped/);
  await page.tap("#backups-stopped");
  assert.equal(await page.run(() => pageNow()), "remote");
  await visit("sound");
  await page.tell({ backups: { ...NONE, latest: 1766450000, stopped: "The disk is full." } });
  assert.match(await page.text("#backups-stopped"), /^Backups have stopped/);
  await page.tap("#backups-stopped");
  assert.match(await page.text("#backup-status"), /no new one for days\. The disk is full\./);
});

test("the Live page says which files were damaged until somebody has seen it", async () => {
  await page.before(() => {
    window.damagedNow = ["favorites.json"];
    const ask = window.fetch;
    window.fetch = async (path, options) => {
      if (path !== "/damaged") return ask(path, options);
      if (options?.method === "POST") {
        window.asked = (window.asked ?? 0) + 1;
        if (window.asked === 1) throw new TypeError("The line is dead.");
        window.damagedNow = [];
      }
      return Response.json(window.damagedNow);
    };
  });
  await enter();
  await page.until("the damage", () => $("damaged").checkVisibility());
  assert.match(await page.text("#damaged-text"), /read your favorites when .* If you copy to S3, tap Remote storage/);
  for (const [names, words, leads] of [
    [["notes.json", "tracks.json", "s3-keys.json"],
      /your notes, the list of tracks, and the S3 key .* type in the key again .* After that/, true],
    [["ideas.json"],
      /the list of ideas when .* Your ideas are still there\.$/, false],
    [["passcode.txt"], /the passcode when .* new passcode, which every phone/, false],
    [["remote-storage.json"], /with the same bucket and folder\.$/, true],
    [["remote-storage.json", "s3-keys.json"], /with the key and the same bucket/, true],
  ]) {
    await page.run((now) => { window.damagedNow = now; return askForDamage(); }, names);
    assert.match(await page.text("#damaged-text"), words);
    assert.equal(await page.run(() => $("damaged-storage").checkVisibility()), leads);
  }
  await page.run(() => { window.damagedNow = ["remote-storage.json"]; return askForDamage(); });
  await page.tap("#damaged-storage");
  assert.equal(await page.run(() => pageNow()), "remote");
  await visit("sound");
  await page.tell({ read_only: true });
  assert.equal(await page.run(() => $("damaged-seen").checkVisibility()), false);
  await page.tell({ read_only: false });
  await page.tap("#damaged-seen");
  await page.until("the refusal", () => $("message").textContent.startsWith("The server did not take that"));
  assert.equal(await page.run(() => $("damaged").hidden), false);
  await page.tap("#damaged-seen");
  await page.until("it is gone", () => $("damaged").hidden);
});

test("everything can go by Line 6's own names and pictures", async () => {
  await enter();
  await openCard(0);
  const drawings = () => page.run(
    () => [...document.querySelectorAll("img.picture")].filter((i) => i.checkVisibility()).map((i) => i.src),
  );
  assert.ok((await drawings()).some((src) => src.endsWith(".jpg")), "photos");
  await visit("gear");
  assert.equal(await page.run(() => $("names-real").ariaPressed), "true");
  await page.tap("#names-line6");
  assert.equal(await page.run(() => $("names-line6").ariaPressed), "true");
  const names = await tiles();
  assert.ok(names.some((n) => n.includes("Red Squeeze")) && !names.some((n) => n.includes("MXR")), "no real names");
  assert.ok(!names.some((n) => n.includes("Helix:")));
  assert.ok(names.some((n) => n.includes("Matching cab: 2x12 Blue Bell")));
  assert.ok((await drawings()).every((src) => /\.png$|\/microphone\.svg$/.test(src)), "only Line 6's");
  const [first] = await page.run(
    () => [...document.querySelectorAll(".gear")].map(
      (group) => [...group.querySelectorAll("button > div:first-of-type")].map((n) => n.textContent),
    ),
  );
  assert.ok(first.length > 10);
  assert.deepEqual(
    first,
    first.toSorted((a, b) => a.localeCompare(b, undefined, { numeric: true })),
    "in order of these names",
  );
  await page.tap(".gear > button");
  await page.until("its options", () => document.querySelector("#details-body .option"));
  assert.equal(await count("#details-body .note"), 0, "Line 6 describes nothing");
  assert.equal(await page.text(".story"), "");
  await page.tap("#close-details");

  await visit("sound");
  assert.equal(await page.text(`${card(0)} .piece-name`), "Red Squeeze");
  assert.equal(await page.shown("#piece-0 .slider"), true, "what was open stays open");
  assert.equal((await texts("#chain .title"))[0], "Red Squeeze");
  assert.ok((await drawings()).every((src) => src.endsWith(".png")));
  assert.equal(await page.run(() => $("open-credits").hidden), true, "no photo to credit");

  // It is remembered, and Offline follows it.
  await enter();
  assert.equal(await page.text(`${card(0)} .piece-name`), "Red Squeeze");
  await page.goTo("start");
  await page.tap("#go-offline");
  assert.equal(await page.text(`${card(0)} .piece-name`), "Red Squeeze");
  await visit("gear");
  await page.tap("#names-real");
  await visit("sound");
  assert.equal(await page.text(`${card(0)} .piece-name`), "MXR Dyna Comp");
  assert.equal(await page.run(() => $("open-credits").hidden), false);
});

test("options that cannot be shown are explained", async () => {
  await enter("#gear");
  const show = async (answer) => {
    await page.run((a) => {
      const ask = window.fetch;
      window.fetch = async () => {
        window.fetch = ask;
        if (a === null) throw new TypeError("no answer");
        return new Response(a);
      };
      return showDetails(models[0]);
    }, answer);
    const text = await page.text(".options");
    await page.tap("#close-details");
    return text;
  };
  assert.equal(await show(null), "The options could not be loaded. Try again.");
  assert.equal(await show('{"about":null,"options":[]}'), "It has none.");
  assert.match(await show(`{"about":null,"options":[
    {"name":"Voice","note":null,"default":"A","range":null,"choices":["A","B"]}]}`), /A, B$/);
  // A slow answer for one must not end up under another.
  const late = await page.run(async () => {
    const ask = window.fetch;
    let answer;
    window.fetch = (path) => new Promise((done) => { if (!path.endsWith("/presets")) answer = done; });
    const first = showDetails(models[0]);
    $("details").close();
    window.fetch = ask;
    await showDetails(models.at(-1));
    const before = $("details-body").textContent;
    answer(new Response('{"about":null,"options":[]}'));
    await first;
    return before === $("details-body").textContent;
  });
  assert.equal(late, true);
});

test("gear says when its photo shows a close relative", async () => {
  await enter("#gear");
  await page.until("the credits", () => photos.length);
  const notes = await page.run(() => {
    const [relative, itself] = [photos.find(({ shows }) => shows), photos.find(({ shows }) => !shows)];
    return [relative, itself].map(({ file }) => relativeNote({ picture: file }).map((note) => note.textContent))
      .concat(`Photo: ${relative.shows}.`);
  });
  assert.deepEqual(notes, [[notes[2]], [], notes[2]]);
  await page.run(() => {
    const model = models.find(({ picture: file }) => file);
    photos = [{ file: model.picture, shows: "a later one" }]; // eslint-disable-line no-global-assign
    showDetails(model);
  });
  assert.equal(await page.text("#details-body .note"), "Photo: a later one.");
});

test("every photo is credited", async () => {
  await enter("#system");
  await page.tap("#open-credits");
  assert.equal(await count("#credit-list .model"), await page.run(() => photos.length));
  assert.equal(
    await page.run(() => [...document.querySelectorAll("#credit-list a")].every((a) => a.href.startsWith("https://"))),
    true,
  );
  await page.tap("#close-credits");
  assert.equal(await page.shown("#credits"), false);
});

test("gear that arrives after the pedal's news can be added too", async () => {
  await page.before(() => {
    const ask = window.fetch;
    const wait = new Promise((done) => { window.sendGear = done; });
    window.fetch = async (path, options) => {
      if (path === "/models") await wait;
      return ask(path, options);
    };
  });
  await page.open(server.address);
  await page.tap("#proceed");
  await page.until("the blocks", () => document.querySelector("#chain .block"));
  const places = () => page.run(() => document.querySelectorAll("#chain .add").length);
  assert.equal(await places(), 0, "nothing to add yet");
  assert.deepEqual(await gearShown(), false);
  await page.run(() => window.sendGear());
  await page.until("the places", () => document.querySelector("#chain .add"));
  assert.deepEqual(await gearShown(), true);
});

test("gear that could not be fetched is asked for again", async () => {
  await page.before(() => {
    const ask = window.fetch;
    const wait = window.setTimeout;
    window.setTimeout = (go, time, ...more) => wait(go, time === 5000 ? 50 : time, ...more);
    let isFirst = true;
    window.fetch = async (path, options) => {
      if (path !== "/models" || !isFirst) return ask(path, options);
      isFirst = false;
      throw new TypeError("no connection");
    };
  });
  await enter();
  await page.until("it is there after all", () => !$("menu-gear").hidden);
});

test("without Line 6's data there is no gear, and the rest works", async () => {
  await server.stop();
  server = await startServer({ bare: true });
  await enter("#presets");
  assert.deepEqual(await gearShown(), false);
  assert.equal((await texts(".bank .title"))[0], "Glass Morning");
  await visit("sound");
  assert.equal(await page.shown("#chain .add"), false, "nothing to add");
  assert.equal(await page.shown("#open-credits"), false);
  await openCard(0);
  assert.match(await page.text("#piece-0 output"), /^[\d.]+$/);
});

test("the gear is narrowed by type, then by subtype", async () => {
  await enter("#gear");
  await page.until("the list", () => document.querySelector(".gear > button"));
  const options = () => texts("#gear-subtype option");
  const names = () => page.run(
    () => [...document.querySelectorAll(".gear .helix")].map((n) => n.textContent.replace("Helix: ", "")),
  );
  assert.equal(await page.shown("#gear-subtype"), false, "after a type");
  await page.choose("#gear-type", "Distortion");
  assert.deepEqual(await options(), ["All subtypes", "Legacy", "Mono", "Stereo"]);
  const all = await count(".gear > button");
  await page.choose("#gear-subtype", "Legacy");
  assert.equal(await page.text("#gear-list h3"), `Distortion: Legacy (${await count(".gear > button")})`);
  assert.ok((await names()).includes("Facial Fuzz") && !(await names()).includes("Arbitrator Fuzz"));
  // The heading stays in view below the menus, not under them.
  await page.run(() => scrollTo(0, 500));
  const [head, title] = await page.run(
    () => [".presets-head", "h3"].map((s) => document.querySelector(`#gear ${s}`).getBoundingClientRect().toJSON()),
  );
  assert.ok(Math.abs(title.top - head.bottom) < 2, `${title.top} is next to ${head.bottom}`);
  await page.type("#gear-search", "fuzz face");
  assert.deepEqual(await names(), ["Facial Fuzz"]);
  await page.tap(".gear > button");
  assert.match(await page.text("#details-body p"), /^Distortion · Legacy · Helix: Facial Fuzz$/);
  await page.tap("#close-details");
  await page.type("#gear-search", "");
  await page.choose("#gear-subtype", "");
  assert.equal(await count(".gear > button"), all);
  // Another type starts with all of its own.
  await page.choose("#gear-subtype", "Mono");
  await page.choose("#gear-type", "Amp");
  assert.deepEqual(await options(), ["All subtypes", "Bass", "Guitar"]);
  assert.match(await page.text("#gear-list h3"), /^Amp \(/);
  const types = await texts("#gear-type option");
  assert.equal(types.indexOf("Amp+Cab"), types.indexOf("Amp") + 1, "in alphabetical order");
  await page.choose("#gear-type", "Amp+Cab");
  assert.deepEqual(await options(), ["All subtypes", "Bass", "Guitar"]);
  assert.match(await page.text("#gear-list h3"), /^Amp\+Cab \(/);
  assert.equal(await count(".gear > button"), await page.run(() => models.filter((m) => m.cab).length));
  await page.choose("#gear-type", "Send/Return");
  assert.equal((await names()).some((name) => /[34]/.test(name)), false, "an XL has two of each");
  await page.choose("#gear-type", "");
  assert.equal(await page.shown("#gear-subtype"), false);
  assert.equal(await count(".gear > button"), await page.run(() => models.length));
});

/* ---------- Ideas ---------- */

/** Record for about a second, from the Live page. */
const record = async () => {
  const before = await page.run(() => ideas.length);
  await page.tap("#record");
  await page.until("a second of it", () => recorder.seconds >= 1);
  await page.tap("#record");
  await page.until("it is kept", (count) => ideas.length > count && !recorder.is_on, before);
};
const ideaRows = () => texts("#idea-list .track-row button:first-child");

test("one tap records, the next one stops, and the idea can be played", async () => {
  await enter();
  await visit("ideas");
  assert.match(await page.text("#ideas-note"), /^Nothing is recorded yet\. Tap Record/);
  await visit("sound");
  assert.equal(await page.text("#record"), "Record");
  await page.tap("#record");
  await page.until("it runs", () => /^Stop 0:0\d$/.test($("record").textContent));
  await page.tap("#next");
  await page.until("the next preset", () => state.preset === 1);
  await page.until("a second of it", () => recorder.seconds >= 1);
  await page.run(() => scrollTo(0, 400));
  assert.equal(await page.run(() => $("record").getBoundingClientRect().top >= 0), true, "Stop stays in sight");
  await visit("ideas");
  assert.match(await page.text("#ideas-note"), /^Recording now\. It shows up here/);
  await visit("sound");
  await page.tap("#record");
  await page.until("it says where it is", () => $("message").textContent === "Kept under Ideas.");
  assert.equal(await page.text("#record"), "Record");

  await visit("ideas");
  assert.match(await page.text("#ideas-note"), /^Ideas are only on the server, with no other copy\./);
  const [row] = await ideaRows();
  assert.match(row, /^\w+ \d+, \d{4}, \d+:\d\d:\d\d .*\n0:0\d · 01A Glass Morning$/, "with its preset");
  await page.tap("#idea-list button");
  await page.until("it plays", () => player.playing && player.at > 0);
  assert.equal(await page.shown("#idea-player"), true);
  assert.match((await ideaRows())[0], /\nPlaying · 01A Glass Morning$/);
  await page.until("it is over", () => !player.playing);
  assert.equal(await page.text("#play-idea"), "Play");

  // It is paused and played on from the Live page too, as a track is.
  await page.tap("#play-idea");
  await page.until("again", () => player.playing);
  await visit("sound");
  assert.match(await page.text("#live-track"), /^(Pause|Play) \w+ \d+, \d{4}, /);
  await visit("ideas");
  await page.run(() => show({ ...player, playing: true, problem: null }));
  await page.tap("#play-idea");
  await page.until("a pause", () => !player.playing);
  await visit("sound");
  assert.equal(await page.shown("#live-track"), false, "whoever pauses it on its page is done with it");
  await page.tap("#open-menu");
  await page.tap("#menu-ideas");
  await page.tap("#restart-idea");
  await page.until("the start", () => player.at === 0);
});

test("the Ideas page records too", async () => {
  await enter();
  await visit("ideas");
  assert.equal(await page.text("#record-here"), "Record");
  const place = () => page.run(() => $("record-here").getBoundingClientRect().top);
  const before = await place();
  await page.tap("#record-here");
  await page.until("a second of it", () => recorder.seconds >= 1);
  assert.equal(await place(), before, "Stop is where Record was");
  await page.tap("#record-here");
  await page.until("it is kept", () => ideas.length === 1 && !recorder.is_on);
  assert.equal(await place(), before);
  await page.until("it says so", () => $("message").textContent === "Kept.");
  assert.equal((await ideaRows()).length, 1, "it is in the list right away");
  assert.match((await ideaRows())[0], / · 01A Glass Morning$/);
  // What was begun on one page can be stopped on the other.
  await visit("sound");
  await page.tap("#record");
  await page.until("it runs", () => recorder.seconds !== null);
  await visit("ideas");
  assert.match(await page.text("#record-here"), /^Stop 0:0\d$/);
  await page.tap("#record-here");
  await page.until("two of them", () => ideas.length === 2 && !recorder.is_on);
  await page.run(() => { state = null; drawIdeas(); });
  assert.equal(await page.shown("#record-here"), false, "without a pedal there is nothing to record");
});

test("an idea is renamed, downloaded and deleted", async () => {
  await enter();
  await record();
  await record();
  await visit("ideas");
  const openFirst = () => page.tap("#idea-list button:last-child");
  await openFirst();
  assert.equal(await page.run(() => $("idea-new-name").value), "");
  await page.tap("#save-idea"); // without a name, so nothing happens
  await openFirst();
  await page.type("#idea-new-name", "Riff: in E");
  await page.tap("#save-idea");
  await page.until("the new name", () => $("idea-list").textContent.includes("Riff: in E"));
  const named = (await ideaRows()).find((row) => row.startsWith("Riff"));
  assert.match(named, /^Riff: in E\n0:0\d · \w+ \d+, \d{4}, .* · 01A Glass Morning$/);

  await page.run(() => {
    window.files = [];
    HTMLAnchorElement.prototype.click = function click() { window.files.push([this.href, this.download]); };
  });
  for (const which of ["sound", "guitar"]) {
    await page.run(() => openIdea(ideas.find((idea) => idea.name)));
    if (which === "guitar") await page.type("#idea-new-name", "Riff in A"); // and not saved first
    await page.tap(`#download-${which}`);
    assert.equal(await page.run(() => $("idea").open), false);
  }
  await page.until("that name counts too", () => ideas.some((idea) => idea.name === "Riff in A"));
  const files = await page.run(() => window.files);
  assert.deepEqual(files.map(([, name]) => name), ["Riff_ in E sound.wav", "Riff in A guitar only.wav"]);
  for (const [address] of files) {
    const got = await fetch(address);
    assert.equal(got.headers.get("content-disposition"), "attachment");
    const bytes = Buffer.from(await got.arrayBuffer());
    assert.equal(bytes.toString("latin1", 0, 4), "RIFF");
    assert.equal(bytes.length, Number(got.headers.get("content-length")));
  }

  await openFirst();
  await page.tap("#close-idea");
  for (const answer of ["cancel", "confirm"]) {
    await page.run(() => openIdea(ideas.find((idea) => idea.name)));
    await page.tap("#delete-idea");
    await page.until("the question", () => $("forget-idea").open);
    assert.equal(await page.text("#forget-idea-title"), "Delete Riff in A?");
    await page.tap(`#${answer}-forget-idea`);
  }
  await page.until("it is gone", () => ideas.length === 1 && !$("idea-list").textContent.includes("Riff"));
});

test("whatever ends a recording is said, and nothing else plays meanwhile", async () => {
  await enter();
  await record();
  await page.run(() => edit({ type: "set_tempo", bpm: 100 })); // really, as news from the server undoes a pretended one
  await page.until("edited", () => state.edited);
  await page.tap("#record");
  await page.until("it runs", () => recorder.seconds !== null);
  await page.run(() => send({ type: "play_idea", id: ideas[0].id }));
  await page.until("a reason", () => /^An idea is being recorded/.test($("message").textContent));
  // A track's own preset must not be loaded for nothing in the middle of it.
  await page.run(() => { $("message").textContent = ""; });
  await visit("ideas");
  await page.tap("#idea-list button");
  assert.match(await page.text("#message"), /^An idea is being recorded/);
  assert.equal(await page.run(() => player.playing), false);
  // One tap beside Ideas does not end it. Another app that listens does.
  await visit("tuner");
  assert.equal(await page.text("#tuner-words"), "An idea is being recorded. Stop it to tune.");
  assert.deepEqual(await page.run(() => [hearing, recorder.is_on]), [null, true]);
  await page.run(() => { window.other = new WebSocket(`ws://${location.host}/tuner`); });
  await page.until("it ends", () => $("message").textContent.startsWith("The recording stopped because the tuner was"));
  await page.run(() => window.other.close());
  await page.until("it listens by itself", () => hearing && $("stop-and-tune").hidden);
  await visit("ideas");
  assert.match(await page.text("#ideas-status"), /^The recording stopped because the tuner was opened/);
  assert.equal((await ideaRows()).length, 2, "it is kept");
  assert.match((await ideaRows())[0], /01A Glass Morning, edited$/, "it would not sound like that preset later");

  await visit("sound");
  await record();
  await page.tap("#record");
  await page.until("it runs", () => recorder.seconds !== null);
  await visit("tuner");
  await page.run(() => tune()); // as after the phone was locked, when it does not know yet what the server records
  await page.run(() => { const was = recorder; recorder = null; tune(); recorder = was; });
  await page.until("it was refused", () => !hearing);
  assert.equal(await page.run(() => recorder.is_on), true);
  page.mistakes = page.mistakes.filter((words) => !words.includes("409"));
  await page.run(() => tune());
  // A tap that was lost with the connection can be made again.
  await page.run(() => {
    const real = socket.send;
    socket.send = () => { delete socket.send; if (socket.send !== real) socket.send = real; };
    $("stop-and-tune").click();
  });
  assert.equal(await page.text("#stop-and-tune"), "Stopping…");
  assert.equal(await page.run(() => { forgetAnswers(); return $("stop-and-tune").disabled; }), false);
  await page.tap("#stop-and-tune");
  await page.until("it listens", () => hearing && !recorder.is_on && $("tuner-words").textContent.startsWith("E: "));
  assert.equal(await page.shown("#stop-and-tune"), false);
  // Whoever is tuning goes on, whatever another phone begins.
  assert.equal(await page.run(() => {
    const was = hearing;
    takeRecorder({ ...recorder, is_on: true });
    return hearing === was && $("stop-and-tune").hidden;
  }), true);

  await visit("sound");
  // One tap too many leaves nothing. A phone that was locked from the start to the end hears that there is an idea.
  // A server that started again, as after a power cut, cannot say which of the two it is.
  for (const [is_kept, words] of [
    [false, "Nothing was recorded."],
    [true, "Kept under Ideas."],
    [null, "The recording stopped, as the server started again. Look under Ideas for what was kept."],
  ]) {
    await page.run((kept) => {
      show({ type: "recorder", is_on: true, seconds: null, is_kept: null, problem: null });
      show({ type: "recorder", is_on: false, seconds: null, is_kept: kept, problem: null });
    }, is_kept);
    assert.equal(await page.run(() => $("message").textContent), words);
  }
  await page.run(() => show({ type: "recorder", is_on: true, seconds: null, problem: null }));
  assert.equal(await page.text("#record"), "Starting…");
});

test("ideas need the server", async () => {
  await enter();
  await visit("ideas");
  await page.run(() => show({ ...tracks, may_play: false }));
  await page.run(() => drawIdeas());
  assert.match(await page.text("#ideas-note"), /does not play ideas\. You can still record/);
  await page.tap("#to-start");
  await page.tap("#go-offline");
  assert.equal(await page.shown("#record"), false);
  await visit("ideas");
  assert.equal(await page.shown("#record-here"), false);
  assert.match(await page.text("#ideas-note"), /do not work offline\.$/);
  assert.equal(await page.shown("#idea-list"), false);
  assert.equal(await page.shown("#open-s3-ideas"), false);
  await page.run(() => openPage("s3-ideas"));
  assert.match(await page.text("#s3-ideas-note"), /does not work offline\.$/);
});

/** Answer for S3, as the pretend pedal copies nothing there. `window.there` has the ideas that are on it. */
const pretendS3 = () => page.run(() => {
  window.there = [];
  window.sent = [];
  window.known = { can_look: true, is_copying: false, whole: [], not_copied: [], partly: [], coming: [],
    problem: null };
  window.found = { is_there: true, is_whole: true };
  window.s3Problem = null;
  const real = window.fetch;
  window.fetch = async (address, options) => {
    if (!String(address).startsWith("/remote/ideas")) return real(address, options);
    if (address === "/remote/ideas/known") return Response.json(window.known, { status: window.known ? 200 : 503 });
    const isOne = address !== "/remote/ideas" && options.method !== "POST";
    if (!isOne) window.sent.push([address, options.body]);
    if (window.s3Problem === "away") throw new TypeError("no connection");
    if (window.s3Problem) return Response.json({ problem: window.s3Problem }, { status: 422 });
    if (options.method === "POST") {
      const { id } = JSON.parse(options.body);
      if (address.endsWith("/restore")) window.known.coming.push(id);
      else window.there = window.there.filter((idea) => idea.id !== id);
      return new Response(null, { status: 204 });
    }
    return address === "/remote/ideas" ? Response.json({ ideas: window.there }) : Response.json(window.found);
  };
});

test("an idea that is deleted from the server can stay on S3", async () => {
  await enter();
  await pretendS3();
  for (let n = 0; n < 3; n += 1) await record();
  await visit("ideas");
  await page.until("the way there", () => !$("open-s3-ideas").hidden);
  assert.match(await page.text("#ideas-note"), /^Ideas are only on the server/);
  const mark = (change) => page.run(async (c) => {
    Object.assign(window.known, c);
    await openIdeas();
  }, change);
  const ids = await page.run(() => ideas.map((idea) => idea.id));
  await mark({ is_copying: true });
  assert.match(await page.text("#ideas-note"), /^New ideas are copied to S3 within a few minutes\./);
  await mark({ not_copied: [ids[2]] });
  assert.match(await page.text("#ideas-note"), /One that you deleted from S3 is not copied again\.$/);
  await mark({ is_copying: false, not_copied: [], whole: ids.slice(0, 2) });
  assert.match(await page.text("#ideas-note"), /^Ideas marked “on S3” have a copy there/);
  assert.equal((await ideaRows()).filter((row) => row.endsWith(" · on S3")).length, 2);
  await mark({ whole: ids });
  assert.match(await page.text("#ideas-note"), /^All ideas here have a copy/);

  const forget = async (id) => {
    await page.run((i) => openIdea(ideas.find((idea) => idea.id === i)), id);
    await page.tap("#delete-idea");
    await page.until("the question", () => $("forget-idea").open);
  };
  const isGone = (id) => page.until("it is gone", (i) => ideas.every((idea) => idea.id !== i), id);
  const sent = () => page.run(() => window.sent);
  await forget(ids[0]);
  assert.match(await page.text("#forget-idea-text"), /^Should the copy on S3 go, too\?/);
  // Somebody deletes that copy while the question is open, or S3 does not answer any more.
  await page.run(() => { window.found = { is_there: false, is_whole: false }; });
  await page.tap("#confirm-forget-idea");
  await page.until("nothing deleted", () => /^S3 no longer has all of this idea/.test($("message").textContent));
  await page.run(() => { window.found = { is_there: true, is_whole: true }; });
  await forget(ids[0]);
  await page.run(() => { window.s3Problem = "away"; });
  await page.tap("#confirm-forget-idea");
  await page.until("no answer", () => /^S3 did not say whether it still/.test($("message").textContent));
  assert.equal(await page.run(() => ideas.length), 3);
  await page.run(() => { window.s3Problem = null; });
  await forget(ids[0]);
  await page.tap("#confirm-forget-idea");
  await isGone(ids[0]);
  assert.deepEqual(await sent(), [], "the one there stays");

  // A part of it is no copy.
  await page.run(() => { window.found = { is_there: true, is_whole: false }; });
  await forget(ids[2]);
  assert.match(await page.text("#forget-idea-text"), /^Only a part of it is on S3\./);
  assert.equal(await page.shown("#forget-both"), true);
  await page.tap("#cancel-forget-idea");
  await page.run(() => { window.found.is_whole = true; });

  // What cannot be deleted there is not deleted here either.
  await forget(ids[1]);
  await page.run(() => { window.s3Problem = "The server's keys may not delete files in that bucket."; });
  await page.tap("#forget-both");
  await page.until("a reason", () => /may not delete .* still on the server\.$/.test($("message").textContent));
  assert.equal(await page.run(() => ideas.length), 2);
  await page.run(() => { window.s3Problem = null; });
  await forget(ids[1]);
  await page.tap("#forget-both");
  await isGone(ids[1]);
  await page.until("it says so", () => $("message").textContent === "Deleted.");
  assert.deepEqual((await sent()).at(-1), ["/remote/ideas/delete", JSON.stringify({ id: ids[1] })]);

  // If S3 does not say whether it has one, its mark does not count.
  await page.run(() => { window.s3Problem = "S3 could not do it."; });
  await forget(ids[2]);
  assert.match(await page.text("#forget-idea-text"), /^S3 did not say whether it has a copy\./);
  assert.equal(await page.shown("#forget-both"), false);
  await page.tap("#cancel-forget-idea");

  // One that is not there is only asked about here, whatever its mark says.
  await page.run(() => {
    window.s3Problem = null;
    window.found = { is_there: false, is_whole: false };
  });
  await forget(ids[2]);
  assert.equal(await page.shown("#forget-both"), false);
  assert.equal(await page.text("#confirm-forget-idea"), "Delete");
  await page.tap("#cancel-forget-idea");

  // Without an answer, what was known before stays. On another page nobody asks any more.
  await mark({ whole: [ids[2]] });
  await page.run(() => { window.known = null; return markCopies(); });
  assert.match(await page.text("#ideas-note"), /^All ideas here have a copy/);
  // Only the last one that somebody asked for comes, and not over another question or page.
  await page.run(() => Promise.all([askWhatToDelete({ ...ideas[0], name: "First" }),
    askWhatToDelete({ ...ideas[0], name: "Second" })]));
  assert.equal(await page.text("#forget-idea-title"), "Delete Second?");
  await page.run(() => askWhatToDelete({ ...ideas[0], name: "Third" }));
  assert.equal(await page.text("#forget-idea-title"), "Delete Second?");
  await page.tap("#cancel-forget-idea");
  await page.run(async () => {
    const question = askWhatToDelete(ideas[0]);
    openPage("sound");
    await Promise.all([question, markCopies()]);
  });
  assert.equal(await page.run(() => $("forget-idea").open), false);
});

test("the ideas on S3 are looked through, brought back and deleted", async () => {
  await enter();
  await pretendS3();
  await record();
  await visit("ideas");
  await page.until("the way there", () => !$("open-s3-ideas").hidden);
  const open = () => page.tap("#open-s3-ideas");
  const note = async (words) => {
    await page.until(`it says ${words}`, (w) => $("s3-ideas-note").textContent.includes(w), words);
  };
  const back = () => page.tap("#s3-ideas .back");
  await open();
  await note("There are no ideas on S3 yet.");
  assert.deepEqual(await texts("#menu [aria-current]"), ["Ideas"]);
  for (const [problem, words] of [["There is no bucket with that name.", "no bucket"], ["away", "did not answer"]]) {
    await back();
    await page.run((p) => { window.s3Problem = p; }, problem);
    await open();
    await note(words);
  }
  await back();
  await page.run(() => {
    window.s3Problem = null;
    const made = 1700000000;
    ideas = [{ ...ideas[0], id: "a" }];
    window.there = [
      { id: "a", about: { id: "a", made, preset: "01A Lead", name: "Riff: E", seconds: 62 },
        has_sound: true, has_guitar: true, bytes: 20e6, is_here: true },
      { id: "b", about: null, has_sound: false, has_guitar: true, bytes: 3e6, is_here: false },
    ];
  });
  await open();
  await note("2 ideas on S3.");
  const rows = await texts("#s3-idea-list button");
  assert.match(rows[0], /^Riff: E\n1:02 · .*2023.* · 01A Lead · 20 MB · also on the server$/);
  assert.equal(rows[1], "Unknown idea\nits name is missing · without its sound · 3 MB · only on S3");

  // One that is here already need not come, and one without its sound is of no use.
  const openRow = (n) => page.tap(`#s3-idea-list button:nth-child(${n})`);
  for (const row of [1, 2]) {
    await openRow(row);
    assert.equal(await page.shown("#s3-bring-back"), false);
    await page.tap("#close-s3-idea");
  }
  const status = (words) => page.until(words, (w) => $("s3-ideas-status").textContent.includes(w), words);
  const comes = (problem) => page.run(async (p) => {
    Object.assign(window.known, { coming: [], problem: p });
    await lookWhatComes();
  }, problem);
  await page.run(() => {
    ideas = [];
    drawS3Ideas(window.there);
  });
  await openRow(1);
  await page.tap("#s3-bring-back");
  await status("Copying 1 idea back to the server. This waits while something plays");
  assert.deepEqual(await page.run(() => window.sent.at(-1)), ["/remote/ideas/restore", '{"id":"a"}']);
  await comes("The server's storage is nearly full.");
  await status("An idea did not come back. The server's storage is nearly full.");
  // That is still said to somebody who was away meanwhile.
  await back();
  await open();
  await status("nearly full");
  // A server that has started again knows nothing of it.
  await openRow(1);
  await page.tap("#s3-bring-back");
  await status("Copying 1 idea");
  await comes(null);
  await status("An idea did not come back. Try again.");
  await openRow(1);
  await page.tap("#s3-bring-back");
  await status("Copying 1 idea");
  await page.run(() => { ideas = [{ ...window.there[0].about }]; });
  await comes(null);
  await status("Done. Under Ideas, you can play or download what came back.");
  await page.until("the new list", () => $("s3-idea-list").textContent.includes("also on the server"));
  await page.run(() => {
    window.s3Problem = "That idea is no longer on S3.";
    bringBack(window.there[1]);
  });
  await page.until("a reason", () => $("message").textContent === "That idea is no longer on S3.");

  await openRow(1);
  await page.tap("#delete-s3-idea");
  assert.equal(await page.text("#forget-s3-title"), "Delete Riff: E from S3?");
  assert.match(await page.text("#forget-s3-text"), /^It stays on the server, and is not copied/);
  await page.tap("#confirm-forget-s3");
  await page.until("a refusal", () => !$("forget-s3").open && window.sent.at(-1)[1]);
  assert.equal(await count("#s3-idea-list button"), 2);
  await page.run(() => { window.s3Problem = null; });
  // Somebody deletes the one on the server while the question says that it stays.
  await openRow(1);
  await page.tap("#delete-s3-idea");
  // In one go, as the page hides it again the next time it hears from the server.
  await page.run(() => {
    window.sent = [];
    $("link").hidden = false;
    $("confirm-forget-s3").click();
  });
  assert.match(await page.text("#message"), /^The server is not answering right now, so nothing was deleted/);
  await page.run(() => { $("link").hidden = true; });
  await openRow(1);
  await page.tap("#delete-s3-idea");
  await page.run(() => { window.kept = ideas; ideas = []; });
  await page.tap("#confirm-forget-s3");
  assert.match(await page.text("#message"), /^Somebody deleted this idea from the server meanwhile/);
  await page.until("a new list", () => window.sent.length && $("s3-idea-list").children.length === 2);
  assert.equal(await page.run(() => window.sent.some(([address]) => address.endsWith("/delete"))), false);
  await page.run(() => { ideas = window.kept; });
  await openRow(2);
  await page.tap("#delete-s3-idea");
  assert.match(await page.text("#forget-s3-text"), /may be the only copy/);
  await page.tap("#cancel-forget-s3");
  await openRow(2);
  await page.tap("#delete-s3-idea");
  await page.tap("#confirm-forget-s3");
  await note("1 idea on S3.");
  assert.deepEqual(await page.run(() => window.sent.at(-2)), ["/remote/ideas/delete", '{"id":"b"}']);

  // Whoever has gone on to another page meanwhile hears nothing of it.
  await page.run(() => {
    openS3Ideas();
    openPage("ideas");
  });
  await page.until("an answer", () => window.sent.length);
  await page.run(() => lookWhatComes());
  assert.equal(await page.text("#s3-ideas-note"), "Looking on S3…");
});

/* ---------- The menu ---------- */

test("the menu has every page, and says where one is", async () => {
  await enter();
  const ends = () => page.run(() => {
    const [start, pages, menu] = [...$("bottom-bar").children].map((n) => n.getBoundingClientRect());
    const gaps = [pages.left - start.right, menu.left - pages.right];
    return [start.left, Math.round(innerWidth - menu.right), menu.width, ...gaps];
  });
  assert.deepEqual(await ends(), [0, 0, 56, 8, 0], "the start page on the left, the menu on the right, pages between");
  assert.deepEqual(await texts("#bar-pages > *"), ["Live", "Presets", "Tuner", "Ideas"]);
  assert.deepEqual(await texts("#bar-pages [aria-current]"), ["Live"]);
  assert.deepEqual(await texts("#bottom-bar button"), ["", ""]);
  const isOpen = () => page.run(() => $("open-menu").ariaExpanded);
  assert.equal(await isOpen(), "false");
  await page.tap("#open-menu");
  assert.deepEqual(await texts("#menu > *"),
    ["Live", "Presets", "Tracks", "Tuner", "Ideas", "Set lists", "Gear", "Settings"]);
  assert.equal(await isOpen(), "true");
  assert.deepEqual(await texts("#menu [aria-current]"), ["Live"]);
  assert.equal(await page.run(() => document.activeElement.id), "menu-sound", "where one is");
  const shape = await page.run(() => {
    const [box, ...lines] = [$("menu"), ...$("menu").children].map((n) => n.getBoundingClientRect());
    const isBelow = lines.every((line, i) => !i || line.top >= lines[i - 1].bottom);
    return [isBelow, getComputedStyle($("menu")).borderRadius, box.width < 200, Math.round(innerWidth - box.right)];
  });
  assert.deepEqual(shape, [true, "0px", true, 0], "one to a line, in a plain box no wider than it has to be");
  assert.equal(await page.run(() => $("app").inert), true, "nothing behind it can be used");
  await page.run(() => { setOnline(false); setOnline(true); });
  assert.equal(await page.run(() => $("app").inert), true, "nor when the connection comes back");
  await page.run(() => say("Something to read."));
  const isClear = () => page.run(() => {
    const [message, menu] = ["message", "menu"].map((id) => $(id).getBoundingClientRect());
    return message.height > 0 && message.bottom < menu.top;
  });
  assert.equal(await isClear(), true, "a message does not cover it");
  await page.run(() => { $("afloat").hidden = false; });
  assert.equal(await isClear(), true, "nor with Undo and Save on the page");
  assert.equal(await page.run(() => $("offline").inert), true, "nor can the offline bar be used, which is under it");
  await page.run(() => $("details").showModal());
  await page.key("Escape");
  assert.deepEqual(await page.run(() => [$("details").open, $("menu").hidden]), [false, false], "one thing at a time");
  await page.tap("#menu-gear");
  await page.until("the gear", () => !$("gear").hidden && $("menu").hidden && !$("app").inert);
  assert.equal(await isOpen(), "false");
  assert.deepEqual(await texts("#menu [aria-current]"), ["Gear"]);
  assert.deepEqual(await texts("#bar-pages [aria-current]"), [], "the bar does not have that one");

  // A page below Settings belongs to Settings, which is where the keyboard starts then.
  await visit("backups");
  await page.tap("#open-menu");
  assert.equal(await page.run(() => document.activeElement.id), "menu-system");
  await page.tap("#to-start");
  await page.until("the bar works while it is open", () => !$("start").hidden && $("menu").hidden);
});

test("the bar goes to the pages for playing with one tap", async () => {
  await enter();
  for (const name of ["presets", "tuner", "ideas", "sound"]) {
    await page.tap(`#bar-${name}`);
    await page.until(name, (open) => !$(open).hidden && $(`bar-${open}`).ariaCurrent === "page", name);
    assert.equal(await page.run(() => $("bar-pages").querySelectorAll("[aria-current]").length), 1);
    assert.equal(await page.run(() => $("app").dataset.way), name === "sound" ? "back" : "on", "from its side");
    assert.equal(await page.run(() => document.activeElement.id), `bar-${name}`, "the keyboard stays in the bar");
  }
  await page.run(() => {
    window.fetch = () => new Promise(() => {}); // the server of this test has no S3
    openPage("s3-ideas");
  });
  assert.deepEqual(await texts("#bar-pages [aria-current]"), ["Ideas"], "which that page belongs to");
  await page.tap("#open-menu");
  await page.tap("#bar-tuner");
  await page.until("the bar works while the menu is open", () => !$("tuner").hidden && $("menu").hidden);
});

test("people choose which pages are in the bar", async () => {
  await enter();
  await visit("system");
  assert.equal(await page.text("#shortcuts-summary"), "Live, Presets, Tuner, Ideas");
  await page.tap("#open-shortcuts");
  const rows = () => page.run(() => [...$("shortcut-list").children]
    .map((n) => [n.firstChild.data, n.ariaChecked === "true", n.ariaDisabled === "true"]));
  const [on, off, waits] = [[true, false], [false, false], [false, true]];
  const all = (...how) => ["Live", "Presets", "Tracks", "Tuner", "Ideas", "Set lists", "Gear", "Settings"]
    .map((name, i) => [name, ...how[i]]);
  assert.deepEqual(await rows(), all(on, on, waits, on, on, waits, waits, waits));
  await page.tap("#shortcut-gear");
  await page.until("why nothing happens", () => $("message").textContent === "Four are on. Switch one off first.");
  assert.deepEqual(await rows(), all(on, on, waits, on, on, waits, waits, waits));
  const top = () => page.run(() => $("shortcut-list").getBoundingClientRect().top);
  const before = await top();
  await page.tap("#shortcut-ideas");
  assert.deepEqual(await rows(), all(on, on, off, on, off, off, off, off));
  assert.equal(await top(), before, "nothing moves under the finger");
  assert.equal(await page.run(() => document.activeElement.id), "shortcut-ideas", "the keyboard stays there");
  await page.tap("#shortcut-system");
  assert.deepEqual(await texts("#bar-pages > *"), ["Live", "Presets", "Tuner", "Settings"], "as in the menu");
  assert.deepEqual(await texts("#bar-pages [aria-current]"), ["Settings"], "where one is");
  await page.tap("#shortcut-sound");
  await page.tap("#shortcut-gear");

  // It is still so the next time, also for the page that is only there once the gear is known.
  await enter();
  await page.until("the gear", () => !$("menu-gear").hidden);
  assert.deepEqual(await texts("#bar-pages > *"), ["Presets", "Tuner", "Gear", "Settings"]);
  await page.tap("#bar-gear");
  await page.until("that page", () => !$("gear").hidden);

  // The longest names fit on a narrow phone, and with none there are only the two buttons.
  await page.run(() => {
    for (const one of ["tuner", "gear"]) switchShortcut(one);
    for (const one of ["tracks", "setlists"]) switchShortcut(one);
  });
  await page.size(320, 568);
  assert.deepEqual(await texts("#bar-pages > *"), ["Presets", "Tracks", "Set lists", "Settings"]);
  assert.deepEqual(await page.run(() => [...$("bar-pages").children, $("open-menu")].filter((n, i, every) => {
    const [{ left, width }, before] = [n, every[i - 1]].map((one) => one?.getBoundingClientRect());
    return width < 44 || n.scrollWidth > n.clientWidth + 1 || left < before?.right - 1;
  }).map((n) => n.textContent)), []);
  await page.run(() => { for (const one of ["presets", "tracks", "setlists", "system"]) switchShortcut(one); });
  assert.equal(await page.shown("#bar-pages"), false);
  assert.deepEqual(await page.run(() => [$("shortcuts-summary").textContent, innerWidth
    - $("open-menu").getBoundingClientRect().right]), ["None", 0]);
  await enter();
  assert.equal(await page.shown("#bar-pages"), false, "and it stays so");
  // Gear was chosen and is not there for a while. It comes back, or goes if another one takes its place.
  const without = (...pages) => page.run((chosen) => {
    $("menu-gear").hidden = true;
    shortcuts = ["sound", "presets", "gear"];
    for (const one of chosen) switchShortcut(one);
    $("menu-gear").hidden = false;
    drawBar();
    return shortcuts.join();
  }, pages);
  assert.equal(await without("ideas"), "sound,presets,gear,ideas");
  assert.equal(await without("ideas", "tuner"), "sound,presets,ideas,tuner");

  // Something else was kept there, by an older or a newer version.
  await page.run(() => localStorage.setItem("shortcuts", "gone,sound,presets,tracks,tuner,ideas"));
  await enter();
  assert.deepEqual(await texts("#bar-pages > *"), ["Live", "Presets", "Tracks", "Tuner"]);
});

test("what has not changed is not written again while a knob is turned", async () => {
  await enter("#sound");
  const written = await page.run(() => {
    const turn = (value) => {
      const next = structuredClone(state);
      next.blocks[0].params[0].value = value;
      receive(next);
    };
    turn(0.3);
    const watch = new MutationObserver(() => {});
    for (const id of ["name", "slot", "pieces"]) watch.observe($(id), { subtree: true, childList: true });
    turn(0.3);
    return watch.takeRecords().map(({ target }) => target.id || target.className || target.tagName);
  });
  assert.deepEqual(written, []);
});

test("the bar has its pages before the gear has arrived, and the keyboard keeps its place in it", async () => {
  await page.before(() => {
    const real = window.fetch;
    const waits = new Promise((done) => { window.sendModels = done; });
    window.fetch = async (address, options) => {
      if (address === "/models") await waits;
      return real(address, options);
    };
  });
  await page.open(server.address);
  await page.tap("#proceed");
  await page.until("the Live page", () => !$("sound").hidden);
  assert.deepEqual(await texts("#bar-pages > *"), ["Live", "Presets", "Tuner", "Ideas"]);
  await page.run(() => {
    $("bar-tuner").focus();
    window.sendModels();
  });
  await page.until("the gear", () => !$("menu-gear").hidden);
  assert.equal(await page.run(() => document.activeElement.id), "bar-tuner");
});

test("the menu closes in every way one would try", async () => {
  await enter();
  const closes = async (how, work) => {
    await page.tap("#open-menu");
    assert.equal(await page.shown("#menu"), true, how);
    await work();
    await page.until(`closed: ${how}`, () => $("menu").hidden && $("menu-back").hidden && !$("app").inert);
  };
  const isKept = async () => assert.equal(await page.run(() => document.activeElement.id), "open-menu");
  await closes("its button", () => page.tap("#open-menu"));
  await closes("a tap beside it", () => page.mouse("mousePressed", { x: 100, y: 100 })
    .then(() => page.mouse("mouseReleased", { x: 100, y: 100 })));
  await isKept();
  assert.equal(await page.shown("#sound"), true, "and that tap does nothing else");
  assert.equal(await page.run(() => state.edited), false);
  await closes("Escape", () => page.key("Escape"));
  await isKept();
  await page.key("Escape");
  await closes("the page that is open", () => page.tap("#menu-sound"));
  await visit("gear");
  assert.equal(await page.run(() => document.activeElement.textContent), "Amps and effects", "a new page has it");
  await closes("another page that is open", () => page.tap("#menu-gear"));
  await isKept();
  await visit("sound");
  await visit("presets");
  await closes("going back", () => page.run(() => history.back()));
  await page.until("where it was", () => !$("sound").hidden);
});

test("the menu fits, also with many more pages", async () => {
  await enter();
  const wrong = () => page.run(() => {
    const all = [...document.querySelectorAll("#bottom-bar > *, #bar-pages > *, #menu > *")]
      .filter((n) => n.checkVisibility());
    const bad = all.filter((n) => {
      const { width, height, left, right } = n.getBoundingClientRect();
      return width < 44 || height < 44 || left < 0 || right > innerWidth + 1 || n.scrollWidth > n.clientWidth + 1;
    });
    return bad.map((n) => n.textContent.trim());
  });
  for (const [width, height] of [[320, 568], [375, 812], [568, 320], [820, 1180], [1180, 820]]) {
    await page.size(width, height);
    await page.tap("#open-menu");
    assert.deepEqual(await wrong(), [], `${width} by ${height}`);
    await page.key("Escape");
  }
  // Some phones have wider letters.
  await page.size(320, 568);
  await page.run(() => { $("bar-pages").style.letterSpacing = "1px"; });
  assert.deepEqual(await wrong(), [], "wide letters");
  const gap = () => page.run(() => $("open-menu").getBoundingClientRect().left
    - $("bar-pages").lastElementChild.getBoundingClientRect().right);
  assert.ok(await gap() >= 0, "and the menu button stays free");
  // As if there were pages that are still to be made.
  await page.run(() => {
    const more = Array.from({ length: 9 }, (_, i) => element("a", { href: "#sound", textContent: `Page ${i + 1}` }));
    $("menu").prepend(...more);
  });
  for (const [width, height] of [[1180, 820], [820, 1180], [667, 375], [375, 812], [320, 568]]) {
    await page.size(width, height);
    await page.tap("#open-menu");
    assert.equal(await page.run(() => $("menu").contains(document.activeElement)), true, `the focus at ${width}`);
    assert.deepEqual(await wrong(), [], `many, ${width} by ${height}`);
    const { top, bottom } = await page.run(() => $("menu").getBoundingClientRect().toJSON());
    const bar = await page.run(() => $("bottom-bar").getBoundingClientRect().top);
    assert.ok(top >= 16 && bottom <= bar + 2, `it leaves some of the page at ${width} by ${height}: ${top} ${bottom}`);
    await page.tap("#menu > a:nth-of-type(9)");
    await page.until("the last one can be reached", () => $("menu").hidden);
  }
});

/* ---------- Set lists ---------- */

/** Make a set list of these songs, each with a preset and maybe a name, and open its page. */
const makeSet = async (name, songs) => {
  await visit("setlists");
  await page.tap("#new-setlist");
  await page.type("#setlist-name", name);
  await page.tap("#confirm-name-setlist");
  await page.until("its page", (n) => !$("setlist").hidden && $("setlist-title").textContent === n, name);
  await page.tap("#add-songs");
  for (const [at, [preset, title]] of songs.entries()) {
    await page.choose("#new-song-preset", String(preset));
    if (title) await page.type("#new-song-name", title);
    await page.tap("#confirm-add-song");
    await page.until("it is in the list", (count) => $("song-list").children.length === count, at + 1);
  }
  await page.tap("#close-add-song");
};
const songs = () => texts("#song-list [data-song]");
const strip = () => page.run(() => [$("set-song").textContent, $("set-next").textContent]);

test("a set list is made, changed and deleted", async () => {
  await enter();
  await visit("setlists");
  assert.match(await page.text("#setlists-note"), /^No set lists yet\./);
  await page.tap("#new-setlist");
  await page.tap("#cancel-name-setlist");
  await makeSet("Friday", [[1, "Sober"], [0], [1]]);
  assert.deepEqual(await songs(),
    ["1. Sober\n01B Brick House", "2. Glass Morning\n01A Glass Morning", "3. Brick House\n01B Brick House"]);

  // A name that is taken: the question comes back with what was typed.
  await page.tap(".back[href='#setlists']");
  assert.deepEqual(await texts("#setlist-list button"), ["Friday\n3 songs"]);
  await page.tap("#new-setlist");
  await page.type("#setlist-name", "Friday");
  await page.tap("#confirm-name-setlist");
  await page.until("it says why", () => /already a set list/.test($("message").textContent) && $("name-setlist").open);
  assert.equal(await page.run(() => $("setlist-name").value), "Friday");
  await page.tap("#cancel-name-setlist");
  await page.run(() => send({ type: "add_setlist", name: "Acoustic" }));
  await page.until("by name", () => $("setlist-list").innerText.startsWith("Acoustic"));
  await page.run(() => send({ type: "delete_setlist", id: setlists.find((list) => list.name === "Acoustic").id }));
  await page.until("one again", () => $("setlist-list").children.length === 1);
  await page.tap("#setlist-list button");

  const change = (row) => page.tap(`.song:nth-child(${row}) button:last-child`);
  await change(1);
  assert.deepEqual(await page.run(() => ["song-title", "song-name", "song-preset", "song-place"]
    .map((id) => $(id).value ?? $(id).textContent)), ["Sober", "Sober", "1", "0"]);
  assert.deepEqual(await texts("#song-place option"), ["1", "2", "3"]);
  await page.type("#song-name", "Encore");
  await page.choose("#song-preset", "3");
  await page.choose("#song-place", "2");
  await page.tap("#save-song");
  await page.until("changed and moved", () => $("song-list").innerText.includes("3. Encore\n01D Velvet Room"));
  await change(2);
  await page.choose("#song-preset", "2");
  await page.tap("#save-song");
  await page.until("only another preset", () => $("song-list").innerText.includes("2. Two Amps\n01C Two Amps"));
  await change(1);
  await page.tap("#close-song");
  for (const answer of ["cancel", "confirm"]) {
    await change(1);
    await page.tap("#remove-song");
    assert.equal(await page.text("#take-out-title"), "Remove Glass Morning?");
    await page.tap(`#${answer}-take-out`);
  }
  await page.until("it is gone", () => $("song-list").children.length === 2);

  await page.run(() => send({ type: "rename_setlist", id: shownList, name: "W".repeat(40) }));
  await page.until("a long name", () => $("setlist-title").textContent.startsWith("WWW"));
  const fits = () => $("setlist-title").scrollWidth <= $("setlist-title").clientWidth;
  assert.equal(await page.run(fits), true, "a name without blanks wraps");
  await page.tap("#rename-setlist");
  await page.tap("#confirm-name-setlist"); // the same name, so nothing happens
  await page.tap("#rename-setlist");
  await page.type("#setlist-name", "Saturday");
  await page.tap("#confirm-name-setlist");
  await page.until("the new name", () => $("setlist-title").textContent === "Saturday");
  await page.tap("#delete-setlist");
  assert.equal(await page.text("#take-out-title"), "Delete Saturday?");
  await page.tap("#confirm-take-out");
  await page.until("back to none", () => !$("setlists").hidden && !setlists.length);
  await page.run(() => history.back());
  await page.until("its page says so", () => /no longer there/.test($("setlist-note").textContent));
  assert.equal(await page.shown("#add-songs"), false);
});

test("songs are played in order from the Live page", async () => {
  await enter();
  assert.equal(await page.shown("#set-now"), false);
  await makeSet("Friday", [[1, "Sober"], [1], [3], [2, "Encore"]]);
  await page.tap(".song button");
  await page.until("the first one is on", () => !$("sound").hidden && state.preset === 1 && !$("set-now").hidden);
  assert.deepEqual(await strip(), ["1 of 4: Sober", "Next: Brick House"]);
  assert.equal(await page.run(() => $("set-back").disabled), true);

  // The same preset again: nothing is loaded, so changes stay.
  await page.tap(".piece .switch");
  await page.until("edited", () => state.edited);
  await page.tap("#set-on");
  await page.until("the second", () => $("set-song").textContent === "2 of 4: Brick House" && state.edited);

  // Another one asks first. Without a yes the song stays, and with one it goes on.
  await page.tap("#set-on");
  await page.tap("#keep");
  assert.deepEqual(await strip(), ["2 of 4: Brick House", "Next: Velvet Room"]);
  await page.tap("#set-on");
  await page.tap("#lose");
  await page.until("the third", () => state.preset === 3 && $("set-song").textContent === "3 of 4: Velvet Room");
  await page.run(() => { $("set-on").focus(); $("set-on").click(); });
  await page.until("the last", () => state.preset === 2 && $("set-on").disabled);
  assert.equal(await page.run(() => document.activeElement.id), "open-set", "the arrow can no longer be used");
  assert.deepEqual(await strip(), ["4 of 4: Encore", "Last song of Friday"]);

  // Quick taps count from where those before them lead.
  await page.run(() => { $("set-back").click(); $("set-back").click(); });
  await page.until("two back", () => state.preset === 1 && $("set-song").textContent === "2 of 4: Brick House");

  // Another preset in between does not lose the place, and the phone remembers it.
  await page.tap("#next");
  await page.until("something else", () => state.preset === 2);
  assert.equal((await strip())[0], "2 of 4 is on 01B: Brick House", "such as after a step on the pedal");
  await page.run(() => { state.settings[27] = 1; draw(); });
  assert.equal((await strip())[0], "2 of 4 is on 001: Brick House", "as the pedal calls it");
  await page.run(() => { state.settings[27] = 0; draw(); });
  assert.deepEqual(await page.run(() => recallSong()), await page.run(() => songNow));
  await page.tap("#open-set");
  await page.until("its page", () => !$("setlist").hidden);
  assert.deepEqual(await texts("#song-list [aria-current]"), ["2. Brick House\n01B Brick House"]);
  assert.deepEqual(await texts("#menu [aria-current]"), ["Set lists"]);
  await page.tap(".back[href='#setlists']");
  assert.deepEqual(await texts("#setlist-list button"), ["Friday\nPlaying · 4 songs"]);
  await page.tap("#setlist-list button");
  await page.tap("#stop-set");
  assert.equal(await page.shown("#stop-set"), false);
  await visit("sound");
  assert.equal(await page.shown("#set-now"), false);
});

test("a set goes on after the song that is on was taken out of it", async () => {
  await enter();
  await makeSet("Friday", [[1, "Sober"], [0, "Opener"], [3, "Velvet"], [2, "Encore"]]);
  await page.tap(".song:nth-child(3) button");
  await page.until("the third one is on", () => state.preset === 3 && $("set-song").textContent === "3 of 4: Velvet");
  const takeOut = (at = 1) => page.run((place) => {
    const { id, songs: all } = setlists[0];
    send({ type: "remove_song", setlist: id, song: all[place].id });
  }, at);
  await takeOut(2);
  await page.until("it is gone", () => setlists[0].songs.length === 3);
  await takeOut(1); // one more, before it, must not skip the next one
  await page.until("that too", () => setlists[0].songs.length === 2);
  await page.until("it is gone", () => $("set-song").textContent === "Velvet: removed from Friday");
  assert.deepEqual(await strip(), ["Velvet: removed from Friday", "Next: Encore"]);
  assert.equal(await page.run(() => state.preset), 3, "it still plays");
  assert.deepEqual(await page.run(() => recallSong()), await page.run(() => songNow));
  await page.tap("#open-set");
  assert.deepEqual(await texts("#song-list [aria-current]"), []);
  assert.equal(await page.shown("#stop-set"), true);
  await visit("sound");
  await page.tap("#set-on");
  await page.until("the next one", () => state.preset === 2 && $("set-song").textContent === "2 of 2: Encore");
  await takeOut();
  await page.until("that was the last", () => $("set-next").textContent === "No more songs after it");
  await page.tap("#set-back");
  await page.until("the one before", () => state.preset === 1 && $("set-song").textContent === "1 of 1: Sober");

  // One that is added once the last was taken out comes next. Then the list ends, song by song.
  const add = (name) => page.run((words) =>
    send({ type: "add_song", setlist: setlists[0].id, preset: 3, name: words }), name);
  await add("Bonus");
  await page.until("two again", () => setlists[0].songs.length === 2);
  await takeOut(0);
  await page.until("the one that is on is gone", () => $("set-song").textContent === "Sober: removed from Friday");
  assert.deepEqual(await strip(), ["Sober: removed from Friday", "Next: Bonus"]);
  await takeOut(0);
  await page.until("nothing to play from", () => $("set-now").hidden && !setlists[0].songs.length);
  await add("Late");
  await page.until("a new one", () => $("set-next").textContent === "Next: Late");
  await page.run(() => send({ type: "delete_setlist", id: setlists[0].id }));
  await page.until("the whole list is gone", () => $("set-now").hidden && !setlists.length);
  await visit("setlists");
  assert.match(await page.text("#setlists-note"), /^No set lists yet/);
});

test("what is open closes with Back, and with another preset", async () => {
  await enter();
  await visit("presets");
  await visit("sound");
  await page.tap("#chain .add");
  await page.run(() => history.back());
  await page.until("the list is closed", () => !$("models").open);
  assert.equal(await page.run(() => pageNow()), "sound", "the page stays");
  await page.run(() => history.back());
  await page.until("only then the page before", () => !$("presets").hidden);
  await visit("sound");
  await page.tap("#chain .add");
  await page.run(() => send({ type: "select_preset", index: 2 }));
  await page.until("closed by another phone", () => !$("models").open);
  assert.match(await page.text("#message"), /^The preset changed meanwhile/);
});

test("a question comes back only if its own command is refused", async () => {
  await enter();
  await page.run(() => {
    window.sent = [];
    socket.send = (text) => window.sent.push(JSON.parse(text));
  });
  await page.tap("#open-rename");
  await page.type("#new-name", "Something");
  await page.tap("#confirm-rename");
  const { request } = await page.run(() => window.sent.at(-1));
  const refuse = (number) => page.run((n) => {
    show({ type: "error", message: "No.", ...n && { request: n } });
    return $("rename").open;
  }, number);
  assert.equal(await refuse(null), false, "that was about something else");
  assert.equal(await refuse(request), true);
  assert.equal(await page.run(() => $("new-name").value), "Something");
});

test("a song waits for its preset, also if the question comes late", async () => {
  await enter();
  await page.run(() => {
    window.sent = [];
    send = (command) => { window.sent.push(command.type); return true; };
    const songs = [1, 2, 3].map((preset) => ({ id: preset, name: "", preset }));
    receive({ type: "setlists", setlists: [{ id: 5, name: "Friday", songs }] });
    setSong({ list: 5, song: 1 });
  });
  const place = () => page.run(() => songNow.song);
  await page.tell({ epoch: 50, preset: 1 });
  await page.tap("#set-on");
  await page.tell({ epoch: 51, preset: 1 }); // it loads, and does not say yet which one
  assert.equal(await place(), 1);
  await page.tell({ epoch: 51, preset: 2 });
  assert.equal(await place(), 2);
  // A knob was turned on the pedal just before: nothing was loaded, so the question comes now.
  await page.tap("#set-back");
  await page.tell({ epoch: 51, preset: 2, edited: true });
  assert.equal(await page.shown("#discard"), true);
  await page.tap("#lose");
  await page.tell({ epoch: 52, preset: 1, edited: false });
  assert.equal(await place(), 1);
  // Turned down or never answered: whoever loads that preset later means something else.
  await page.tell({ epoch: 52, preset: 1, edited: true });
  await page.tap("#set-on");
  await page.tap("#keep");
  await page.tell({ epoch: 53, preset: 2, edited: false });
  assert.equal(await place(), 1);
  await page.tell({ epoch: 54, preset: 1 });
  await page.tap("#set-on");
  await page.run(() => { songNext.since -= ANSWER + 1; });
  await page.tell({ epoch: 55, preset: 2 });
  assert.equal(await place(), 1);
  // The same preset as before, but no news of a load.
  await page.tell({ epoch: 56, preset: 1 });
  await page.tap("#set-on");
  await page.tell({ epoch: 56, preset: 2 });
  assert.equal(await place(), 1);
  await page.tell({ epoch: 57, preset: 1 });
  await page.run(() => setSong({ list: 5, song: 1 }));
  await page.tell({ epoch: 57, preset: 1, edited: true });
  // Another tap before the pedal has loaded it asks again, and the song still comes.
  await page.tap("#set-on");
  await page.tap("#lose");
  await page.tap("#set-on");
  assert.equal(await page.shown("#discard"), true);
  await page.tell({ epoch: 58, preset: 2, edited: false });
  assert.equal(await place(), 2);
  assert.equal(await page.shown("#discard"), false);
  await page.tell({ epoch: 59, preset: 1 });
  await page.run(() => setSong({ list: 5, song: 1 }));
  // The line was lost right after the tap: the song still comes, and a second tap asks for the same one.
  await page.tap("#set-on");
  await page.run(() => forgetAnswers());
  const asked = await page.run(() => window.sent.length);
  await page.tap("#set-on");
  assert.equal(await page.run(() => songNext.song), 2);
  assert.equal(await page.run(() => window.sent.length), asked + 1);
  await page.run(() => forgetAnswers());
  await page.tell({ epoch: 60, preset: 2 });
  assert.equal(await place(), 2);
  await page.tell({ epoch: 61, preset: 1 });
  await page.run(() => setSong({ list: 5, song: 1 }));
  // Without a line nothing was asked for.
  await page.run(() => {
    const sends = send;
    send = () => false;
    $("set-on").click();
    send = sends;
  });
  assert.equal(await page.run(() => songNext), null);
  // Refused.
  await page.tap("#set-on");
  await page.run(() => receive({ type: "error", message: "The pedal refused." }));
  await page.tell({ epoch: 62, preset: 2 });
  assert.equal(await place(), 1);
  await page.run(() => remember("song-now", "{"));
  assert.equal(await page.run(() => recallSong()), null, "nonsense does no harm");
  // Somebody took the song out, or the server only looks.
  await page.tell({ read_only: true });
  assert.equal(await page.shown("#set-now"), false);
  await page.tell({ read_only: false });
  assert.equal(await page.shown("#set-now"), true);
  await page.run(() => receive({ type: "setlists", setlists: [] }));
  assert.equal(await page.shown("#set-now"), false);
});

test("a song is dragged to another place", async () => {
  await page.ask("Emulation.setTouchEmulationEnabled", { enabled: true });
  await enter();
  await makeSet("Friday", [[0, "One"], [1, "Two"], [2, "Three"]]);
  const at = (row) => page.run((n) => {
    const box = document.querySelector(`.song:nth-child(${n}) button`).getBoundingClientRect();
    return { x: box.x + 60, y: box.y + box.height / 2 };
  }, row);
  const [first, third] = [await at(1), await at(3)];
  await page.touch("touchStart", first);
  await page.until("it lifts", () => document.querySelector(".backup-list.ghost"));
  await slide(first, third);
  await drop();
  await page.until("moved", () => $("song-list").innerText.startsWith("1. Two"));
  assert.deepEqual((await songs()).map((words) => words.split("\n")[0]), ["1. Two", "2. Three", "3. One"]);
  assert.equal(await count(".ghost, .lifted, .carrying"), 0);
  assert.equal(await page.shown("#setlist"), true, "letting go is not a tap");
  // Somebody else changes the list meanwhile.
  await page.touch("touchStart", first);
  await page.until("it lifts", () => document.querySelector(".ghost"));
  await page.run(() => send({ type: "add_song", setlist: shownList, name: "Four", preset: 3 }));
  await page.until("the new list", () => $("song-list").children.length === 4);
  assert.equal(await count(".ghost, .lifted, .carrying"), 0);
  await drop();
  // Its preset goes to another slot, and the song with it.
  await page.run(() => send({ type: "move_preset", from: 0, to: 5, swap: true, name: "Glass Morning" }));
  await page.until("it went along", () => $("song-list").innerText.includes("3. One\n02B Glass Morning"));
  // The list is drawn again while a finger waits for a song to lift: nothing lifts, and nothing is played.
  await page.run(() => scrollTo(0, 0));
  const top = await at(1);
  await page.touch("touchStart", top);
  await page.run(() => send({ type: "add_song", setlist: shownList, name: "Five", preset: 3 }));
  await page.until("the fifth", () => $("song-list").children.length === 5);
  await page.until("it would have lifted", () => pressed === null);
  await drop();
  assert.deepEqual([await count(".ghost, .lifted, .carrying"), await page.shown("#setlist")], [0, true]);
  assert.equal(await page.run(() => songNow), null);

  // The keyboard stays on its song, or on the button beside it, when somebody else changes the order.
  for (const button of ["first-child", "last-child"]) {
    const says = () => page.run(() => document.activeElement.parentNode.innerText.split("\n")[0].slice(3));
    await page.run((which) => document.querySelector(`.song:nth-child(2) button:${which}`).focus(), button);
    const before = await says();
    await page.run(() => {
      window.last = setlistOf(shownList).songs.at(-1).id;
      send({ type: "move_song", setlist: shownList, song: window.last, to: 0 });
    });
    await page.until("moved to the top", () => Number(document.querySelector("[data-song]").dataset.song) === last);
    assert.equal(await says(), before);
  }

  // Its preset is moved while its dialog is open: another name does not undo that.
  const glass = await page.run(() => setlistOf(shownList).songs.findIndex((song) => song.name === "One") + 1);
  await page.tap(`.song:nth-child(${glass}) button:last-child`);
  await page.run(() => send({ type: "move_preset", from: 5, to: 0, swap: true, name: "Glass Morning" }));
  await page.until("it went back", () => setlistOf(shownList).songs.some((s) => s.name === "One" && s.preset === 0));
  await page.type("#song-name", "First");
  await page.tap("#save-song");
  await page.until("only the name", () => $("song-list").innerText.includes("First\n01A Glass Morning"));
  // And if the song is gone by then, it says so.
  await page.tap(".song:nth-child(1) button:last-child");
  await page.run(() => send({ type: "remove_song", setlist: shownList, song: setlistOf(shownList).songs[0].id }));
  await page.until("it is gone", () => $("song-list").children.length === 4);
  await page.type("#song-name", "Too late");
  await page.tap("#save-song");
  await page.until("why", () => $("message").textContent === "That song is no longer in the set list.");

  // Without a connection, nothing says that a song was added.
  await page.run(() => { send = () => false; });
  await page.tap("#add-songs");
  await page.tap("#confirm-add-song");
  assert.equal(await page.text("#add-song-status"), "");
  await page.run(() => $("add-song").close());
});

test("on stage the set list has its own steps, and offline there is none", async () => {
  await enterWith("stage");
  await makeSet("Friday", [[0], [1, "A song with quite a long name, as some have"]]);
  await page.tap(".song button");
  await page.until("on", () => !$("set-now").hidden);
  assert.equal(await page.shown("#steps"), false);
  for (const [width, height] of [[320, 568], [852, 393], [1180, 820]]) {
    await page.size(width, height);
    const isCut = await page.run(() => [...document.querySelectorAll("#set-now, #set-now *")]
      .some((n) => n.scrollWidth > n.clientWidth + 1 && n.tagName !== "svg" && n.tagName !== "path"));
    assert.equal(isCut, false, `whole at ${width}`);
  }
  await page.size(375, 812);
  await page.goTo("start");
  await page.tap("#go-offline");
  assert.equal(await page.shown("#set-now"), false);
  await visit("setlists");
  assert.equal(await page.text("#setlists-note"), "Set lists do not work offline.");
  assert.equal(await page.shown("#new-setlist"), false);
  await page.run(() => openPage("setlist"));
  assert.equal(await page.text("#setlist-note"), "Set lists do not work offline.");
});

/* ---------- Backing tracks ---------- */

/** Choose songs of so many seconds, as the app would get them. One of none is not a song. */
const pickSongs = (songs, samplesPerSecond = 8000) => page.run((all, rate) => {
  const files = new DataTransfer();
  for (const [name, seconds] of Object.entries(all)) {
    const bytes = new DataView(new ArrayBuffer(44 + seconds * rate * 2));
    const write = (at, words) => [...words].forEach((letter, i) => bytes.setUint8(at + i, letter.charCodeAt(0)));
    if (seconds) write(0, "RIFF");
    write(8, "WAVEfmt ");
    for (const [at, half] of [[20, 1], [22, 1], [32, 2], [34, 16]]) bytes.setUint16(at, half, true);
    for (const [at, whole] of [[4, bytes.byteLength - 8], [16, 16], [24, rate], [28, rate * 2],
      [40, seconds * rate * 2]]) bytes.setUint32(at, whole, true);
    write(36, "data");
    files.items.add(new File([bytes], name));
  }
  $("track-files").files = files.files;
  $("track-files").dispatchEvent(new Event("change"));
}, songs, samplesPerSecond);
// The server hears each song in full, and a busy computer needs many seconds for one of a minute.
const added = () => until("they are added", () => page.run(() => !isAdding), 60000);
const rows = () => texts("#track-list .track-row button:first-child");

test("songs are added, renamed and deleted", async () => {
  await enter();
  await visit("tracks");
  assert.match(await page.text("#tracks-note"), /^Add songs from this device/);
  await page.run(() => { $("track-files").click = () => { window.isAsked = true; }; });
  await page.tap("#choose-tracks");
  assert.equal(await page.run(() => window.isAsked), true);
  await page.run(() => $("track-files").dispatchEvent(new Event("change"))); // nothing was chosen
  await pickSongs({ "Slow blues.wav": 5, "Track 10.mp3": 2, "Track 9.wav": 70 });
  await page.until("it says how it goes", () => $("tracks-status").textContent === "Adding Track 10.mp3 (2 of 3)…");
  assert.equal(await page.shown("#tracks-progress"), true);
  await added();
  assert.equal(await page.text("#tracks-status"), "3 tracks added.");
  assert.equal(await page.shown("#tracks-progress"), false);
  assert.deepEqual(await rows(), ["Slow blues\n0:05", "Track 9\n1:10", "Track 10\n0:02"]);
  assert.equal(await page.text("#tracks-note"), "");
  assert.equal(await page.shown("#player"), false, "none is on");

  await page.tap(".track-row:nth-child(2) button:last-child");
  assert.equal(await page.text("#track-title"), "Track 9");
  await page.type("#track-new-name", "Bossa in C");
  await page.tap("#save-track");
  await page.until("the new name", () => $("track-list").textContent.startsWith("Bossa in C"));
  await page.tap(".track-row:nth-child(1) button:last-child");
  await page.tap("#save-track"); // the same name, so nothing happens
  await page.tap(".track-row:nth-child(1) button:last-child");
  await page.tap("#close-track");
  for (const answer of ["cancel", "confirm"]) {
    await page.tap(".track-row:nth-child(1) button:last-child");
    await page.tap("#delete-track");
    assert.equal(await page.text("#untrack-title"), "Delete Bossa in C?");
    await page.tap(`#${answer}-untrack`);
  }
  await page.until("it is gone", () => tracks.tracks.length === 2);
  assert.deepEqual(await rows(), ["Slow blues\n0:05", "Track 10\n0:02"]);
});

test("a song that cannot be added says why, and a short gap in the connection does not matter", async () => {
  await enter();
  await visit("tracks");
  await page.run(() => {
    const real = window.fetch;
    window.gaps = 2;
    window.fetch = async (address, options) => {
      if (/^\/tracks\//.test(address) && window.gaps-- > 0) throw new TypeError("no connection");
      const answer = await real(address, options);
      if (window.gaps !== -2) return answer;
      return new Response('{"is_checking":true}'); // a long song keeps the server busy for a while
    };
    const wait = window.setTimeout;
    window.waits = 0;
    window.setTimeout = (work, time, ...more) => { // no need to wait a second each time
      if (time === 1000) window.waits += 1;
      return wait(work, time === 1000 ? 0 : time, ...more);
    };
  });
  // Two parts, but few seconds: the server hears the whole song, and that is what takes long.
  await pickSongs({ "Big one.wav": 6 }, 96000);
  await added();
  assert.equal(await page.text("#tracks-status"), "1 track added.");
  assert.ok(await page.run(() => window.waits) >= 3, "it waits after both gaps, and while the song is checked");
  await pickSongs({ "Letter.mp3": 0 });
  await added();
  assert.match(await page.text("#tracks-status"), /^Letter\.mp3: That file is not a song that can be played/);
  page.mistakes = page.mistakes.filter((words) => !words.includes("422"));
  await page.run(() => { window.gaps = 99; });
  await pickSongs({ "Lost.wav": 1 });
  await added();
  assert.equal(await page.text("#tracks-status"), "Lost.wav: The server did not answer. Try again.");
  assert.equal(await count(".track-row"), 1);
});

test("a track plays, goes elsewhere, repeats a part and gets louder", async () => {
  await enter();
  await visit("tracks");
  await pickSongs({ "Blues.wav": 60, "Funk.wav": 20 });
  await added();
  await page.tap(".track-row:nth-child(1) button");
  await page.until("it plays", () => player.playing && player.at > 0.5);
  assert.equal(await page.text("#track-name"), "Blues");
  assert.equal(await page.text("#play-track"), "Pause");
  assert.equal((await rows())[0], "Blues\nPlaying");
  const counted = () => /^0:0[1-9] of 1:00$/.test($("track-place").querySelector("output").value);
  await page.until("the page counts on", counted);

  const slide = (where, key) => page.run((w, k) => $(w).querySelector(".slider")
    .dispatchEvent(new KeyboardEvent("keydown", { key: k })), where, key);
  await slide("track-place", "End");
  await slide("track-place", "PageDown");
  await slide("track-place", "PageDown");
  await page.until("it went there once", () => player.at >= 40 && player.at < 45);
  await page.tap("#loop-from");
  await page.until("a loop to the end", () => trackNow().loop?.[1] === 60);
  await page.until("some of it", () => trackPlace() > trackNow().loop[0] + 0.7);
  await page.tap("#loop-to");
  await page.until("a short loop", () => trackNow().loop[1] < 50);
  assert.match(await page.text("#loop-text"), /^Loops from 0:4\d to 0:4\d$/);
  await page.until("it goes round", async () => {
    const before = trackPlace();
    await new Promise((done) => { setTimeout(done, 100); });
    return trackPlace() < before;
  });
  await page.run(() => send({ type: "seek_track", id: player.id, at: 20 }));
  await page.until("it is there", () => player.at < 30);
  await page.tap("#loop-to"); // before its start, so it begins at the start of the song
  await page.until("another loop", () => trackNow().loop[0] === 0);
  await page.run(() => send({ type: "seek_track", id: player.id, at: 30 }));
  await page.until("it is there", () => player.at >= 30);
  await page.tap("#loop-from"); // after its end, so it ends with the song
  await page.until("another one", () => trackNow().loop[0] >= 30 && trackNow().loop[1] === 60);
  await page.tap("#loop-off");
  await page.until("no loop", () => !trackNow().loop);

  assert.equal(await page.run(() => trackNow().volume), 30, "it begins quietly");
  await slide("track-volume", "PageUp");
  await page.until("louder", () => trackNow().volume === 40);
  assert.equal(await page.run(() => $("track-volume").querySelector("output").value), "40%");
  assert.equal(await page.run(() => $("track-tempo").querySelector("output").value), "100%");
  await slide("track-tempo", "Home");
  await page.until("half as fast", () => trackNow().tempo === 50);
  const took = await page.run(async () => {
    const before = trackPlace();
    await new Promise((done) => { setTimeout(done, 500); });
    return trackPlace() - before;
  });
  assert.ok(took > 0.1 && took < 0.4, `the page counts at that tempo too: ${took}`);
  await slide("track-tempo", "End");
  await page.until("faster", () => trackNow().tempo === 120);
  await page.tap("#loop-from");
  await page.until("a loop", () => trackNow().loop?.[0] >= 30);
  await page.until("some of it", () => trackPlace() > trackNow().loop[0] + 0.7);
  await page.tap("#restart-track");
  await page.until("the start of the loop", () => trackPlace() < trackNow().loop[0] + 0.5);
  await page.tap("#loop-off");
  await page.until("no loop", () => !trackNow().loop);
  await page.tap("#restart-track");
  await page.until("the start of the song", () => player.at < 5);
  await visit("system");
  assert.equal(await page.text("#tracks-status"), "", "that is old news");
  await page.tap("#stereo");
  await page.until("stereo", () => $("stereo-state").textContent === "On");
  await visit("tracks");

  // Another one takes over, and tapping it again pauses it.
  await page.tap(".track-row:nth-child(2) button");
  await page.until("the other one", () => $("track-name").textContent === "Funk" && player.playing);
  await page.tap(".track-row:nth-child(2) button");
  await page.until("a pause", () => $("play-track").textContent === "Play");
  assert.equal((await rows())[1], "Funk\nPaused");
  for (const words of ["Pause", "Play"]) {
    await page.tap("#play-track");
    await page.until("the button does it too", (w) => $("play-track").textContent === w, words);
  }
  await page.tell({}); // news about the pedal changes nothing here
  assert.equal(await page.run(() => {
    receive({ ...player, type: "player", problem: "The pedal is gone." });
    return $("track-problem").textContent;
  }), "The pedal is gone.");
});

test("a loop gets faster each time around", async () => {
  await enter();
  await visit("tracks");
  await pickSongs({ "Blues.wav": 60 });
  await added();
  await page.tap(".track-row button");
  await page.until("it plays", () => player.playing);
  assert.equal(await page.shown("#trainer"), false, "only a loop can get faster");
  await page.run(() => send({ type: "loop_track", id: player.id, part: [0, 1.5] }));
  await page.until("a loop", () => !$("trainer").hidden);
  assert.equal(await page.run(() => $("trainer-on").ariaChecked), "false");
  assert.equal(await page.shown("#trainer-choices"), false);

  await page.tap("#trainer-on");
  await page.until("slower", () => player.tempo === 60);
  assert.equal(await page.text("#trainer-text"), "Now at 60%. It goes up to 100%, the tempo above.");
  const took = await page.run(async () => {
    const before = player.at;
    player.since = performance.now() - 1000;
    return trackPlace() - before;
  });
  assert.ok(took > 0.55 && took < 0.7, `the page counts as fast as it plays: ${took}`);
  const choose = (name, value) => page.run((n, v) => {
    $(`trainer-${n}`).value = v;
    $(`trainer-${n}`).dispatchEvent(new Event("change"));
  }, name, value);
  await choose("step", "10");
  await page.until("larger steps", () => trackNow().trainer.step === 10);
  await page.until("faster", () => player.tempo === 70);
  await page.until("faster still", () => $("trainer-text").textContent.startsWith("Now at 80%"));
  await page.until("at the tempo", () => $("trainer-text").textContent === "Now at 100%, the tempo above.");
  await page.tap("#restart-track");
  await page.until("slow again", () => player.tempo === 60);

  await choose("from", "100");
  await page.until("no slower than the song", () => trackNow().trainer.from === 100);
  assert.equal(await page.text("#trainer-text"),
    "To get faster, the loop has to begin below the tempo above, which is 100%.");
  assert.equal(await page.run(() => player.tempo), 100);
  await page.tap("#trainer-on");
  await page.until("off", () => !trackNow().trainer);
  assert.equal(await page.text("#trainer-state"), "Off");
  await page.tap("#loop-off");
  await page.until("no loop", () => $("trainer").hidden);
});

test("a track goes on while somebody plays, and can be paused there", async () => {
  await enter();
  assert.equal(await page.shown("#live-track"), false);
  await visit("tracks");
  await pickSongs({ "Blues.wav": 30 });
  await added();
  await page.tap(".track-row button");
  await page.until("it plays", () => player.playing);
  await visit("sound");
  assert.equal(await page.text("#live-track"), "Pause Blues");
  await page.tap("#next");
  await page.until("the next preset", () => state.preset === 1);
  assert.equal(await page.run(() => player.playing), true);
  await page.tap("#live-track");
  await page.until("a pause", () => $("live-track").textContent === "Play Blues");
  await page.tap("#live-track");
  await page.until("it goes on", () => $("live-track").textContent === "Pause Blues");

  // The tuner needs the same way to the pedal.
  await visit("tuner");
  await page.until("a pause", () => !player.playing);
  await page.run(() => send({ type: "play_track", id: player.id }));
  await page.until("a reason", () => player.problem?.startsWith("The tuner is open"));
  await visit("sound");
  assert.match(await page.text("#live-track"), /^Play Blues\nThe tuner is open/, "to play it on after tuning");
  await page.until("it plays on", () => {
    if (!player.playing) $("live-track").click();
    return player.playing && !player.problem && player.at > 0;
  });

  // Somebody who pauses it on its own page is done with it.
  await visit("tracks");
  await page.tap("#play-track");
  await page.until("a pause", () => !player.playing);
  await visit("sound");
  assert.equal(await page.shown("#live-track"), false);
});

test("a track loads its own preset when it starts, and never loses changes", async () => {
  await enter();
  await visit("tracks");
  await pickSongs({ "Blues.wav": 30, "Funk.wav": 30 });
  await added();
  const choose = async (row, preset) => {
    await page.tap(`.track-row:nth-child(${row}) button:last-child`);
    await page.choose("#track-sound", preset);
    await page.tap("#save-track");
  };
  await page.tap(".track-row button:last-child");
  assert.deepEqual(await texts("#track-sound option"),
    ["Whatever is on", "01A Glass Morning", "01B Brick House", "01C Two Amps", "01D Velvet Room"]);
  await page.tap("#close-track");
  await choose(1, "2");
  await page.until("it is in the list", () => tracks.tracks.some((track) => track.preset === 2));
  assert.deepEqual(await rows(), ["Blues\n0:30 · 01C Two Amps", "Funk\n0:30"]);

  await page.tap(".track-row button:last-child");
  assert.equal(await page.run(() => $("track-sound").value), "2");
  await page.tap("#close-track");

  await page.tap(".track-row button");
  await page.until("it plays with its preset", () => player.playing && state.preset === 2);
  assert.equal(await page.shown("#tracks"), true, "the page stays");
  assert.equal((await rows())[0], "Blues\nPlaying · 01C Two Amps");

  // With changes, the same question as anywhere. Without a yes, nothing starts.
  await page.tap("#play-track");
  await page.until("a pause", () => !player.playing);
  await visit("sound");
  await page.tap("#next");
  await page.until("another preset", () => state.preset === 3);
  await page.tap(".piece .switch");
  await page.until("edited", () => state.edited);
  await visit("tracks");
  await page.run(() => {
    window.sent = [];
    const real = send;
    send = (command, again) => { window.sent.push(command.type); return real(command, again); };
  });
  await page.tap("#play-track");
  assert.match(await page.text("#discard-text"), /If you load 01C Two Amps without saving, they are lost\.$/);
  await page.tap("#keep");
  await page.tell({});
  assert.deepEqual(await page.run(() => [window.sent, player.playing, state.preset, state.edited]),
    [[], false, 3, true]);
  await page.tap("#play-track");
  await page.tap("#save-first");
  await page.until("saved, loaded and playing", () => player.playing && state.preset === 2);
  assert.deepEqual(await page.run(() => window.sent), ["save", "select_preset", "play_track"]);

  // Changes to its own preset stay, as that is on already.
  await page.tap("#play-track");
  await page.until("a pause", () => !player.playing);
  await page.run(() => edit({ type: "set_enabled", block: state.blocks[0].id, enabled: !state.blocks[0].enabled }));
  await page.until("edited", () => state.edited);
  await page.tap("#play-track");
  await page.until("it plays", () => player.playing);
  assert.equal(await page.run(() => state.edited), true);

  // Another track, without saving.
  await choose(2, "0");
  await page.until("the other one has one", () => tracks.tracks.some((track) => track.preset === 0));
  await page.tap(".track-row:nth-child(2) button");
  await page.tap("#lose");
  await page.until("the other one plays", () => trackNow()?.name === "Funk" && player.playing && state.preset === 0);

  await choose(2, "");
  await page.until("it has none again", () => tracks.tracks.filter((track) => "preset" in track).length === 1);

  // On the Live page, the preset there is the one that somebody wants.
  await visit("sound");
  await page.tap("#live-track");
  await page.until("a pause", () => !player.playing);
  await page.tap("#next");
  await page.until("another preset", () => state.preset === 1);
  await page.tap("#live-track");
  await page.until("it goes on", () => player.playing);
  assert.equal(await page.run(() => state.preset), 1);
});

test("a track stays with its preset when that is moved, renamed or deleted", async () => {
  await enter();
  await visit("tracks");
  await pickSongs({ "Blues.wav": 30 });
  await added();
  await page.run(() => send({ type: "set_track_preset", id: tracks.tracks[0].id, preset: 2 }));
  await page.until("in the list", () => $("track-list").textContent.includes("01C Two Amps"));
  await page.run(() => send({ type: "move_preset", from: 2, to: 0, swap: false, name: "Two Amps" }));
  await page.until("it went along", () => $("track-list").textContent.includes("01A Two Amps"));
  await page.run(() => send({ type: "delete_preset", index: 0, name: "Two Amps", discard: true }));
  await page.until("it is for none", () => (tracks.tracks[0].preset ?? null) === null);
  await page.until("nor in the list", () => $("track-list").textContent.startsWith("Blues0:30…"));
  // One that was deleted on the pedal itself is not loaded either.
  await page.run(() => {
    receive({ ...tracks, tracks: [{ ...tracks.tracks[0], preset: 9 }] });
    window.sent = [];
    send = (command) => { window.sent.push(command.type); return true; };
  });
  await page.tap(".track-row button");
  assert.deepEqual(await page.run(() => window.sent), ["play_track"]);
});

test("a track does not start if its preset does not come, or another one does", async () => {
  await enter();
  await visit("tracks");
  await page.run(() => {
    window.sent = [];
    send = (command) => { window.sent.push(command.type); return true; };
    const track = { id: "a", name: "Blues", seconds: 9, volume: 30, tempo: 100, loop: null, preset: 2 };
    receive({ ...tracks, tracks: [track] });
  });
  const start = () => page.run(() => { window.sent = []; toggleTrack("a"); });
  const sent = () => page.run(() => window.sent);
  await start();
  await page.tell({ epoch: 50 }); // it loads, and does not say yet which one
  assert.deepEqual(await sent(), ["select_preset"]);
  await page.tell({ epoch: 50, preset: 1 }); // somebody was faster
  await page.tell({ epoch: 51, preset: 2 });
  assert.deepEqual(await sent(), ["select_preset"]);
  await page.tell({ epoch: 52, preset: 1 });
  await start();
  await page.run(() => receive({ type: "error", message: "The pedal refused." }));
  await page.tell({ epoch: 53, preset: 2 });
  assert.deepEqual(await sent(), ["select_preset"]);
  // A knob was turned on the pedal just before: nothing was loaded, so the question comes now.
  await page.tell({ epoch: 54, preset: 1 });
  await start();
  await page.tell({ epoch: 54, preset: 1, edited: true });
  assert.equal(await page.shown("#discard"), true);
  assert.deepEqual(await sent(), ["select_preset"]);
  await page.tap("#lose");
  await page.tell({ epoch: 55, preset: 2 });
  assert.deepEqual(await sent(), ["select_preset", "select_preset", "play_track"]);
});

test("offline or on a server that only looks, no track can be played", async () => {
  await enter();
  await visit("tracks");
  await page.run(() => receive({
    type: "tracks", stereo: false, may_play: false,
    tracks: [{ id: "a", name: "Blues", seconds: 9, volume: 30, tempo: 100, loop: null }],
  }));
  assert.match(await page.text("#tracks-note"), /started to look at the pedal/);
  assert.equal(await page.run(() => document.querySelector(".track-row button").disabled), true);
  await page.goTo("start");
  await page.tap("#go-offline");
  await visit("tracks");
  assert.match(await page.text("#tracks-note"), /do not work offline/);
  for (const part of ["#player", "#track-list", "#add-tracks"]) {
    assert.equal(await page.shown(part), false, part);
  }
});

/* ---------- Impulse responses ---------- */

/** Choose sound files with one sample for each side, as the app would get them. */
const pickSounds = (...names) => page.run((all) => {
  const files = new DataTransfer();
  for (const name of all) {
    const bytes = new DataView(new ArrayBuffer(48));
    const write = (at, words) => [...words].forEach((letter, i) => bytes.setUint8(at + i, letter.charCodeAt(0)));
    write(0, "RIFF");
    write(8, "WAVEfmt ");
    const sides = name.includes("stereo") ? 2 : 1;
    for (const [at, half] of [[16, 16], [20, 1], [22, sides], [32, 2 * sides], [34, 16], [40, 4], [44, 99], [46, 7]]) {
      bytes.setUint16(at, half, true);
    }
    bytes.setUint32(24, 48000, true);
    write(36, "data");
    files.items.add(new File([bytes.buffer], name));
  }
  $("response-files").files = files.files;
  $("response-files").dispatchEvent(new Event("change"));
}, names);
const shelf = () => texts("#response-list button");
/** Have files with "bad" in their name refused. The browser would note a real refusal as a mistake. */
const refuseBad = () => page.run(() => {
  const ask = window.fetch;
  window.fetch = (path, options) => (options?.body?.name?.includes("bad")
    ? Promise.resolve(new Response('{"problem":"This is not a sound file."}')) : ask(path, options));
});

test("IRs are added, renamed, replaced and deleted", async () => {
  await enter();
  await visit("responses");
  assert.deepEqual(await texts("#menu [aria-current]"), ["Settings"]);
  assert.equal(await page.text("#responses-status"), "2 of 128 slots are used.");
  assert.deepEqual(await shelf(), ["Big Room 4x12\nIR 1", "Tight 2x12 Ribbon\nIR 3"]);

  await refuseBad();
  await page.run(() => { $("response-files").click = () => { window.isAsked = true; }; });
  await page.tap("#choose-responses");
  assert.equal(await page.run(() => window.isAsked && $("response-files").multiple), true);
  await pickSounds("Caf\u00e9 4x12.wav", "bad.wav", "\u00e9.wav");
  await page.until("both are ready", () => document.querySelectorAll(".new-response").length === 2);
  assert.match(await page.text("#message"), /^bad\.wav: .*not a sound file/);
  assert.deepEqual(await page.run(() => [...document.querySelectorAll(".new-response input")].map((i) => i.value)),
    ["Caf 4x12", "IR"]);
  assert.equal(await page.text("#new-text"), "Nothing on the pedal is replaced.");
  const slots = () => page.run(
    () => [...document.querySelectorAll(".new-response select")].map((s) => s.selectedOptions[0].text),
  );
  assert.deepEqual(await slots(), ["IR 2 (free)", "IR 4 (free)"]);
  await page.choose(".new-response:nth-child(2) select", "1");
  assert.equal(await page.text("#new-text"), "Two files cannot go in the same slot.");
  assert.equal(await page.run(() => $("new-responses").checkValidity()), false);
  await page.choose(".new-response:nth-child(2) select", "2");
  assert.match(await page.text("#new-text"), /^This replaces Tight 2x12 Ribbon, .*Backups\.$/);
  await page.type(".new-response:nth-child(1) input", "Dad\u2019s 4x12");
  await page.tap("#install-new");
  await page.until("installed", () => state.responses.length === 3);
  assert.deepEqual(await shelf(), ["Big Room 4x12\nIR 1", "Dad's 4x12\nIR 2", "IR\nIR 3"]);
  assert.equal(await page.shown("#new-responses"), false);

  await page.tap("#response-list button:nth-child(2)");
  assert.equal(await page.text("#response-title"), "IR 2: Dad's 4x12");
  await page.type("#response-name", "Mine");
  await page.tap("#rename-response");
  await page.until("renamed", () => state.responses[1].name === "Mine");
  // The same name again is not worth sending.
  await page.tap("#response-list button:nth-child(2)");
  await page.tap("#rename-response");
  assert.equal(await page.run(() => $("response").open), false);

  await page.tap("#response-list button:nth-child(2)");
  await page.tap("#replace-response");
  assert.equal(await page.run(() => $("response-files").multiple), false);
  await pickSounds("Other.wav");
  await page.until("ready", () => $("new-responses").checkVisibility());
  assert.deepEqual(await slots(), ["IR 2 Mine"]);
  await page.tap("#cancel-new");
  assert.equal(await page.shown("#new-responses"), false);

  await page.tap("#response-list button:nth-child(2)");
  await page.tap("#close-response");
  await page.tap("#response-list button:nth-child(2)");
  await page.tap("#delete-response");
  assert.equal(await page.text("#unload-title"), "Delete Mine?");
  await page.tap("#cancel-unload");
  await page.tap("#response-list button:nth-child(2)");
  await page.tap("#delete-response");
  await page.tap("#confirm-unload");
  await page.until("deleted", () => state.responses.length === 2);
  assert.deepEqual(await shelf(), ["Big Room 4x12\nIR 1", "IR\nIR 3"]);
});

test("what is used of a stereo IR is chosen and remembered", async () => {
  await enter();
  await visit("preferences");
  assert.equal(await page.run(() => $("stereo-side").value), "left");
  await page.choose("#stereo-side", "right");
  await page.open(server.address);
  await enter("#responses");
  await pickSounds("A stereo one.wav");
  await page.until("ready", () => $("new-responses").checkVisibility());
  assert.match(await page.text("#new-list .now"), /^This file is stereo\. The right channel is used/);
  await refuseBad();
  await pickSounds("bad.wav");
  await page.until("refused", () => $("message").textContent.startsWith("bad.wav: This is not a sound file"));
  assert.equal(await count(".new-response"), 1, "what was chosen before stays");
  await page.run(() => { window.timer = messageTimer; });
  await pickSounds("bad.wav", "also bad.wav");
  await page.until("both are named", () => $("message").textContent.includes("also bad.wav: This is not"));
  assert.equal(await page.run(() => messageTimer === timer && !$("message").hidden), true, "a list stays until a tap");
  await page.tap("#message");
  assert.equal(await page.shown("#message"), false);
  await page.run(() => say("One and another.", false, true));
  await page.key("Escape");
  assert.equal(await page.shown("#message"), false);
});

test("IRs wait while the pedal is busy, and cannot change when only looking", async () => {
  await enter();
  await visit("responses");
  await page.intercept();
  await pickSounds("One.wav");
  await page.until("ready", () => $("new-responses").checkVisibility());
  await page.tap("#response-list button");
  await page.tell({ backups: { ...NONE, restoring: 40 } });
  assert.equal(await page.run(() => $("response").open), false);
  assert.match(await page.text("#responses-status"), /^Writing to the pedal\u2026 40%/);
  assert.equal(await page.run(() => $("install-new").disabled && $("choose-responses").disabled), true);
  assert.equal(await page.run(() => document.querySelector("#response-list button").disabled), true);
  const restored = "1 impulse response was imported and checked.";
  await page.tell({ backups: { ...NONE, restored } });
  assert.equal(await page.text("#responses-status"), `${restored} 2 of 128 slots are used.`);
  // With every slot in use, the first ones are offered.
  const full = Array.from({ length: 128 }, (_, slot) => ({ slot, name: `N${slot}` }));
  await page.tell({ responses: full });
  assert.match(await page.text("#new-text"), /^This replaces N1,/);
  await pickSounds("Two.wav");
  await page.until("the first slot", () => $("new-text").textContent.startsWith("This replaces N0,"));
  await page.tell({ read_only: true });
  assert.equal(await page.shown("#choose-responses"), false);
});

test("IRs are not shown offline, but the stereo choice is", async () => {
  await page.open(server.address);
  await page.until("the placeholder", () => !$("go-offline").disabled);
  await page.tap("#go-offline");
  await visit("responses");
  assert.match(await page.text("#responses-status"), /^The pedal keeps these/);
  assert.equal(await count("#response-list button"), 0);
  assert.equal(await page.shown("#choose-responses"), false, "there is nowhere to put any");
  await visit("preferences");
  assert.equal(await page.shown("#preferences-list"), false);
  assert.equal(await page.shown("#stereo-side"), true);
});

test("presets can be numbered, as on the pedal", async () => {
  await enter();
  await visit("preferences");
  await page.choose("[data-setting='27']", "1");
  await page.until("numbered", () => state.settings[27] === 1);
  await visit("sound");
  assert.equal(await page.text("#slot"), "000");
  await page.tap("#open-rename");
  assert.equal(await page.text("#rename-title"), "Rename 000");
  await page.tap("#cancel-rename");
  await visit("presets");
  await page.type("#search", "001");
  assert.match(await page.text("#preset-list"), /^001\s+Brick House/);
  await page.type("#search", "");
  await page.run(() => say("05C is empty."));
  assert.equal(await page.text("#message"), "018 is empty.");
  // Somebody changes it on the pedal while the list is open.
  await page.intercept();
  await page.tell({ settings: { ...(await state()).settings, 27: 0 } });
  assert.match(await page.text("#preset-list"), /^01A/);
});

/* ---------- Firmware ---------- */

/** Stand in for what the server found on Line 6's website. */
const found = (answer) => page.run((a) => {
  window.fetch = () => (a ? Promise.resolve(new Response(JSON.stringify(a))) : Promise.reject(new TypeError("gone")));
}, answer);
const check = async (answer) => {
  await found(answer);
  await page.tap("#check-firmware");
  await page.until("it has looked", () => !$("check-firmware").disabled);
  return page.text("#firmware-newest");
};

test("remote storage is set up, and says how it goes", async () => {
  await enter();
  await visit("remote");
  assert.deepEqual(await texts("#menu [aria-current]"), ["Settings"]);
  await page.until("it is known", () => $("remote-status").textContent);
  assert.match(await page.text("#remote-status"), /pretend pedal/);
  assert.match(await page.text("#remote-keys-now"), /server has/);
  assert.equal(await page.run(() => $("copy-now").disabled), true);

  // What the server is told, with answers of our own.
  await page.run(() => {
    window.sent = [];
    window.remote = {
      enabled: false, bucket: "", region: "", folder: "", has_keys: true, key_id: null, endpoint: null,
      can_copy: true, has_setup: true, left_out: [], unread: [], copying: false, waiting: 0, copied: 0, last: null,
      problem: null, restoring: false, restored: null, restore_problem: null,
    };
    const real = window.fetch;
    window.fetch = async (address, options) => {
      if (!String(address).startsWith("/remote")) return real(address, options);
      if (options?.body) Object.assign(remote, JSON.parse(options.body));
      if (options?.method) sent.push([address, options.body]);
      if (window.away) throw new TypeError("no connection");
      return window.refuse
        ? new Response(JSON.stringify({ problem: refuse }), { status: 422 })
        : new Response(JSON.stringify(remote));
    };
    return openRemote();
  });
  assert.equal(await page.text("#remote-status"), "Off.");
  assert.equal(await page.run(() => $("remote-enabled").value), "no");
  assert.match(await page.text("#remote-keys-now"), /found a key on its own computer/);
  await page.choose("#remote-enabled", "yes");
  assert.match(await page.text("#restore-setup"), /run the installer/);
  assert.equal(await page.run(() => $("remote-bucket").value), "");
  await page.type("#remote-bucket", "arn:aws:s3:::mine");
  await page.type("#remote-region", "eu-west-1");
  await page.tap("#save-remote");
  await page.until("it is saved", () => sent.length && !$("save-remote").disabled);
  assert.deepEqual(await page.run(() => sent), [
    ["/remote", JSON.stringify({
      enabled: true, bucket: "arn:aws:s3:::mine", region: "eu-west-1", folder: "",
    })],
  ]);
  assert.equal(await page.text("#remote-status"), "On. There is nothing to copy yet.");
  await page.tap("#copy-now");
  assert.equal(await page.run(() => sent.at(-1)[0]), "/remote/copy");

  const says = (change) => page.run(async (c) => {
    Object.assign(remote, c);
    await lookAgain();
    return $("remote-status").textContent;
  }, change);
  assert.equal(await says({ copying: true }), "Looking for new files…");
  assert.equal(await page.run(() => $("copy-now").disabled), true);
  assert.equal(await says({ waiting: 1 }), "Copying. 1 file to go.");
  assert.match(await says({ copying: false, waiting: 2 }), /^Copying waits while something plays .* 2 files to go\.$/);
  assert.match(await says({ copying: false, waiting: 0, copied: 2, last: 1700000000 }), /^Up to date\. 2 files .*2023/);
  assert.match(await says({ problem: "S3 is away.", endpoint: "https://s3.example" }), /^S3 is away\. It tries/);
  assert.match(await page.text("#remote-keys-now"), /Files go to https:\/\/s3\.example\.$/);

  assert.equal(await page.shown("#remote-left-out"), false);
  await page.size(320, 640);
  await says({ left_out: ["/etc/systemd/system/firewalker.service.d/ports.conf"] });
  assert.match(await page.text("#remote-left-out"), /^Not copied, .* in 1 file: \/etc\/.*\/ports\.conf\. All other/);
  assert.equal(await page.run(() => document.documentElement.scrollWidth), 320, "a long name does not widen the page");
  await says({ unread: ["/etc/a.conf", "/etc/b.conf"] });
  assert.match(await page.text("#remote-left-out"), /ports\.conf\. Not copied, .* read 2 files: .*b\.conf\. All other/);
  await says({ left_out: [] });
  assert.match(await page.text("#remote-left-out"), /^Not copied, as the server cannot read/);
  await page.size(375, 812);

  // Bringing it all back.
  const restored = async (change) => { await says(change); return page.text("#remote-restored"); };
  await page.tap("#restore-remote");
  assert.equal(await page.run(() => sent.at(-1)[0]), "/remote/restore");
  assert.equal(await restored({ restoring: true }), "Looking for what is missing…");
  assert.equal(await page.text("#remote-status"), "Restoring.");
  assert.equal(await page.run(() => $("restore-remote").disabled && $("copy-now").disabled), true);
  assert.equal(await restored({ waiting: 3 }), "3 files to go.");
  assert.match(await restored({ restoring: false, waiting: 0, restored: 3 }), /^Brought back 3 files\./);
  assert.equal(await restored({ restored: 0 }), "Nothing was missing here.");
  assert.match(await restored({ restore_problem: "S3 is away." }), /^S3 is away\. What had arrived/);
  // An old problem with copying is not a refusal.
  await page.run(() => Object.assign(remote, { problem: "S3 is away.", restoring: true }));
  await page.tap("#restore-remote");
  await page.until("it has begun", () => $("remote-status").textContent === "Restoring.");
  await says({ problem: null, restoring: false });
  await page.run(() => { window.away = true; });
  await page.tap("#restore-remote");
  await page.until("it is said", () => document.body.innerText.includes("The server did not answer. Try again."));
  await page.run(() => { window.away = false; });
  assert.equal(await page.run(() => $("restore-remote").disabled), false);
  await says({ has_keys: false });
  assert.equal(await page.run(() => $("restore-remote").disabled), true);

  // The key goes to the server, and does not stay here.
  assert.equal(await page.run(() => $("remove-keys").hidden), true);
  await page.type("#key-id", "AKID");
  await page.type("#key-secret", "wrong");
  await page.run(() => { window.refuse = "It is not complete."; });
  await page.tap("#save-keys");
  await page.until("it is refused", () => sent.at(-1)[0] === "/remote/keys" && !$("save-keys").disabled);
  assert.equal(await page.run(() => $("key-secret").value), "wrong", "it can be corrected");
  await visit("system");
  assert.equal(await page.run(() => $("key-secret").value), "", "nobody else finds it there");
  await visit("remote");
  await page.run(() => { window.refuse = null; });
  await page.type("#key-secret", "a-long-secret");
  await page.tap("#save-keys");
  await page.until("it is gone", () => !$("key-secret").value);
  assert.deepEqual(await page.run(() => [JSON.parse(sent.at(-1)[1]), $("key-id").value, $("key-secret").type]),
    [{ id: "AKID", secret: "a-long-secret" }, "", "password"]);
  await says({ has_keys: true, key_id: "AKID" });
  assert.match(await page.text("#remote-keys-now"), /^Access key ID: AKID\./);
  const removals = () => page.run(() => sent.filter(([, body]) => body?.includes('"secret":""')).length);
  await page.tap("#remove-keys");
  await page.tap("#cancel-forget");
  assert.equal(await removals(), 0);
  await page.tap("#remove-keys");
  await page.tap("#confirm-forget");
  assert.equal(await removals(), 1);
  await says({ has_keys: false, key_id: null });
  assert.match(await page.text("#remote-keys-now"), /no key yet/);

  await page.run(() => {
    remote.bucket = "mine"; // as the server gives it
    return openRemote();
  });
  assert.deepEqual(
    await page.run(() => ["enabled", "bucket", "region"].map((part) => $(`remote-${part}`).value)),
    ["yes", "arn:aws:s3:::mine", "eu-west-1"],
  );

  // With a limit for backups, older copies in another place are asked about before they can go.
  await page.run(() => {
    const before = window.fetch;
    window.fetch = async (address, options) => {
      if (address !== "/most-backups") return before(address, options);
      if (window.isLimitAway) throw new TypeError("no answer");
      return Response.json({ most: 5 });
    };
  });
  const saved = () => page.run(() => sent.filter(([address]) => address === "/remote").length);
  const save = async () => {
    await page.tap("#save-remote");
    await page.until("it knows", () => !$("save-remote").disabled);
  };
  const count = await saved();
  await save();
  assert.equal(await saved(), count + 1, "nothing to ask in the same place");
  await page.run(() => { remote.enabled = false; });
  await save();
  assert.match(await page.text("#fewer-copies-text"), /at most 5\. .* cannot be undone/);
  await page.tap("#cancel-copies");
  await page.run(() => { window.isLimitAway = true; });
  await save();
  assert.equal(await page.run(() => $("fewer-copies").open), false);
  await page.run(() => { window.isLimitAway = false; });
  assert.equal(await saved(), count + 1, "not without a yes");
  await save();
  await page.tap("#confirm-copies");
  await page.until("it is saved", (wanted) => sent.filter(([address]) => address === "/remote").length === wanted,
    count + 2);

  // Typing is not undone by looking, and a refusal is shown.
  await page.type("#remote-bucket", "other");
  await says({});
  assert.equal(await page.run(() => $("remote-bucket").value), "other");
  await page.run(() => { window.refuse = "No such name."; });
  await page.choose("#remote-enabled", "no");
  await page.tap("#save-remote");
  await page.until("the reason", () => document.body.textContent.includes("No such name."));
  await visit("system");
  await page.run(() => lookAgain());
  await page.run(() => openRemote());
  assert.equal(await page.run(() => $("remote-bucket").value), "other", "nothing is filled in on another page");
  await page.run(async () => {
    window.fetch = async () => { throw new TypeError("no answer"); };
    location.hash = "remote";
    await openRemote();
  });
  assert.match(await page.text("#remote-status"), /did not answer/);
});

test("the pedal's firmware is compared with the newest", async () => {
  await enter();
  await visit("firmware");
  assert.deepEqual(await texts("#menu [aria-current]"), ["Settings"]);
  assert.equal(await page.text("#firmware-now"), "Your pedal has version 3.80.");
  assert.equal(await page.shown("#firmware-newest"), false, "it only looks when asked to");
  assert.match(
    await check({ version: "3.80.0", released: "2024-11-19" }),
    /^That is up to date\. The newest is 3\.80\.0, released .*(19.*2024|2024.*19)/,
  );
  assert.equal(await page.shown("#firmware-steps"), false);
  for (const older of ["3.9.0", "2.99.0"]) assert.match(await check({ version: older, released: null }), /^That is up/);
  assert.equal(await check({ version: "4.0.0", released: null }), "There is a newer one: 4.0.0.");
  assert.equal(await count("#firmware-steps li"), 7);
  assert.match(await page.text("#firmware-steps"), /move the USB cable to the computer with HX Edit/);
  assert.equal(await page.shown("#firmware-steps"), true);

  // It was updated meanwhile, or does not say.
  await page.intercept();
  await page.tell({ firmware: "4.00" });
  assert.equal(await page.shown("#firmware-steps"), false);
  await page.tell({ firmware: null });
  assert.equal(await page.text("#firmware-now"), "The pedal did not say which version it has.");
  assert.equal(await page.text("#firmware-newest"), "The newest is 4.0.0.");
});

test("the Pi changes between the Wi-Fi at home and its own", async () => {
  await enter();
  await visit("wifi");
  await page.until("it says which", () => $("wifi-status").textContent === "The Pi is on Home.");
  assert.deepEqual(await texts("#networks .look-name"), ["Home", "Firewalker"]);
  assert.equal(await page.text("#networks [aria-pressed=true] .look-name"), "Home");
  await page.tap("[data-network=home]");
  assert.equal(await page.shown("#change-wifi"), false, "it is on that one already");
  await page.tap("[data-network=own]");
  assert.equal(await page.text("#change-wifi-title"), "Switch to Firewalker?");
  assert.match(await page.text("#change-wifi-text"), /loses the app.* no internet/);
  await page.tap("#stay-on-wifi");
  assert.equal(await page.text("#wifi-status"), "The Pi is on Home.");
  await page.tap("[data-network=own]");
  await page.tap("#confirm-wifi");
  await page.until("it changes", () => $("wifi-status").textContent.startsWith("The Pi changes to Firewalker."));
  // The phone is cut off now. The start page says how to go on, until it is back.
  assert.match(await page.run(() => {
    isOnline = false;
    return connectionInWords(heard.state);
  }), /^The Pi changes to Firewalker\. Join it/);
  assert.match(await page.run(() => recallWayBack()), /try http:/, "also after loading the app again");
  assert.deepEqual(await page.run(() => {
    remember("way-back", JSON.stringify({ words: "long ago", since: Date.now() - WAY_BACK_LASTS }));
    const old = recallWayBack();
    remember("way-back", "no such thing");
    return [old, recallWayBack()];
  }), [null, null]);
  assert.equal(await page.run(() => { setOnline(true); return wayBack; }), null);
  assert.equal(await page.run(() => recall("way-back")), "");
  assert.equal(await page.run(() => recallWayBack()), null);
  await page.run(() => openWifi());
  assert.equal(await page.text("#wifi-status"), "The Pi is on Firewalker.");

  // On its own, it can join another one too.
  assert.deepEqual(await texts("#near-list .what"),
    ["Strong, needs a password", "Fair, open", "Weak, needs more than a password"]);
  assert.equal(await page.run(() => $("near-list").children[2].disabled), true);
  assert.equal(await page.shown("#leave-network"), false);
  const room = "#near-list button:nth-child(1)";
  await page.tap(room);
  await page.type("#join-password", "secret");
  await page.tap("#show-password");
  assert.equal(await page.run(() => $("join-password").type), "text");
  await page.tap("#cancel-join");
  await page.until("the password is gone", () => $("join-password").value === "");
  for (const [password, words] of [
    ["password", "The Pi could not join The Rehearsal Room. Check the password, or go closer."],
    ["12345678", "The Pi has joined The Rehearsal Room. On that network, open http://192.0.2.17"],
  ]) {
    await page.tap(room);
    await page.type("#join-password", password);
    await page.tap("#join .go");
    await page.until("it tries", () => $("wifi-status").textContent.startsWith("The Pi is joining"));
    assert.match(await page.run(() => wayBack), /come back in a minute, join Firewalker/);
    await page.run(() => openWifi());
    assert.equal(await page.text("#wifi-status"), words);
    assert.equal(await page.run(() => wayBack), null, "it is over");
  }
  assert.equal(await page.text(`${room} .what`), "Joined");
  await page.tap("#look-near");
  await page.until("it looks", () => $("wifi-status").textContent.startsWith("The Pi is looking"));
  await page.tap("#near-list button:nth-child(2)");
  assert.equal(await page.shown("#join-password"), false, "an open one has none");
  await page.tap("#cancel-join");
  assert.equal(await page.text("#leave-network"), "Leave The Rehearsal Room");
  await page.tap("#leave-network");
  assert.match(await page.text("#change-wifi-text"), /forgets its password.* has to join Firewalker\./);
  await page.tap("#confirm-wifi");
  await page.until("it leaves", () => $("wifi-status").textContent.startsWith("The Pi is leaving"));
  await page.run(() => openWifi());
  assert.equal(await page.shown("#leave-network"), false);
  await page.tap("[data-network=home]");
  assert.match(await page.text("#change-wifi-text"), /its own Wi-Fi comes back/);
  assert.match(await page.text("#wifi-note"), /Join Firewalker in your phone.*Open http:\/\/127/s);
  await page.tap("#confirm-wifi");
  await page.until("it changes back", () => $("wifi-status").textContent.startsWith("The Pi changes to Home."));
});

test("a server that cannot change its Wi-Fi says so", async () => {
  await enter();
  await visit("wifi");
  const says = (answer, status = 200) => page.run(async (body, code) => {
    const real = window.fetch;
    window.fetch = (address, options) => (address === "/wifi"
      ? Promise.resolve(new Response(JSON.stringify(body), { status: code })) : real(address, options));
    await openWifi();
    window.fetch = real;
    return [$("wifi-status").textContent, $("networks").hidden];
  }, answer, status);
  const none = { now: null, home: null, own: null, no_home: false, near: [] };
  assert.deepEqual(await says(none), ["This only works on a Raspberry Pi that has its own Wi-Fi. The manual says how.",
    true]);
  assert.deepEqual(await says(null, 500), ["The server does not answer. Trying again…", true]);
  assert.deepEqual(await says({ ...none, own: "Mine" }), ["The Pi is not on a Wi-Fi network now.", false]);
  assert.deepEqual(await says({ ...none, now: "own", home: "Ours", own: "Mine", no_home: true }),
    ["Ours was not found. The Pi is on Mine.", false]);
  assert.deepEqual(await texts("#near-list"), ["No network was found. Look again."]);
  // While the Pi is at it, what was said before stays.
  const busy = { ...none, now: "own", own: "Mine", busy: true };
  assert.equal((await says(busy))[0], "Ours was not found. The Pi is on Mine.");
  await page.run(() => write("wifi-status", ""));
  assert.equal((await says(busy))[0], "The Pi is changing its Wi-Fi…");
  await page.run(async () => {
    const real = window.fetch;
    window.fetch = async () => new Response(JSON.stringify({ problem: "It cannot." }), { status: 422 });
    await tellWifi({ to: "own" }, "");
    window.fetch = real;
  });
  assert.match(await page.text("#message"), /It cannot/);
  await page.run(async () => {
    const real = window.fetch;
    window.fetch = async () => { throw new TypeError("no network"); };
    await tellWifi({ to: "look" }, "");
    window.fetch = real;
  });
  assert.match(await page.text("#message"), /server did not answer/);
  // A network can have a long name without a space.
  const long = "W".repeat(32);
  await says({ ...none, now: "own", own: "Mine", joined: long, near: [{ name: long, signal: 70, lock: "password" }] });
  assert.equal(await page.run(() => [...$("wifi").querySelectorAll("*")]
    .some((part) => part.getBoundingClientRect().right > innerWidth)), false);
  // An answer that comes after somebody has gone on changes nothing.
  await page.run(() => write("wifi-status", "As it was"));
  await page.run(async () => {
    const asked = openWifi();
    openPage("look");
    await asked;
  });
  assert.equal(await page.run(() => $("wifi-status").textContent), "As it was");
});

test("a look for firmware that fails is explained", async () => {
  await enter();
  await visit("firmware");
  assert.equal(await check({ problem: "Line 6 is away." }), "");
  assert.equal(await page.text("#message"), "Line 6 is away.");
  assert.equal(await check(null), "");
  assert.match(await page.text("#message"), /did not answer/);
});

test("offline, the newest firmware can be looked up all the same", async () => {
  await page.open(server.address);
  await page.tap("#go-offline");
  await visit("firmware");
  assert.match(await page.text("#firmware-now"), /^Connect to the pedal/);
  assert.equal(await check({ version: "4.0.0", released: null }), "The newest is 4.0.0.");
  assert.equal(await page.shown("#firmware-steps"), false);
});

/* ---------- Everywhere ---------- */

/** Stand in for the server and a real pedal, with a file that was exported or made by HX Edit. */
const enterWithFiles = async (more = {}) => {
  await page.before(() => {
    const ask = window.fetch;
    window.sent = [];
    window.saved = [];
    window.fetch = async (path, options) => {
      if (!/^\/(presets\/|setlist|files)/.test(path)) return ask(path, options);
      window.sent.push([path, options?.method ?? "GET", options?.body?.name ?? null]);
      if (window.answer == null) throw new TypeError("no answer");
      return new Response(window.answer);
    };
    // Files are let go of after a minute. That is too long to wait here.
    const wait = window.setTimeout;
    window.setTimeout = (what, ms) => wait(what, ms === 60000 ? 0 : ms);
    const revoke = URL.revokeObjectURL;
    window.freed = 0;
    URL.revokeObjectURL = (address) => { window.freed += 1; revoke.call(URL, address); };
    HTMLAnchorElement.prototype.click = function keep() { window.saved.push(this.download); };
  });
  await enter();
  await page.intercept();
  await page.tell({ backups: NONE, ...more });
};
const answerWith = (answer) => page.run((a) => { window.answer = a; }, answer);
const pick = (name) => page.run((n) => {
  const files = new DataTransfer();
  files.items.add(new File(["{}"], n));
  $("import-file").files = files.files;
  $("import-file").dispatchEvent(new Event("change"));
}, name);
const inFile = (name, more = {}) => ({
  name, is_empty: false, is_exact: true, blocks: [{ name: "Minotaur", based_on: "Klon Centaur" }], notes: [], ...more,
});

test("a preset and the setlist are exported", async () => {
  await enterWithFiles();
  await visit("files");
  assert.deepEqual(await texts("#menu [aria-current]"), ["Settings"]);
  assert.equal(await page.run(() => $("export-preset").value), "0", "the one that is playing");
  await answerWith('{"data":{}}');
  await page.choose("#export-preset", "1");
  await page.tap("#export-one");
  await page.until("saved", () => window.saved.length === 1);
  assert.match(await page.text("#export-status"), /^01B Brick House\.hlx is ready\./);
  await page.until("the file is let go of", () => window.freed === 1);
  await answerWith('   {"schema":"L6Setlist"}');
  await page.tap("#export-all");
  await page.until("saved", () => window.saved.length === 2);
  assert.deepEqual(await page.run(() => window.saved), ["01B Brick House.hlx", "HX Stomp XL setlist.hls"]);
  assert.deepEqual((await page.run(() => window.sent)).map(([path]) => path), ["/presets/1", "/setlist"]);

  await page.tell({ backups: { ...NONE, restoring: 5 } });
  assert.equal(await page.run(() => $("export-one").disabled && $("export-all").disabled), true);
});

test("an export that fails is explained", async () => {
  await enterWithFiles();
  await visit("files");
  for (const [answer, words] of [
    [null, "The server did not answer. Try again."],
    ['  {"problem":"The pedal is not connected."}', "The pedal is not connected."],
    ['  {"data', "The server did not send all of it. Try again."],
  ]) {
    await answerWith(answer);
    await page.tap("#export-all");
    await page.until(words, (w) => $("message").textContent === w && !$("export-all").disabled, words);
  }
  assert.deepEqual(await page.run(() => window.saved), []);
  assert.equal(await page.text("#export-status"), "");
});

test("a preset is imported into a slot of choice", async () => {
  await enterWithFiles();
  await visit("files");
  assert.equal(await page.shown("#import-found"), false);
  await page.tap("#choose-file");
  await page.run(() => $("import-file").dispatchEvent(new Event("change"))); // nothing was chosen
  assert.deepEqual(await page.run(() => window.sent), []);
  await pick("mine.hlx");
  await answerWith('{"problem":"This is not a preset (.hlx) or setlist (.hls) file."}');
  await pick("cat.jpg");
  await page.until("refused", () => $("message").textContent.startsWith("This is not a preset"));
  assert.equal(await page.shown("#import-found"), false);
  await answerWith(JSON.stringify({ id: 7, name: "Mine", is_setlist: false, presets: [inFile("Mine")] }));
  await pick("mine.hlx");
  await page.until("read", () => $("import-found").checkVisibility());
  assert.equal(await page.text("#import-name"), "mine.hlx");
  assert.match(await page.text("#import-note"), /^Everything comes back/);
  assert.equal(await page.shown("#import-all"), false, "there is only one");
  assert.match(await page.text("#import-list"), /Mine\s+Klon Centaur/);

  await page.tap("[data-import='0']");
  assert.equal(await page.text("#place-title"), "Import Mine?");
  const suggested = await page.run(() => presets[$("place-slot").value].name);
  assert.equal(suggested, "New Preset", "nobody uses that slot");
  await page.tap("#cancel-place");
  assert.deepEqual(await page.asked(), []);
  await page.run(() => {
    window.before = presets;
    presets = presets.map((p) => ({ ...p, name: "Taken", unused: false }));
  });
  await page.tap("[data-import='0']");
  assert.equal(await page.run(() => $("place-slot").value), "0", "no slot is unused, so the one that is playing");
  await page.tap("#cancel-place");
  await page.run(() => { presets = window.before; });
  await page.tell({ backups: NONE, edited: true });
  await page.tap("[data-import='0']");
  assert.doesNotMatch(await page.text("#place-text"), /unsaved/);
  await page.choose("#place-slot", "0");
  assert.match(await page.text("#place-text"), /^This replaces “Glass Morning” in 01A\..*unsaved changes/);
  // A sound that nobody named is one too.
  const sound = await page.run(() => {
    const before = presets;
    presets = presets.map((p) => (p.index ? p : { ...p, name: "New Preset", unused: false }));
    tellWhere();
    const words = $("place-text").textContent;
    presets = before;
    tellWhere();
    return words;
  });
  assert.match(sound, /^This replaces “New Preset” with a sound in it in 01A\./);
  // Another phone saves something else there while the question is open.
  const call = (name) => page.run((to) => { presets = presets.map((p) => (p.index ? p : { ...p, name: to })); }, name);
  await call("Mine");
  await page.tap("#confirm-place");
  assert.match(await page.text("#message"), /changed meanwhile/);
  assert.match(await page.text("#place-text"), /^This replaces “Mine” in 01A\./);
  assert.deepEqual(await page.asked(), []);
  await call("Glass Morning");
  await page.tap("#confirm-place");
  assert.match(await page.text("#place-text"), /^This replaces “Glass Morning”/);
  await page.tap("#confirm-place");
  assert.deepEqual(await page.asked(), [{ type: "import", file: 7, preset: 0, slot: 0, discard: true }]);

  await page.tell({ backups: { ...NONE, restoring: 30 } });
  assert.match(await page.text("#import-status"), /^Writing to the pedal… 30%/);
  assert.equal(await page.run(() => document.querySelector("[data-import='0']").disabled), true);
  await page.tell({ backups: { ...NONE, restored: "1 preset was imported and checked." } });
  assert.equal(await page.text("#import-status"), "1 preset was imported and checked.");
});

test("a setlist by HX Edit is imported whole, after saying what is lost", async () => {
  await enterWithFiles({ edited: true, preset: 5 });
  await visit("files");
  const presets = [
    inFile("One", { is_exact: false, notes: ["It has two paths. Check where they split and join."] }),
    inFile("New Preset", { is_empty: true, blocks: [] }),
    inFile("Three", { blocks: [] }),
  ];
  await answerWith(JSON.stringify({ id: 8, name: "Live", is_setlist: true, presets }));
  await pick("live.hls");
  await page.until("read", () => $("import-found").checkVisibility());
  assert.equal(await page.text("#import-name"), "live.hls: 3 slots");
  assert.match(await page.text("#import-note"), /not\s+snapshots, footswitches/);
  const list = await page.text("#import-list");
  assert.match(list, /two paths/);
  assert.match(list, /No blocks/);
  assert.equal(await count("#import-list .stored"), 2, "an empty slot is not listed");
  await page.tap("#import-all");
  assert.equal(await page.shown("#place-slot"), false);
  assert.match(await page.text("#place-text"), /^Every slot from 01A to 01C .*emptied\..*Backups\..*unsaved changes/);
  await page.tap("#confirm-place");
  assert.deepEqual(await page.asked(), [{ type: "import", file: 8, preset: null, slot: null, discard: true }]);
});

test("files need a real pedal that may be changed", async () => {
  await enter();
  await visit("files");
  assert.equal(await page.text("#export-status"), "Exporting needs a real pedal.");
  assert.equal(await page.shown("#export-one"), false);
  await visit("files");
  assert.equal(await page.text("#import-status"), "Importing needs a real pedal.");
  assert.equal(await page.shown("#choose-file"), false);
  await page.tell({ backups: NONE, read_only: true });
  assert.match(await page.text("#import-status"), /only looks at the pedal/);
  assert.equal(await page.shown("#choose-file"), false);
  await visit("files");
  assert.equal(await page.text("#export-status"), "");
  assert.equal(await page.shown("#export-one"), true, "looking is enough for that");
});

const menus = () => page.run(() => [...document.querySelectorAll("#settings-list label")]
  .filter((label) => label.checkVisibility())
  .map((label) => [label.firstChild.textContent, label.querySelector("select").selectedOptions[0].text]));

test("device settings are shown and changed", async () => {
  await enter();
  await visit("settings");
  assert.deepEqual(await texts("#menu [aria-current]"), ["Settings"]);
  await page.until("they arrive", () => document.querySelectorAll("#settings-list select").length);
  assert.deepEqual(await menus(), [
    ["EXP/FS Tip", "EXP 1"], ["EXP/FS Ring", "FS5"], ["Tap Function", "Tap/Tuner"],
    ["FS7 Function", "All Bypass"], ["FS8 Function", "Toggle EXP"],
  ]);
  await page.choose("[data-setting='130']", "6");
  await page.until("changed", () => state.settings[130] === 6);
  assert.equal((await state()).settings[130], 6, "for everyone");
  // The pedal's own menu was used. Opening the page again shows that.
  await page.intercept();
  await visit("system");
  await visit("settings");
  assert.deepEqual(await page.asked(), [{ type: "read_settings" }]);
  await page.choose("[data-setting='95']", "1");
  assert.deepEqual((await page.asked()).at(-1), { type: "set_setting", setting: 95, value: 1 });
  await page.run(() => show({ type: "error", message: "The pedal did not take that setting." }));
  assert.equal(await page.run(() => document.querySelector("[data-setting='95']").value), "0", "it goes back");
});

test("device settings that cannot be changed say why", async () => {
  await enter();
  await visit("settings");
  await page.until("they arrive", () => document.querySelectorAll("#settings-list select").length);
  const isLocked = () => page.run(
    () => [...document.querySelectorAll("#settings-list select")].every((select) => select.disabled),
  );
  assert.equal(await isLocked(), false);
  await page.tell({ read_only: true });
  assert.match(await page.text("#settings-status"), /only looks at the pedal/);
  assert.equal(await isLocked(), true);
  await page.tell({ read_only: false, backups: { ...NONE, restoring: 5 } });
  assert.equal(await isLocked(), true);
  await page.tell({ backups: NONE, settings: { 95: 1 } });
  assert.deepEqual(await menus(), [["EXP/FS Tip", "FS4"]], "only what this pedal has");
  await page.tell({ settings: {} });
  assert.match(await page.text("#settings-status"), /did not say how it is set up/);
  await page.run(() => toStart());
  await page.tap("#go-offline");
  await visit("settings");
  assert.match(await page.text("#settings-status"), /^The pedal keeps these/);
  assert.deepEqual(await menus(), []);
});

test("device settings that cannot be loaded are explained", async () => {
  await page.before(() => {
    const ask = window.fetch;
    window.fetch = (path, ...rest) =>
      (path === "/settings" ? Promise.reject(new TypeError("gone")) : ask(path, ...rest));
  });
  await enter();
  await visit("settings");
  await page.until("explained", () => $("settings-status").textContent.startsWith("The settings could not be loaded."));
});

test("the page finds the server again", async () => {
  await enter("#presets");
  await page.goTo("sound");
  await page.tap("#tempo .slider");
  await page.run(() => { $("save").showModal(); });
  page.offline = true;
  await server.stop();
  await page.until("it says so", () => !$("link").hidden && $("app").inert);
  assert.match(await page.text("#link"), /^Reconnecting/);
  await page.until("the start page", () => !$("start").hidden && $("app").hidden && $("bottom-bar").hidden);
  assert.equal(await page.text("#usb"), "Lost the server. Reconnecting…");
  assert.equal(await page.shown("#link"), false);
  await page.still();
  assert.equal(await page.shown("#save"), false, "no question is left over it");
  assert.equal(await page.run(() => $("proceed").disabled), true);
  await page.run(() => { left.at = Date.now(); }); // the computer that runs this may be slow
  server = await startServer({ port: server.port });
  await page.until("back by itself", () => started && !$("sound").hidden);
  assert.equal(await page.run(() => $("app").inert), false);
  // A phone that was asleep can have a connection that only looks fine.
  await page.run(() => { window.old = socket; lastHeard = 0; document.dispatchEvent(new Event("visibilitychange")); });
  await page.until("a fresh one", () => socket !== window.old && isOnline && socket.readyState === 1);
  assert.equal(await page.shown("#app"), true, "too short to go back to the start");
  // Deaf, or the next tick would show that it is alive.
  await page.run(() => { window.old = socket; socket.onmessage = null; lastHeard = 0; });
  await page.until("without waking up, too", () => socket !== window.old && isOnline && socket.readyState === 1);
  assert.equal(await page.shown("#app"), true);
});

test("what is refused while the server is quiet leaves alone what it was asked before", async () => {
  await enter();
  await page.tap(`${card(0)} .switch`);
  await page.until("edited", () => state.edited);
  await page.tap("#next");
  await page.run(() => {
    window.hear = socket.onmessage;
    window.missed = [];
    socket.onmessage = (event) => window.missed.push(event);
  });
  await page.tap("#save-first");
  await page.until("it waits for the server", () => isLate());
  // Each of these notes what it waits for, and would put that in place of what is still to come.
  await page.run(() => {
    window.sent = [];
    socket.send = (words) => window.sent.push(words);
    const press = (id) => $(id).onclick();
    const give = (id) => $(id).onsubmit(new Event("submit", { cancelable: true }));
    const notes = ["undo", "redo", "compare", "lose", "save-first", "confirm-save", "bring-back", "surprise"];
    for (const id of notes) press(id);
    for (const id of ["note-form", "save-as-form"]) give(id);
    askForName(null);
    give("name-setlist-form");
    differenceOf = async () => []; // it is made up
    const version = versionRow(presets[0], { id: "1", taken: 1, name: "One" });
    $("versions").append(version);
    $("versions").showModal();
    version.onclick();
    swapAmp(state.blocks[0], 1);
    add({ model: 1, cab: null }, "One");
    toggleTrack(1);
    load(3);
    give("keep-block-form");
    askToMove(0, 1);
    press("confirm-move");
  });
  await page.until("the question about a version", () => $("restore").open);
  await page.run(() => $("hear-version").onclick());
  // A question that an earlier answer may still need, and the one that is asked again now.
  await page.run(() => {
    named = () => {};
    send({ type: "back_up" }, () => { window.isBack = true; });
  });
  assert.deepEqual(await page.run(() => window.sent), []);
  assert.equal(await page.run(() => $("name-setlist").open), true, "a question stays, to answer it again");
  const left = await page.run(() => [window.isBack, Boolean(named), waitingFor, moveAsked]);
  assert.deepEqual(left, [true, true, null, null]);
  assert.match(await page.text("#message"), /^The server is not answering right now/);
  await page.run(() => {
    delete socket.send;
    named = null;
    for (const id of ["restore", "versions", "name-setlist", "move"]) $(id).close();
    socket.onmessage = window.hear;
    for (const event of window.missed) window.hear(event);
  });
  await page.until("it saved, and went on", () => state.preset === 1 && !state.edited);
  assert.equal(await page.run(() => saving), false);
});

test("a server that goes quiet is noticed soon", async () => {
  await enter();
  await page.run(() => { window.hear = socket.onmessage; socket.onmessage = null; });
  await page.until("it says so", () => !$("link").hidden);
  assert.equal(await page.text("#link"), "Waiting for the server…");
  assert.equal(await page.run(() => $("app").inert), false, "it may be over at once");
  // What is tapped now would be done much later, when nobody expects it any more.
  assert.equal(await page.run(() => $("app").classList.contains("late")), true);
  await page.run(() => { window.sent = []; socket.send = (words) => window.sent.push(words); });
  await page.tap(".snapshots button:nth-child(2)");
  assert.match(await page.text("#message"), /^The server is not answering right now, so this was not done/);
  assert.deepEqual(await page.run(() => window.sent), []);
  await page.run(() => send({ type: "pause_track" }));
  assert.match((await page.run(() => { delete socket.send; return window.sent; })).join(), /pause_track/,
    "stopping is right at any time");
  await page.run(() => { socket.onmessage = window.hear; });
  await page.until("it is back", () => $("link").hidden);
  assert.equal(await page.run(() => $("app").classList.contains("late")), false);
  // Some seconds in a pocket are no silence.
  assert.equal(await page.run(() => {
    lastHeard = Date.now() - 2 * QUIET;
    document.dispatchEvent(new Event("visibilitychange"));
    drawConnection();
    return $("link").hidden;
  }), true);
  // Out of sight, a phone hears nothing, and that is no reason to connect again.
  await page.run(() => {
    window.old = socket;
    Object.defineProperty(document, "hidden", { value: true, configurable: true });
    lastHeard = 0;
    socket.onmessage = null;
  });
  await page.run(() => new Promise((done) => { setTimeout(done, 1200); }));
  assert.equal(await page.run(() => socket === window.old && $("link").hidden), true);
});

/** Stand in for the phone's own way to keep the screen on. */
const lamp = (canStayOn) => page.before(canStayOn ? () => {
  window.lamps = [];
  Object.defineProperty(navigator, "wakeLock", { value: { request: async () => {
    if (window.isFlat) throw new Error("The battery is low.");
    const lock = { released: false, release() { this.released = true; } };
    window.lamps.push(lock);
    return lock;
  } } });
} : () => Object.defineProperty(navigator, "wakeLock", { value: undefined }));
const lit = () => page.run(() => window.lamps.map((lock) => !lock.released));

test("the screen stays on while playing", async () => {
  await lamp(true);
  await enter();
  await page.until("it is on", () => window.lamps.length === 1);
  await visit("look");
  assert.deepEqual(await lit(), [false], "only on the Live page");
  await page.tap("#stay-awake");
  assert.equal(await page.text("#awake-state"), "Off");
  await visit("sound");
  await page.still();
  assert.deepEqual(await lit(), [false], "it was switched off");
  await visit("look");
  await page.tap("#stay-awake");
  assert.equal(await page.run(() => $("stay-awake").ariaChecked), "true");

  // The phone can say no, or let go of it. The next news tries again.
  await page.run(() => { window.isFlat = true; });
  await visit("sound");
  await page.still();
  await page.run(() => { window.isFlat = false; });
  await page.until("it is on again, though nothing has changed", () => window.lamps.length === 2);
  await page.run(() => { window.lamps[1].released = true; });
  await page.until("and once more", () => window.lamps.length === 3);

  // Somebody can leave before the phone has answered.
  await page.run(() => { window.lamps[2].released = true; keepAwake(); openPage("gear"); });
  await page.until("not for long", () => window.lamps.length === 4 && window.lamps[3].released);
});

test("a phone that cannot keep the screen on says why", async () => {
  await lamp(false);
  await enter("#look");
  assert.equal(await page.run(() => $("stay-awake").disabled), true);
  assert.equal(await page.text("#awake-summary"), "Only works at an address that starts with https.");
});

test("an old bookmark of a page still leads somewhere", async () => {
  await enter();
  await page.run(() => { location.hash = "#import"; });
  await page.until("where importing is now", () => !$("files").hidden);
});

test("the start page says how long the system has been up, each time it is shown", async () => {
  await page.before(() => {
    const ask = window.fetch;
    window.uptime = 273_900;
    window.fetch = (path, options) => (path === "/uptime"
      ? Promise.resolve(Response.json(window.uptime))
      : ask(path, options));
  });
  await page.open(server.address);
  await page.until("the uptime", () => $("uptime").textContent === "System up for 3 days, 4 hours");
  assert.equal(await page.shown("#uptime"), true);
  for (const [seconds, words] of [
    [59, "less than a minute"], [60, "1 minute"], [3_600, "1 hour"], [7_380, "2 hours, 3 minutes"],
    [86_400 + 120, "1 day"], [90_061, "1 day, 1 hour"],
  ]) {
    await page.run((now) => { window.uptime = now; toStart(); }, seconds);
    await page.until(words, (said) => $("uptime").textContent === `System up for ${said}`, words);
  }
  await page.run(() => { window.uptime = null; toStart(); });
  await page.until("nothing, where nobody knows", () => $("uptime").hidden);
  // The server was away, and nobody touched the page meanwhile.
  await page.run(() => { window.uptime = 60; socket.close(); });
  await page.until("the uptime again", () => !$("uptime").hidden && $("uptime").textContent.endsWith("for 1 minute"));
});

/** Let the server answer this when it is asked what was used, or for everything else about the computer. */
const tellUsage = (told, path = "/usage/day") => page.run((answer, about) => {
  window.realFetch ??= window.fetch;
  const now = answer.samples?.at(-1)?.slice(0, 6) ?? null;
  (window.answers ??= {})[about] = answer.samples ? { now, ...answer } : answer;
  window.fetch = (address, options) => {
    if (!(address in window.answers)) return window.realFetch(address, options);
    const found = window.answers[address];
    return found === "away" ? Promise.reject(new TypeError("away")) : Promise.resolve(Response.json(found));
  };
}, told, path);
/** What a page about usage says of each line, and how many points that has. */
const trends = () => page.run(() => [...document.querySelectorAll("#trends .trend")].map((trend) => [
  ...[...trend.querySelectorAll("figcaption, .trend-top, .trend-from")].map((node) => node.textContent),
  (trend.querySelector("path").getAttribute("d") ?? "").split("L").length - 1,
]));

test("a page shows how much of the processor and the memory was in use", async () => {
  await enter();
  await tellUsage({
    cores: 4, memory: 905.6, with_helpers: true,
    samples: [
      [7200, 40.2, 61, 31.5, 402.2, null], [3500, 0, 6, 12, 180, null],
      [600, 3.4, 12.3, 14.2, 201, null], [30, 1.2, 9.9, 14, 199, null],
    ],
  });
  await visit("system");
  await page.tap("#open-usage");
  await page.until("the lines", () => $("trends").checkVisibility());
  assert.equal(await page.run(() => document.title), "Processor and memory – Firewalker");
  assert.equal(await page.run(() => $("menu-system").ariaCurrent), "page");
  assert.deepEqual(await trends(), [
    ["App: 1.2% Highest: 3.4%", "5%", "1 hour ago", 3],
    ["Whole computer: 9.9% Highest: 12%", "20%", "1 hour ago", 3],
    ["App: 14 MB Highest: 14.2 MB", "20 MB", "1 hour ago", 3],
    ["Whole computer: 199 MB Highest: 201 MB", "906 MB", "1 hour ago", 3],
  ]);
  // 3.4 of 5% is 32% from the top, and ten minutes ago a sixth from the right.
  assert.match(await page.run(() => document.querySelector(".trend path").getAttribute("d")), /M833 32\.0L833 32\.0/);
  assert.match(await page.text("#usage-cores"), /all 4 cores were busy, and one of them is 25%/);
  assert.match(await page.text("#usage-memory"), /How much of the 906 MB was in use/);
  assert.match(await page.text("#usage-helpers"), /includes/);
  await page.tap("#spans [data-span='day']");
  assert.deepEqual((await trends())[0], ["App: 1.2% Highest: 40%", "50%", "24 hours ago", 4]);
  const pressed = await page.run(() => spans.map((button) => button.ariaPressed));
  assert.deepEqual(pressed, ["false", "true", "false", "false"]);
  await page.tap("#spans [data-span='hour']");
});

test("a week and a month are averages, with the highest of each as a thin line", async () => {
  // What the server really sends: its own tests compare with the same file.
  const { day, week } = JSON.parse(readFileSync(new URL("usage.json", import.meta.url), "utf8"));
  await enter();
  await tellUsage(day);
  await tellUsage(week, "/usage/week");
  await tellUsage("away", "/usage/month");
  await visit("system");
  await page.tap("#open-usage");
  await page.until("the lines", () => $("trends").checkVisibility());
  assert.deepEqual((await trends())[0], ["App: 1% Highest: 1%", "1%", "1 hour ago", 2]);
  assert.equal(await page.text("#temperature figcaption b"), "125 °F");
  assert.equal(await page.shown("#usage-highest"), false);
  await page.tap("#spans [data-span='week']");
  await page.until("the week", () => document.querySelector(".trend-from").textContent === "7 days ago");
  assert.deepEqual((await trends())[0], ["App: 1% Highest: 9%", "10%", "7 days ago", 2]);
  const lines = () => page.run(() => [...document.querySelectorAll("#trends .trend:first-of-type path")]
    .map((path) => path.getAttribute("d")));
  assert.deepEqual(await lines(),
    ["M988 90.0L988 90.0M1000 90.0L1000 90.0", "M988 10.0L988 10.0M1000 80.0L1000 80.0"]);
  assert.match(await page.text("#usage-cores"), /^The average of each 10 minutes\./);
  assert.equal(await page.text("#usage-highest"), "The thin line is the highest minute in each 10 minutes.");
  // What is there stays until there is something else, and says what it is.
  await page.tap("#spans [data-span='month']");
  await page.until("that it is away", () => $("usage-status").textContent.startsWith("The server does not answer."));
  assert.equal((await trends())[0][2], "7 days ago");
  await tellUsage(week, "/usage/month");
  await page.run(() => openUsage());
  assert.equal((await trends())[0][2], "30 days ago");
  assert.match(await page.text("#usage-cores"), /^The average of each hour\./);
  // Back to minutes, without the thin line. An answer for what is no longer wanted is not drawn.
  await page.run(async () => {
    const asked = openUsage();
    document.querySelector("#spans [data-span='day']").click();
    await asked;
  });
  await page.until("the day", () => document.querySelector(".trend-from").textContent === "24 hours ago");
  assert.equal((await lines())[1], "");
  assert.equal(await page.shown("#usage-highest"), false);
  await page.tap("#spans [data-span='hour']");
});

test("a restart leaves a gap, and what is drawn stays when an answer gets lost", async () => {
  await enter();
  const told = { cores: 4, memory: 906, with_helpers: true };
  const at = (ago) => [ago, 10, 10, 10, 10, null];
  await tellUsage({ ...told, samples: [900, 840, 780, 120, 60, 0].map(at) });
  await visit("system");
  await page.tap("#open-usage");
  await page.until("the lines", () => $("trends").checkVisibility());
  const line = () => page.run(() => document.querySelector(".trend path").getAttribute("d"));
  assert.equal((await line()).match(/[ML]\d+/g).join(" "), "M750 L767 L783 L783 M967 L983 L1000 L1000");
  await tellUsage("away");
  await page.run(() => openUsage());
  await page.until("that it is away", () => $("usage-status").textContent.startsWith("The server does not answer."));
  assert.equal(await page.shown("#trends"), true);
  assert.equal(await page.text(".trend-now"), "10%");
  await page.tap("#spans [data-span='day']");
  await page.tap("#spans [data-span='hour']");
  assert.match(await page.text("#usage-status"), /^The server does not answer/, "a tap does not change that");
  // The longer it is away, the less is known about now.
  await page.run(() => { usage.came -= 600_000; return openUsage(); });
  assert.equal(await page.text(".trend-now"), "not known");
  assert.match(await line(), /L833 [\d.]+$/);
  await tellUsage({ ...told, samples: [at(0)] });
  await page.run(() => openUsage());
  assert.equal(await page.text("#usage-status"), "");
  assert.equal(await page.text(".trend-now"), "10%");
});

const resources = {
  cores: [12.5, 3, 0, 100], clock: { now: 600, limit: 600, highest: 1200 }, lacks_power: false,
  memory: { used: 199.2, spare: 512, free: 194.4, swap_used: 10, swap: 200 },
  room: { used: 6.5 * 1024 ** 3, free: 21 * 1024 ** 3 },
  disk: { in: 0, out: 2048, all_in: 900 * 1024 ** 2, all_out: 1.5 * 1024 ** 3 },
  network: { in: 300, out: 12_288, all_in: 0, all_out: 5 * 1024 ** 2 },
  up: 90_061, app_up: 60,
};
const facts = () => page.run(() => [...document.querySelectorAll("#facts [data-fact]")]
  .filter((row) => row.checkVisibility()).map((row) => row.textContent));

test("everything about the computer is there for whoever wants it", async () => {
  await enter();
  const samples = [[60, 1, 2, 3, 4, 61.2], [1, 1, 2, 3, 4, 51.5]];
  await tellUsage({ cores: 4, memory: 906, with_helpers: true, samples });
  await tellUsage(resources, "/resources");
  await visit("system");
  await page.tap("#open-usage");
  await page.until("the lines", () => $("trends").checkVisibility());
  assert.equal(await page.shown("#resources"), false, "only for whoever wants it");
  assert.equal(await page.run(() => $("all-resources").ariaChecked), "false");
  await page.tap("#all-resources");
  await page.until("everything", () => $("facts").textContent.includes("MHz"));
  assert.equal(await page.run(() => $("all-resources").ariaChecked), "true");
  // 124.7 of 200 degrees is 38% from the top.
  assert.equal(await page.text("#temperature .trend-top"), "200 °F");
  assert.match(await page.run(() => document.querySelector("#temperature path").getAttribute("d")), /L1000 37\.6$/);
  const temperature = await page.text("#temperature figcaption");
  assert.equal(temperature.replaceAll("\n", " "), "Temperature: 125 °F Highest: 142 °F");
  assert.deepEqual(await facts(), [
    `Each core${await page.run(() => inPercent(12.5))}, 3%, 0%, 100%`,
    "Speed600 MHz", "Limit now600 of 1,200 MHz", "Power supplyEnough",
    "In use199 MB", "Kept in case it is needed again512 MB", "Free194 MB", "Swap in use10 MB of 200 MB",
    "In use6.5 GB", "Free21 GB", "Read0 bytes a second, 900 MB in all", "Written2 kB a second, 1.5 GB in all",
    "Came in300 bytes a second, 0 bytes in all", "Went out12 kB a second, 5 MB in all",
    "Computer1 day, 1 hour", "App1 minute",
  ]);
  await tellUsage("away", "/resources");
  await page.run(() => openResources());
  assert.match(await page.text("#resources-status"), /^The server does not answer/);
  assert.equal((await facts()).length, 16);
  // What the computer does not tell is left out.
  const memory = { ...resources.memory, swap_used: 0, swap: 0 };
  await tellUsage({
    ...resources, memory, clock: { now: 900, limit: 1200, highest: 1200 }, lacks_power: true,
    room: null, disk: null, network: null, up: null,
  }, "/resources");
  await page.run(() => openResources());
  assert.equal(await page.text("#resources-status"), "");
  const left = await facts();
  assert.deepEqual(left.slice(1, 4), ["Speed900 MHz", "Limit now1,200 of 1,200 MHz", "Power supplyToo little"]);
  assert.equal(left.length, 8);
  assert.deepEqual(await page.run(() => [...document.querySelectorAll(".facts h2")]
    .filter((title) => title.checkVisibility()).map((title) => title.textContent)),
  ["Processor now", "Memory now", "Running for"]);
  await tellUsage({ ...resources, clock: null, lacks_power: null }, "/resources");
  await page.run(() => openResources());
  assert.equal((await facts()).length, 13);
  // The choice stays.
  assert.equal(await page.run(() => recall("all-resources")), "yes");
  // Nothing is asked for once nobody looks.
  await page.tap("#all-resources");
  assert.equal(await page.shown("#resources"), false);
  await page.tap("#all-resources");
  await page.run(async () => { const asked = openResources(); openPage("system"); await asked; });
});

test("the page about the processor says why there is nothing to see", async () => {
  await enter();
  await tellUsage({ cores: 0, memory: 0, with_helpers: false, samples: null });
  const says = (words) => page.until(words, (start) => $("usage-status").textContent.startsWith(start), words);
  await visit("system");
  await page.tap("#open-usage");
  await says("This only works when the server is a Raspberry Pi");
  assert.equal(await page.shown("#trends"), false);
  // It goes on by itself after each of these.
  await tellUsage("away");
  await page.run(() => openUsage());
  await says("The server does not answer.");
  await tellUsage({ cores: 1, memory: 500, with_helpers: false, samples: [] });
  await says("Nothing was measured in the last hour. The app has just started");
  assert.equal(await page.shown("#trend-list"), false);
  await tellUsage({ cores: 1, memory: 500, with_helpers: false, samples: [[1, 100, 100, 9, 100, null]] });
  await page.until("the first minute", () => $("trend-list").checkVisibility());
  assert.equal(await page.text("#usage-status"), "");
  assert.equal((await trends())[0][0], "App: 100% Highest: 100%");
  assert.match(await page.text("#usage-cores"), /busy all the time/);
  assert.match(await page.text("#usage-helpers"), /without/);
  // Nothing from the last hour, but what was before can be seen.
  await tellUsage({ cores: 1, memory: 500, with_helpers: false, samples: [[4000, 1, 1, 9, 100, null]] });
  await page.run(() => openUsage());
  await says("Nothing was measured in the last hour.");
  await page.tap("#spans [data-span='day']");
  await page.until("no value", () => document.querySelector(".trend-now").textContent === "not known");
  assert.equal(await page.shown("#trend-list"), true);
  // An answer that comes after the page was left is not drawn, and it does not ask again.
  assert.equal(await page.run(async () => {
    const asked = openUsage();
    usage = null;
    openPage("system");
    await asked;
    return usage;
  }), null);
});

test("the page about the processor fits every screen", async () => {
  await enter();
  await tellUsage({
    cores: 4, memory: 16_000, with_helpers: true,
    samples: Array.from({ length: 1440 }, (_, i) => [(1440 - i) * 60 - 30, 100, 100, 1234.5, 15_999.9, 104.9]),
  });
  await tellUsage({ ...resources, cores: Array(16).fill(100) }, "/resources");
  await visit("system");
  await page.tap("#open-usage");
  await page.until("the lines", () => $("trends").checkVisibility());
  await tellUsage({
    cores: 4, memory: 16_000, with_helpers: true,
    samples: Array.from({ length: 720 }, (_, i) => [(720 - i) * 3600 - 30,
      ...[100, 100, 1234.5, 15_999.9, 104.9, 100, 100, 1234.5, 15_999.9, 104.9]]),
  }, "/usage/month");
  await page.tap("#spans [data-span='month']");
  await page.until("the month", () => document.querySelector(".trend-from").textContent === "30 days ago");
  await page.tap("#all-resources");
  await page.until("everything", () => $("facts").checkVisibility() && $("facts").textContent.includes("MHz"));
  for (const [width, height] of [[320, 568], [393, 852], [852, 393], [820, 1180], [1180, 820]]) {
    await page.size(width, height);
    const wide = await page.run(() => [...document.querySelectorAll("#usage *")]
      .filter((node) => node.getBoundingClientRect().right > innerWidth).length
      + (document.documentElement.scrollWidth > innerWidth));
    assert.equal(wide, 0, `${width}`);
    const gap = await page.run(() => {
      const [first, second] = [...document.querySelectorAll(".trend")].map((trend) => trend.getBoundingClientRect());
      return Math.max(second.top - first.bottom, second.left - first.right);
    });
    assert.equal(gap, 12, `${width}`);
  }
});

test("losing the pedal goes back to the start page", async () => {
  await enter();
  await visit("presets");
  await page.tell({ simulated: false, problem: "Plug the pedal in." });
  assert.equal(await page.shown("#start"), true);
  assert.equal(await page.shown("#app"), false);
  assert.equal(await page.shown("#bottom-bar"), false);
  assert.equal(await page.text("#usb"), "Plug the pedal in.");
  await page.run(() => { left.at -= 2 * STILL_THERE; });
  await page.tell({ simulated: false, problem: null });
  assert.equal(await page.shown("#start"), true, "until somebody goes on");
  await page.tap("#proceed");
  assert.equal(await page.shown("#presets"), true, "where they were");
});

test("after a short loss of the connection, the app is where it was by itself", async () => {
  await enter();
  await openCard(0);
  await page.size(393, 500);
  await page.run(() => scrollTo(0, 200));
  await page.tell({ problem: "Plug the pedal in." });
  assert.equal(await page.shown("#start"), true);
  await page.tell({ problem: null });
  assert.equal(await page.shown("#start"), false);
  assert.equal(await page.shown("#sound"), true);
  assert.equal(await page.run(() => scrollY), 200);
  assert.equal(await page.run(() => document.body.inert), true, "not for a finger that was on its way");
  await page.until("it can be used", () => !document.body.inert);
  assert.equal(await page.run(() => open.has(state.blocks[0].id)), true);
  assert.equal(await page.shown("#message"), false, "nothing to say about it");

  // Not if somebody went there, or had the pedal let go of.
  await page.tell({ problem: "Disconnected.", released: true });
  await page.tell({ problem: null, released: false });
  assert.equal(await page.shown("#start"), true);
  await page.tap("#proceed");
  await page.run(() => toStart());
  await page.tell({ problem: "Plug the pedal in." });
  await page.tell({ problem: null });
  assert.equal(await page.shown("#start"), true);
});

const order = async () => {
  const { blocks } = await state();
  return blocks.toSorted((a, b) => a.lane - b.lane || a.position - b.position).map((b) => b.id);
};

test("a block is moved by tapping where it should go", async () => {
  await enter();
  await openCard(1);
  await page.tap("button[aria-label^='Move Ibanez']");
  assert.match(await page.text("#moving-text"), /^Tap where Ibanez TS808 .* should go\.$/);
  assert.equal(await count("#chain .moving"), 1);
  await page.tap("#cancel-move");
  assert.equal(await page.shown("#moving"), false);
  await page.tap("button[aria-label^='Move Ibanez']");
  await page.tap("#chain .moving");
  assert.deepEqual(await order(), [0, 1, 2, 3, 4, 5, 6], "left where it was");

  await page.tap("button[aria-label^='Move Ibanez']");
  await page.tap("button[aria-label='Move it to where BOSS CE-1 is']");
  await page.until("moved", () => state.edited);
  assert.deepEqual(await order(), [0, 2, 3, 4, 1, 5, 6]);
  assert.equal(await page.shown("#moving"), false);
  assert.match((await texts("#chain .title"))[4], /TS808/);
  await openCard(0);
  await page.tap("button[aria-label^='Move MXR']");
  await page.tap("button[aria-label^='Move it to the free place after']");
  await page.until("moved to the end", () => state.blocks[0].position === 7);
  assert.deepEqual(await order(), [2, 3, 4, 1, 5, 6, 0]);

  // Loading another preset forgets what was to be moved.
  await openCard(2);
  await page.tap(`${card(2)} button[aria-label^='Move']`);
  await page.run(() => send({ type: "select_preset", index: 1, discard: true }));
  await page.until("another preset", () => state.preset === 1);
  assert.equal(await page.shown("#moving"), false);
});

/** Where a block in the row is, by its number. */
const placeOf = (id) => page.run((i) => {
  const box = document.querySelector(`#chain [data-place='${i}']`).getBoundingClientRect();
  return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
}, id);
/** Hold a finger on it until it lifts. */
const pickUp = async (id) => {
  const at = await placeOf(id);
  await page.touch("touchStart", at);
  await page.until("it lifts", () => document.querySelector(".ghost"));
  return at;
};
const slide = async (from, to) => {
  for (let step = 1; step <= 6; step++) {
    await page.touch("touchMove", { x: from.x + (to.x - from.x) * step / 6, y: from.y + (to.y - from.y) * step / 6 });
    await sleep(15);
  }
};
const drop = () => page.touch("touchEnd");
const atRest = async () => {
  await page.until("it is put down", () => !document.querySelector(".ghost, .lifted, .carrying"));
  assert.equal(
    await page.run(() => [...document.querySelectorAll("#chain .block, .piece")].some((n) => n.style.translate)),
    false,
  );
};
/** Where the name on a card is, brought into view first. */
const nameOf = (id) => page.run((i) => {
  const box = document.querySelector(`.piece[data-place='${i}'] .toggle`).getBoundingClientRect();
  return { x: box.x + box.width / 2, y: box.y + 36 };
}, id);
const intoView = (id) => page.run(
  (i) => document.querySelector(`.piece[data-place='${i}']`).scrollIntoView({ block: "center" }),
  id,
);
const pickUpCard = async (id) => {
  const at = await nameOf(id);
  await page.touch("touchStart", at);
  await page.until("it lifts", () => document.querySelector(".pieces.ghost"));
  return at;
};
const enterByTouch = async () => {
  await page.ask("Emulation.setTouchEmulationEnabled", { enabled: true });
  await enter();
};

test("a block is held, dragged and dropped", async () => {
  await enterByTouch();
  const at = await pickUp(0);
  const to = await placeOf(1);
  await slide(at, to);
  assert.equal(await count("#chain .lifted"), 1);
  assert.ok(
    Math.abs((await page.run(() => document.querySelector(".ghost").getBoundingClientRect().x + 54)) - to.x) < 8,
    "it is under the finger",
  );
  await sleep(250);
  assert.ok((await placeOf(1)).x < (await placeOf(0)).x, "the other one has made room");
  assert.equal(await page.run(() => $("chain").scrollLeft), 0, "the row does not scroll along");
  await drop();
  await page.until("moved", () => state.edited);
  assert.deepEqual(await order(), [1, 0, 2, 3, 4, 5, 6]);
  assert.deepEqual(
    (await state()).blocks.map((b) => b.enabled),
    [true, false, true, true, true, true, true],
    "letting go is not a tap",
  );
  await atRest();
  // And back to the left.
  await slide(await pickUp(0), await placeOf(1));
  await sleep(250);
  assert.ok((await placeOf(0)).x < (await placeOf(1)).x);
  await drop();
  await page.until("back", () => state.blocks.find((b) => b.id === 0).position === 0);
  assert.deepEqual(await order(), [0, 1, 2, 3, 4, 5, 6]);
  // A tap still switches it.
  await page.tap("#chain [data-place='1']");
  await page.until("on", () => state.blocks.find((b) => b.id === 1).enabled);
});

test("a swipe scrolls the row and lifts nothing", async () => {
  await enterByTouch();
  const at = await placeOf(1);
  await page.touch("touchStart", at);
  await slide(at, { x: at.x - 150, y: at.y });
  await page.until("scrolled", () => $("chain").scrollLeft > 50);
  await sleep(400);
  assert.equal(await count(".ghost"), 0);
  await drop();
  assert.equal((await state()).edited, false);
});

test("holding a block at the edge scrolls to the rest of the row", async () => {
  await enterByTouch();
  const at = await pickUp(1);
  await slide(at, { x: 370, y: at.y });
  await page.until(
    "the end is there",
    () => $("chain").scrollLeft + $("chain").clientWidth >= $("chain").scrollWidth - 2,
  );
  await drop();
  await page.until("moved to the free place", () => state.blocks.find((b) => b.id === 1).position === 7);
  await atRest();
  // The other way.
  const there = await pickUp(1);
  await slide(there, { x: 5, y: there.y });
  await page.until("the start is there", () => $("chain").scrollLeft === 0);
  await drop();
  await page.until("first", () => state.blocks.find((b) => b.id === 1).position === 0);
  assert.equal((await order())[0], 1);
});

test("a drag can be called off", async () => {
  await enterByTouch();
  await page.intercept();
  const far = { x: 200, y: (await placeOf(0)).y + 210 };
  // Let go far away, or where it was.
  await slide(await pickUp(0), far);
  await drop();
  await atRest();
  await pickUp(0);
  await drop();
  await atRest();
  // The phone takes the finger away, as for a call.
  await slide(await pickUp(0), await placeOf(1));
  await page.touch("touchCancel");
  await atRest();
  await slide(await pickUp(0), await placeOf(1));
  await page.key("Escape");
  await atRest();
  await drop();
  // Somebody loads another preset, or the connection goes.
  await slide(await pickUp(0), await placeOf(1));
  await page.tell({ epoch: 70 });
  await atRest();
  await drop();
  await pickUp(0);
  await page.run(() => toStart());
  await atRest();
  await page.touch("touchMove", far); // or it could tap what is under it now
  await drop();
  await page.tap("#proceed");
  // It changes while the finger is still waiting for it to lift.
  await page.touch("touchStart", await placeOf(0));
  await page.tell({ epoch: 71 });
  await sleep(400);
  await atRest();
  await drop();
  assert.deepEqual(await page.asked(), []);
  // Nothing lifts while another one is being moved by tapping, or with view only.
  await openCard(1);
  await page.tap("button[aria-label^='Move Ibanez']");
  await page.touch("touchStart", await placeOf(0));
  await sleep(400);
  await atRest();
  await page.touch("touchCancel");
  await page.tap("#cancel-move");
  await page.tell({ epoch: 72, read_only: true });
  await page.touch("touchStart", await placeOf(0));
  await sleep(400);
  await atRest();
  await drop();
});

test("a dropped block goes back if the pedal does not move it", async () => {
  await enterByTouch();
  await page.intercept();
  for (const answer of ["a refusal", "nothing"]) {
    await slide(await pickUp(0), await placeOf(1));
    await drop();
    const [{ type, block, to }] = await page.asked();
    assert.deepEqual({ type, block, to }, { type: "move_block", block: 0, to: 1 });
    await page.tell({ tempo: 90 });
    await sleep(250);
    assert.ok((await placeOf(1)).x < (await placeOf(0)).x, "it stays where it was put meanwhile");
    assert.equal(await count(".ghost, .lifted"), 0);
    if (answer === "a refusal") await page.run(() => show({ type: "error", message: "The pedal did not move it." }));
    await page.until(`back after ${answer}`, () => !document.querySelector(".carrying"));
    await atRest();
  }
});

test("a mouse drags a block without waiting", async () => {
  await enter();
  const [at, to] = [await placeOf(0), await placeOf(1)];
  await page.mouse("mousePressed", at);
  await page.mouse("mouseMoved", { x: at.x + 4, y: at.y });
  assert.equal(await count(".ghost"), 0, "a click can be a little unsteady");
  await page.mouse("mouseMoved", { x: at.x + 40, y: at.y });
  assert.equal(await count(".ghost"), 1);
  assert.equal(
    await page.run(
      () => ["contextmenu", "dragstart"].some(
        (own) => $("chain").firstChild.dispatchEvent(new Event(own, { bubbles: true, cancelable: true })),
      ),
    ),
    false,
  );
  await page.mouse("mouseMoved", to);
  await page.mouse("mouseReleased", to);
  await page.until("moved", () => state.edited);
  assert.deepEqual((await order()).slice(0, 2), [1, 0]);
  assert.equal(
    await page.run(
      () => $("chain").firstChild.dispatchEvent(new Event("contextmenu", { bubbles: true, cancelable: true })),
    ),
    true,
  );
  // It goes on moving after the block was put down.
  await page.intercept();
  await page.mouse("mousePressed", at);
  await page.mouse("mouseMoved", to);
  await page.mouse("mouseReleased", to);
  await page.mouse("mouseMoved", { x: at.x, y: at.y + 200 });
  await page.mouse("mouseMoved", at);
  await sleep(250);
  assert.ok((await placeOf(0)).x < (await placeOf(1)).x, "the block does not follow");
  assert.equal((await page.asked()).length, 1);
});

test("a card is held, dragged and dropped", async () => {
  await enterByTouch();
  await intoView(1);
  const at = await pickUpCard(0);
  const to = await nameOf(1);
  await slide(at, to);
  assert.equal(await count("#pieces .lifted"), 1);
  assert.ok(
    Math.abs((await page.run(() => document.querySelector(".ghost").getBoundingClientRect().y + 36)) - to.y) < 8,
    "it is under the finger",
  );
  await sleep(250);
  assert.ok((await nameOf(1)).y < (await nameOf(0)).y, "the other one has made room");
  await drop();
  await page.until("moved", () => state.edited);
  assert.deepEqual(await order(), [1, 0, 2, 3, 4, 5, 6]);
  assert.equal(await count(".toggle[aria-expanded=true]"), 0, "letting go is not a tap");
  await atRest();
  assert.match(await page.text(".piece .piece-name"), /TS808/);
  await intoView(1);
  await slide(await pickUpCard(0), await nameOf(1));
  await drop();
  await page.until("back", () => state.blocks.find((b) => b.id === 0).position === 0);
  assert.deepEqual(await order(), [0, 1, 2, 3, 4, 5, 6]);
  await openCard(0);
  assert.equal(await page.shown("#piece-0 .slider"), true, "a tap still opens it");
});

test("a swipe over the cards scrolls the page, and knobs lift nothing", async () => {
  await enterByTouch();
  const at = await nameOf(0);
  await page.touch("touchStart", at);
  await slide(at, { x: at.x, y: at.y - 200 });
  await page.until("scrolled", () => scrollY > 50);
  await sleep(400);
  assert.equal(await count(".ghost"), 0);
  await drop();
  await openCard(0);
  await intoView(0);
  const knob = await page.run(
    () => { const b = document.querySelector("#piece-0 .slider").getBoundingClientRect(); return {
      x: b.x + 100,
      y: b.y + 20,
    }; },
  );
  await page.touch("touchStart", knob);
  await sleep(400);
  assert.equal(await count(".ghost"), 0);
  await drop();
  assert.deepEqual(await order(), [0, 1, 2, 3, 4, 5, 6]);
});

test("holding a card at the edge scrolls to the rest of them", async () => {
  await enterByTouch();
  const last = () => page.run(
    () => $("pieces").getBoundingClientRect().bottom <= $("bottom-bar").getBoundingClientRect().top - 40,
  );
  await intoView(0);
  const at = await pickUpCard(0);
  const bottom = await page.run(() => $("bottom-bar").getBoundingClientRect().top - 6);
  await slide(at, { x: at.x, y: bottom });
  await page.until(
    "the end is there",
    () => $("pieces").getBoundingClientRect().bottom <= $("bottom-bar").getBoundingClientRect().top - 40,
  );
  await sleep(200);
  assert.equal(await last(), true);
  const { y } = await page.run(() => ({ y: scrollY }));
  await sleep(200);
  assert.equal(await page.run(() => scrollY), y, "and no further");
  await drop();
  await page.until("last", () => state.edited);
  assert.equal((await order()).at(-1), 0);
  await atRest();
  // The other way.
  const id = await page.run(() => Number(document.querySelector(".piece:last-child").dataset.place));
  await intoView(id);
  const there = await pickUpCard(id);
  await slide(there, { x: there.x, y: 5 });
  await page.until("the start is there", () => $("pieces").getBoundingClientRect().top >= 0);
  await sleep(200);
  await drop();
  await page.until(
    "first",
    () => {
      const [first] = state.blocks.toSorted((a, b) => a.position - b.position);
      return state.blocks.find((b) => b.id === 0).name === first.name;
    },
  );
  assert.deepEqual(await order(), [0, 1, 2, 3, 4, 5, 6]);
});

test("an open card can be dragged, and goes back if it is not moved", async () => {
  await enterByTouch();
  await page.intercept();
  await openCard(1);
  await page.run(() => scrollTo(0, 200));
  await slide(await pickUpCard(1), await nameOf(0));
  assert.equal(await count(".ghost .slider, .ghost .remove"), 0, "only its name is carried");
  await sleep(250);
  assert.ok((await nameOf(1)).y < (await nameOf(0)).y);
  await drop();
  const [{ type, block, to }] = await page.asked();
  assert.deepEqual({ type, block, to }, { type: "move_block", block: 1, to: 0 });
  await page.tell({ tempo: 90 });
  await sleep(250);
  assert.ok((await nameOf(1)).y < (await nameOf(0)).y, "it stays where it was put meanwhile");
  await page.run(() => show({ type: "error", message: "The pedal did not move it." }));
  await atRest();
  assert.ok((await nameOf(0)).y < (await nameOf(1)).y);
  // Put back where it was, nothing is asked.
  await page.tell({ tempo: 91 });
  await pickUpCard(0);
  await drop();
  await atRest();
  assert.deepEqual(await page.asked(), []);
});

test("a preset is split into two paths, and made one again", async () => {
  await enter();
  const order = () => page.run(() => inOrder().map((b) => [b.based_on ?? b.name, b.lane]));
  const names = (await order()).map(([name]) => name);
  assert.equal(await page.text("#open-paths"), "Split paths…");
  assert.equal(await count(".chain.forked"), 0);
  await page.tap("#open-paths");
  assert.equal(await page.shown("#paths-ends"), false);
  assert.match(await page.text("#paths-text"), /one path/);

  // The third one goes beside the second.
  await page.tap("#paths-blocks button:nth-child(3)");
  assert.match(await page.text("#paths-blocks button:nth-child(3)"), /Path 2/);
  const chosen = () => page.run(() => ["paths-split", "paths-join"].map((id) => $(id).selectedOptions[0].textContent));
  assert.deepEqual(await chosen(), [`After ${names[0]}`, `After ${names[1]}`]);
  assert.ok((await page.text("#paths-text")).includes(`Side by side: ${names[1]}, and on path 2: ${names[2]}.`));
  const later = await page.run(() => $("paths-split").options[3].value);
  await page.choose("#paths-split", later);
  assert.deepEqual(await chosen(), [`After ${names[3]}`, `After ${names[3]}`], "it cannot join before it splits");
  assert.match(await page.text("#paths-text"), /goes on as it is/);
  await page.choose("#paths-split", "");
  const was = (await state()).epoch;
  await page.tap("#paths .go");
  await page.until("two paths", (e) => state.epoch !== e && state.fork, was);
  assert.deepEqual(await order(), [...[0, 1, 3].map((i) => [names[i], 0]), [names[2], 1],
    ...names.slice(4).map((name) => [name, 0])]);

  // A frame goes around what is side by side, and nothing else.
  const framed = await page.run(() => {
    const { left: start } = $("chain").getBoundingClientRect();
    const { split, join } = Object.fromEntries(["split", "join"].map((end) => [end,
      Number($("chain").style.getPropertyValue(`--${end}`))]));
    return { start, inside: [...$("chain").children].filter((b) => !b.classList.contains("add"))
      .map((b) => Number(b.style.gridColumnStart) >= split && Number(b.style.gridColumnStart) < join) };
  });
  assert.equal(framed.inside.filter(Boolean).length, 4);
  assert.equal(await count(".chain.forked"), 1);

  // Something can be added there, and it is as it was left when it is opened again.
  assert.ok((await state()).spots.some((s) => s.lane === 1));
  assert.equal(await page.text("#open-paths"), "Change paths…");
  await page.tap("#open-paths");
  assert.deepEqual(await chosen(), ["At the start", `After ${names[3]}`]);
  await page.tap("#paths-blocks button:nth-child(3)"); // the end the paths meet after goes along
  assert.deepEqual(await chosen(), ["At the start", `After ${names[1]}`]);
  await page.tap("#cancel-paths");
  await page.tap("#open-paths");
  await page.tap("#paths-blocks button:nth-child(4)");
  const forked = (await state()).epoch;
  await page.tap("#paths .go");
  await page.until("one path", (e) => state.epoch !== e && !state.fork, forked);
  assert.equal(await count(".chain.forked"), 0);
  assert.equal((await order()).filter(([, lane]) => lane).length, 0);

  // It is about the preset that was playing, and needs a pedal that can be changed.
  await page.tap("#open-paths");
  await page.run(() => send({ type: "select_preset", index: 1, discard: true }));
  await page.until("closed", () => !$("paths").open);
  await page.tell({ read_only: true });
  assert.equal(await page.shown("#open-paths"), false);
});

test("the first block can go beside the second", async () => {
  await enter();
  await page.tap("#open-paths");
  await page.tap("#paths-blocks button:nth-child(1)");
  assert.deepEqual(await page.run(() => ["paths-split", "paths-join"].map((id) => $(id).selectedIndex)), [0, 1]);
  const was = (await state()).epoch;
  await page.tap("#paths .go");
  await page.until("two paths", (e) => state.epoch !== e && state.fork, was);
  const { blocks, fork } = await state();
  assert.equal(blocks.filter((b) => b.lane === 1 && b.part_of === null).length, 1);
  assert.equal(fork.split, 0);
});

test("cards of two paths change places, and a cab goes along with its amp", async () => {
  await enter();
  await page.run(() => send({ type: "select_preset", index: 2 }));
  await page.until("two paths", () => state.preset === 2 && state.blocks.some((b) => b.lane));
  await page.size(1180, 1400);
  // It is full, so something has to go first.
  const was = await page.run(() => {
    send({ type: "remove_block", epoch: state.epoch, block: state.blocks.find((b) => !b.lane).id });
    return state.epoch;
  });
  await page.until("room", (e) => state.epoch !== e && state.spots.some((s) => !s.lane), was);
  await page.run(() => {
    const { model, cab } = models.flatMap((m) => m.choices).find((c) => c.cab);
    send({ type: "add_block", epoch: state.epoch, spot: state.spots.find((s) => !s.lane).id, model, cab });
  });
  await page.until("an amp with its cab", () => state.blocks.some((b) => b.part_of !== null));
  await page.run(() => scrollTo(0, 0));
  const { blocks, epoch } = await state();
  const cab = blocks.find((b) => b.part_of !== null);
  const whole = blocks.filter((b) => b.part_of === null);
  const amp = whole.find((b) => b.id === cab.part_of);
  const other = whole.find((b) => b.lane !== amp.lane);
  // By the cab's own card, with a mouse.
  const [at, to, held] = [await nameOf(cab.id), await nameOf(other.id), await nameOf(amp.id)];
  await page.mouse("mousePressed", at);
  await page.mouse("mouseMoved", { x: at.x, y: at.y + 30 });
  assert.equal(await count(".pieces.ghost .piece"), 2);
  assert.equal(await count("#pieces .lifted"), 2);
  await page.mouse("mouseMoved", { x: at.x, y: to.y + at.y - held.y });
  await sleep(250);
  const upper = amp.lane < other.lane;
  assert.equal((await nameOf(other.id)).y < (await nameOf(amp.id)).y, upper, "they change places");
  assert.ok((await nameOf(amp.id)).y < (await nameOf(cab.id)).y);
  await page.mouse("mouseReleased", { x: at.x, y: to.y + at.y - held.y });
  await page.until("moved", (e) => state.epoch !== e, epoch);
  const after = (await state()).blocks;
  assert.equal(after.find((b) => b.name === amp.name && b.part_of === null).lane, other.lane);
  assert.equal(after.find((b) => b.name === other.name && b.part_of === null).lane, amp.lane);
  await atRest();
});

test("a block is dragged to another path", async () => {
  await enterByTouch();
  await page.run(() => send({ type: "select_preset", index: 2 }));
  await page.until("two paths", () => state.preset === 2 && state.blocks.some((b) => b.lane));
  await page.size(1180, 820);
  const { blocks } = await state();
  const whole = blocks.filter((b) => b.part_of === null);
  const lower = whole.find((b) => b.lane === 1);
  const upper = whole.find((b) => b.lane === 0 && b.position === lower.position) ?? whole.find((b) => b.lane === 0);
  await page.still();
  const places = [await placeOf(lower.id), await placeOf(upper.id)];
  // While the server is silent, it goes back at once.
  await page.run(() => { window.held = isHeld; isHeld = () => true; });
  await slide(await pickUp(lower.id), places[1]);
  await drop();
  assert.equal(await page.run(() => carried), null);
  await page.run(() => { isHeld = window.held; });
  await atRest();
  await slide(await pickUp(lower.id), places[1]);
  await sleep(250);
  const near = (a, b) => Math.hypot(a.x - b.x, a.y - b.y) < 12;
  assert.ok(near(await placeOf(lower.id), places[1]) && near(await placeOf(upper.id), places[0]), "they change places");
  await drop();
  await page.until("moved", () => state.edited);
  const now = (await state()).blocks;
  const spot = (list, id) => { const { lane, position } = list.find((b) => b.id === id); return { lane, position }; };
  assert.deepEqual(spot(now, lower.id), spot(blocks, upper.id));
  assert.deepEqual(spot(now, upper.id), spot(blocks, lower.id));
  await atRest();
});

/** Open the sheet with what footswitches and pedals do to a block. */
const openAssigned = async (id) => {
  if (!await page.shown(`#piece-${id}`)) await openCard(id);
  await page.tap(`#piece-${id} > .change + .change`);
};
const assignedTo = async (id) => (await state()).assignments.filter((a) => a.block === id)
  .map(({ param, controller, travel }) => [param, controller.kind, controller.number, travel?.min, travel?.max]);
const row = (n) => `#control-rows > :nth-child(${n})`;

test("a block is put on a footswitch, and that behaves as told", async () => {
  await enter();
  await openCard(1);
  const words = () => page.text("#piece-1 > .change + .change .what");
  assert.equal(await words(), "FS1");
  await openAssigned(1);
  assert.match(await page.text("#assign-title"), /TS808/);
  assert.equal(await page.run(() => document.querySelector("#bypass select").value), "1");
  await page.choose("#bypass .param:nth-child(1) select", "3");
  await page.until("moved", () => state.footswitches[0]?.number === 3);
  await page.choose("#bypass .param:nth-child(2) select", "20");
  await page.until("both", () => state.assignments.some((a) => a.controller.kind === "midi"));
  assert.equal(await page.run(() => assignedInWords(state.blocks[1])), "FS3, CC 20");

  assert.deepEqual(await texts("#footswitch-list h4"), ["Footswitch 3"]);
  const now = async () => (await state()).footswitches[0];
  const call = (to) => page.run((value) => {
    const name = document.querySelector("#footswitch-list input");
    name.value = value;
    name.dispatchEvent(new Event("change"));
  }, to);
  await call(" Push’n ");
  await page.until("a name", () => state.footswitches[0].name === "Push'n");
  await page.choose("#footswitch-list select", "2");
  await page.until("red", () => state.footswitches[0].color === 2);
  await page.tap("#footswitch-list .choices button:nth-child(2)");
  await page.until("held", () => state.footswitches[0].momentary);
  assert.deepEqual(await now(), { number: 3, name: "Push'n", momentary: true, color: 2 });
  await call(" ");
  await page.until("the name of its block", () => state.footswitches[0].name === null);
  const lights = await texts("#footswitch-list option");
  assert.equal(lights[0], "Same as block");
  assert.deepEqual(lights.slice(1), lights.slice(1).toSorted());

  await page.choose("#bypass .param:nth-child(1) select", "");
  await page.until("none", () => !state.footswitches.length);
  assert.equal(await page.shown("#footswitches"), false);
  await page.choose("#bypass .param:nth-child(2) select", "");
  await page.until("nothing", () => !state.assignments.some((a) => a.block === 1));
  await page.tap("#close-assign");
  assert.equal(await words(), "Nothing assigned");
});

test("what is chosen in the sheet with assignments can be seen", async () => {
  await enter();
  await openAssigned(1);
  await page.choose(`${row(1)} select`, "pedal-1");
  await page.until("a pedal", () => state.assignments.some((a) => a.param === 0 && a.block === 1));
  const [sheet, ...seen] = await page.run(() => ["#assign", "#assign .bar", "#assign .choices [aria-pressed=true]",
    "#assign .choices [aria-pressed=false]"].map((s) => getComputedStyle(document.querySelector(s)).backgroundColor));
  for (const color of seen) assert.ok(color !== sheet && color !== "rgba(0, 0, 0, 0)", `${color} on ${sheet}`);
});

test("a control is moved by a pedal, a footswitch, MIDI or snapshots", async () => {
  await enter();
  await openAssigned(0);
  const { min, max } = (await state()).blocks[0].params[0];
  assert.equal(await page.shown(`${row(1)} .travel`), false);
  await page.choose(`${row(1)} select`, "pedal-2");
  await page.until("a pedal", () => state.assignments.some((a) => a.block === 0));
  assert.deepEqual(await assignedTo(0), [[0, "pedal", 2, min, max]]);
  assert.equal(await page.shown(`${row(1)} .travel`), true);
  await page.run((s) => document.querySelector(s).focus(), `${row(1)} .travel .param:nth-child(2) .slider`);
  await page.key("End");
  await page.until("the lower end", (v) => state.assignments[0].travel.min === v, max);
  await page.run((s) => document.querySelector(s).focus(), `${row(1)} .travel .param:nth-child(3) .slider`);
  await page.key("Home");
  await page.until("turned around", (v) => state.assignments[0].travel.max === v, min);

  await page.choose(`${row(1)} select`, "midi");
  await page.until("MIDI", () => state.assignments[0].controller.kind === "midi");
  assert.deepEqual(await assignedTo(0), [[0, "midi", 4, max, min]], "as far as before");
  await page.choose(`${row(1)} .travel select`, "77");
  await page.until("its number", () => state.assignments[0].controller.number === 77);
  await page.choose(`${row(1)} select`, "footswitch-8");
  await page.until("a footswitch", () => state.footswitches.some((f) => f.number === 8));
  assert.equal(await page.shown("#footswitches"), true);
  await page.choose(`${row(1)} select`, "snapshots");
  await page.until("snapshots", () => state.assignments[0].controller.kind === "snapshots");
  assert.equal(await page.shown(`${row(1)} .travel`), false);
  await page.choose(`${row(1)} select`, "");
  await page.until("nothing", () => !state.assignments.some((a) => a.block === 0));
});

test("a closed card says what is assigned, and an open one has a row for it", async () => {
  await enter();
  const pedal = { block: 1, param: null, controller: { kind: "pedal", number: 1 }, travel: null };
  await page.tell({ assignments: [pedal] });
  const card = (id) => page.run((i) => document.querySelector(`[data-place="${i}"] .toggle`).innerText, id);
  assert.match(await card(1), /Assigned: EXP 1$/);
  assert.doesNotMatch(await card(2), /ssigned/, "nothing is said of nothing");
  await page.tap('[data-place="1"] .toggle');
  assert.doesNotMatch(await card(1), /ssigned/);
  assert.match(await page.text("#piece-1"), /Footswitches and pedals\s+EXP 1/);
});

test("what was not assigned is put back, and another preset closes the sheet", async () => {
  await enter();
  await openAssigned(1);
  await page.intercept();
  await page.choose("#bypass select", "5");
  assert.deepEqual((await page.asked()).at(-1), {
    type: "assign_switch", epoch: (await state()).epoch, block: 1, number: 5,
  });
  await page.run(() => show({ type: "error", message: "The pedal did not make that change." }));
  assert.equal(await page.run(() => document.querySelector("#bypass select").value), "1");
  // A pedal can switch a block by itself. The app shows that, and leaves it alone.
  await page.tell({ assignments: [{ block: 1, param: null, controller: { kind: "pedal", number: 1 }, travel: null }] });
  assert.match(await page.text("#bypass-pedal"), /^Expression pedal 1 switches it too/);
  await page.tell({ epoch: 99 });
  assert.equal(await page.shown("#assign"), false);
  await page.tell({ read_only: true });
  await openAssigned(1);
  assert.equal(await page.run(() => [...document.querySelectorAll("#assign :is(select, input)")]
    .every((control) => control.disabled)), true, "with view only it can be looked at");
});

test("the cab in an amp's block is not switched by itself", async () => {
  await enter();
  await page.tap("#chain .add");
  await page.type("#model-search", "marshall super lead nrm");
  await page.tap("#model-list button");
  await page.until("added", () => state.blocks.some((b) => b.part_of !== null));
  const cab = await page.run(() => state.blocks.find((b) => b.part_of !== null).id);
  await openAssigned(cab);
  assert.equal(await page.shown("#bypass"), false);
  await page.choose(`${row(1)} select`, "pedal-1");
  await page.until("a pedal", (id) => state.assignments.some((a) => a.block === id), cab);
});

test("footswitches and pedals are assigned offline", async () => {
  await page.open(server.address);
  await page.tap("#go-offline");
  await openAssigned(1);
  await page.choose("#bypass select", "2");
  await page.choose("#bypass .param:nth-child(2) select", "9");
  await page.tap("#footswitch-list .choices button:nth-child(2)");
  assert.deepEqual((await state()).footswitches, [{ number: 2, name: null, momentary: true, color: 0 }]);
  const { min, max } = (await state()).blocks[1].params[0];
  await page.choose(`${row(1)} select`, "pedal-1");
  assert.deepEqual((await assignedTo(1)).at(-1), [0, "pedal", 1, min, max]);
  await page.run((s) => document.querySelector(s).focus(), `${row(1)} .travel .param:nth-child(3) .slider`);
  await page.key("Home");
  await page.until("less far", (v) => state.assignments.at(-1).travel.max === v, min);
  await page.choose(`${row(1)} select`, "footswitch-2");
  assert.deepEqual((await assignedTo(1)).at(-1), [0, "footswitch", 2, min, min]);
  await page.choose(`${row(1)} select`, "snapshots");
  await page.choose(`${row(1)} select`, "");
  await page.choose("#bypass select", "");
  await page.choose("#bypass .param:nth-child(2) select", "");
  assert.deepEqual(await assignedTo(1), []);
  assert.equal((await state()).edited, true);
  await page.tap("#close-assign");
  await page.tap(`${card(6)} .toggle`);
  await page.tap(`${card(6)} .remove`);
  await page.tap("#confirm-remove");
  assert.deepEqual((await state()).assignments, [], "gone with its block");
});

test("the look of the Live page is chosen under Settings and remembered", async () => {
  const chosen = () => page.run(() => [
    document.documentElement.dataset.look,
    ...[...document.querySelectorAll("#looks [aria-pressed=true]")].map((b) => b.dataset.look),
  ]);
  await enter();
  assert.deepEqual(await chosen(), ["cards", "cards"], "as it always was");
  assert.equal(await page.shown(".stomp"), false);
  assert.equal(await page.shown("#switch-stage"), false);
  await visit("system");
  assert.equal(await page.text("#look-summary"), "Cards");
  await visit("look");
  await page.tap("#looks [data-look=board]");
  assert.equal(await page.run(() => $("look-summary").textContent), "Pedalboard");
  await enter();
  assert.deepEqual(await chosen(), ["board", "board"], "after a reload");
  await page.run(() => localStorage.setItem("look", "gone"));
  await page.open(server.address);
  assert.deepEqual(await chosen(), ["cards", "cards"]);
});

/** Open the app with the Live page in this look. */
const enterWith = async (look) => {
  await enterByTouch();
  await visit("look");
  await page.tap(`#looks [data-look=${look}]`);
  await visit("sound");
};
const pedal = (id) => `#chain [data-place='${id}']`;

test("a pedal on the board shows its knobs, and its footswitch switches it", async () => {
  await enterWith("board");
  assert.equal(await count("#pieces .piece"), 1);
  assert.equal(await count(`${pedal(0)}[aria-pressed=true]`), 1, "the first one, to begin with");
  await page.tap(pedal(5));
  assert.equal(await count(`${pedal(5)}[aria-pressed=true]`), 1);
  assert.equal(await page.shown("#piece-5 .slider"), true);
  assert.equal((await state()).edited, false, "looking changes nothing");
  assert.equal((await state()).blocks[1].enabled, false);
  await page.tap(`${pedal(1)} .stomp`);
  await page.until("on", () => state.blocks[1].enabled);
  assert.equal(await page.shown("#piece-5"), true, "the knobs stay");

  // A knob is small, so it takes more than its own width to turn it all the way.
  const before = (await state()).blocks[5].params[0];
  const box = await page.run(() => {
    const knob = document.querySelector("#piece-5 .slider");
    knob.scrollIntoView({ block: "center" });
    const { x, y, width, height } = knob.getBoundingClientRect();
    return { x: x + width / 2, y: y + height / 2 };
  });
  const by = before.value > (before.min + before.max) / 2 ? -48 : 48;
  await page.mouse("mousePressed", box);
  await page.mouse("mouseMoved", { x: box.x + by, y: box.y });
  await page.mouse("mouseReleased", box);
  const wanted = before.value + (before.max - before.min) * by / 240;
  await page.until("turned", ([v, range]) => Math.abs(state.blocks[5].params[0].value - v) < range / 50,
    [wanted, before.max - before.min]);

  // The same pedal stays when the pedal numbers its blocks anew, and the first one takes over without it.
  await page.run(() => send({ type: "remove_block", block: 5, epoch: state.epoch }));
  await page.until("gone", () => !state.blocks.some((b) => b.id === 5));
  assert.equal(await count(`${pedal(0)}[aria-pressed=true]`), 1);

  // With view only the knobs can be looked at, and nothing is switched.
  await page.intercept();
  await page.tell({ read_only: true });
  await page.tap(pedal(2));
  assert.equal(await count(`${pedal(2)}[aria-pressed=true]`), 1);
  await page.tap(`${pedal(2)} .stomp`);
  assert.deepEqual(await page.asked(), []);
});

test("pedals are dragged from row to row, and added at the end", async () => {
  await enterWith("board");
  const rows = await page.run(() => new Set([...$("chain").children].map((n) => n.offsetTop)).size);
  assert.ok(rows > 1, "they go on in the next row");
  assert.equal(await count("#chain .add"), 1);
  // A card with only one on the page is not for dragging.
  await page.touch("touchStart", await nameOf(0));
  await sleep(400);
  assert.equal(await count(".ghost"), 0);
  await drop();
  await page.run(() => $("chain").scrollIntoView({ block: "start" }));
  const [at, to] = [await placeOf(0), await placeOf(4)];
  assert.notEqual(at.y, to.y);
  await slide(await pickUp(0), to);
  await sleep(250);
  const now = await placeOf(0);
  assert.ok(Math.hypot(now.x - to.x, now.y - to.y) < 12, "the others have made room");
  await drop();
  await page.until("moved", () => state.edited);
  assert.deepEqual(await order(), [1, 2, 3, 4, 0, 5, 6]);
  await atRest();
  // Held at the end, the page scrolls to the rest.
  await page.size(393, 480);
  await page.run(() => scrollTo(0, 0));
  await page.run(() => $("chain").scrollIntoView({ block: "start" }));
  const from = await page.run(() => scrollY);
  const held = await pickUp(1);
  await slide(held, { x: held.x, y: 415 });
  await page.until("it scrolls", (y) => scrollY > y, from);
  await page.key("Escape");
  await atRest();
  await drop();

  await page.size(393, 852);
  await page.tap("#chain .add");
  await page.type("#model-search", "marshall super lead nrm");
  await page.tap("#model-list button:last-child");
  await page.until("added, with its knobs", () => state.blocks.length === 8
    && document.querySelector("#pieces .piece-name").textContent.startsWith("Marshall"));
});

test("two paths on the board keep lines of their own", async () => {
  await enterWith("board");
  await page.run(() => send({ type: "select_preset", index: 2 }));
  await page.until("two paths", () => state.preset === 2 && state.blocks.some((b) => b.lane));
  assert.equal(await count("#chain.wraps"), 0);
  assert.equal(await count("#chain.forked"), 1);
  await page.run(() => show({ ...state, blocks: [], spots: [] }));
  assert.equal(await count("#pieces .piece"), 0, "an empty one has no knobs");
});

test("the board can be used from a keyboard", async () => {
  await enterWith("board");
  const press = async (selector) => {
    await page.run((s) => document.querySelector(s).focus(), selector);
    await page.key("Enter");
  };
  await press(pedal(4));
  assert.equal(await count(`${pedal(4)}[aria-pressed=true]`), 1);
  assert.equal(await page.run(() => document.activeElement.dataset.place), "4", "the focus stays");
  const was = (await state()).blocks[4].enabled;
  await press("#pieces .switch");
  await page.until("switched", (on) => state.blocks[4].enabled !== on, was);
  const { value, step } = (await state()).blocks[4].params[0];
  await page.run(() => document.querySelector("#piece-4 .slider").focus());
  await page.key(value > 0 ? "ArrowLeft" : "ArrowRight");
  await page.until("turned", ([v, s]) => Math.abs(Math.abs(state.blocks[4].params[0].value - v) - s) < s / 2,
    [value, step]);
});

test("a pedal is moved by tapping where it should go", async () => {
  await enterWith("board");
  await page.tap(pedal(2));
  await page.tap("#pieces button[aria-label^='Move']");
  assert.match(await page.text("#moving-text"), /^Tap where .* should go/);
  const says = () => page.run(() => document.querySelector("#chain .begin").dataset.says);
  assert.equal(await says(), "Move it to the start");
  await page.tap(`${pedal(0)} .stomp`);
  await page.until("moved", () => state.edited);
  assert.deepEqual(await order(), [2, 0, 1, 3, 4, 5, 6]);
  assert.equal((await state()).blocks.find((b) => b.id === 0).enabled, true, "that was not for its footswitch");
  assert.match(await page.text("#pieces .piece-name"), /Bassman/, "its knobs are still there");
  assert.equal(await says(), "Add at the start");
});

test("a pedal dropped anywhere on the bar above the others goes to the start", async () => {
  await enterWith("board");
  await page.run(() => $("chain").scrollIntoView({ block: "start" }));
  const bar = await page.run(() => {
    const { x, y, width, height } = document.querySelector("#chain .begin").getBoundingClientRect();
    return { x: x + width / 2, y: y + height / 2 };
  });
  await slide(await pickUp(3), bar);
  await drop();
  await page.until("moved", () => state.edited);
  assert.deepEqual(await order(), [3, 0, 1, 2, 4, 5, 6]);

  // With every place in use there is no bar, and just above the third means the third.
  await atRest();
  await page.run(() => {
    const [last] = state.blocks.toSorted((a, b) => b.position - a.position);
    const eighth = { ...last, id: 7, position: last.position + 1, part_of: null };
    receive({ ...state, blocks: [...state.blocks, eighth], spots: [] });
    $("chain").scrollIntoView({ block: "center" });
  });
  assert.equal(await count("#chain .begin"), 0);
  await page.intercept();
  const [, second, third] = await order();
  const top = await page.run(() => $("chain").getBoundingClientRect().top);
  await slide(await pickUp(second), { x: (await placeOf(third)).x, y: top - 10 });
  await drop();
  const { block, to } = (await page.asked()).at(-1);
  assert.deepEqual([block, to], [second, third]);
});

test("an amp on the board brings the knobs of its cab", async () => {
  await enterWith("board");
  await page.tap("#chain .add");
  await page.type("#model-search", "marshall super lead nrm");
  await page.tap("#model-list button");
  await page.until("both", () => document.querySelectorAll("#pieces .piece").length === 2);
  assert.equal(await page.text(".piece.included .tag"), "Included cab");
  assert.equal(await page.run(() => [...document.querySelectorAll("#pieces .piece > [id]")]
    .every((body) => !body.hidden && body.querySelector(".param"))), true, "both are open");
  const id = await page.run(() => state.blocks.find((b) => b.part_of !== null).part_of);
  assert.equal(await count(`${pedal(id)}[aria-pressed=true]`), 1);
  await page.tap("#pieces .remove");
  await page.tap("#confirm-remove");
  await page.until("removed", () => state.blocks.length === 7);
  assert.equal(await count("#pieces .piece"), 1, "another one takes its place");
});

test("both looks work offline", async () => {
  await page.open(server.address);
  await page.tap("#go-offline");
  await visit("look");
  await page.tap("#looks [data-look=board]");
  await visit("sound");
  const [first, second] = await page.run(() => wholeBlocks().map((b) => b.id));
  await page.tap(pedal(second));
  assert.equal(await page.shown(`#piece-${second}`), true);
  const was = await page.run((i) => state.blocks.find((b) => b.id === i).enabled, first);
  await page.tap(`${pedal(first)} .stomp`);
  assert.equal(await page.run((i) => state.blocks.find((b) => b.id === i).enabled, first), !was);
  await visit("look");
  await page.tap("#looks [data-look=stage]");
  await visit("sound");
  await page.tap("#snapshots button:nth-child(2)");
  assert.equal((await state()).snapshot, 1);
  // It has unsaved changes, so going on asks first.
  await page.tap("#step-on");
  assert.equal(await page.shown("#discard"), true);
  await page.tap("#keep");
  assert.equal((await state()).preset, 0);
  await page.tap("#step-on");
  await page.tap("#lose");
  assert.equal((await state()).preset, 1);
});

test("the stage makes use of the screen", async () => {
  await enterWith("stage");
  const box = (selector) => page.run((s) => document.querySelector(s).getBoundingClientRect().toJSON(), selector);
  assert.ok((await box("#quick")).top >= (await box("#steps")).bottom, "favorites come last on a phone");
  const names = ["WWWWWWWWWW", "Verse", "Chorus", "Solo"];
  for (const [width, height] of [[320, 568], [852, 393], [1180, 820]]) {
    await page.size(width, height);
    await page.run((snapshots) => show({ ...state, snapshots }), names);
    const isCut = await page.run(() => [
      ...document.querySelectorAll("#snapshots :is(button, .own), #name, #steps button"),
    ].some((n) => n.scrollWidth > n.clientWidth + 1));
    assert.equal(isCut, false, `names are whole at ${width}`);
  }
  assert.ok((await box("#quick")).right <= (await box("#snapshots")).left, "and beside the rest on an iPad");
  await page.tell({ read_only: true });
  assert.ok((await box("#snapshots")).left < 40, "nothing is left empty without them");
});

test("on stage there is what is needed to play", async () => {
  await enterWith("stage");
  for (const hidden of ["#chain", "#pieces", "#open-save", "#open-rename", "#previous", "#tempo"]) {
    assert.equal(await page.shown(hidden), false, hidden);
  }
  assert.equal(await page.text("#step-back"), "Previous: New Preset");
  assert.equal(await page.text("#step-on"), "Next: Brick House");
  assert.equal(await page.shown("#quick-none"), true);
  await page.tap("#snapshots button:nth-child(2)");
  await page.until("the snapshot", () => state.snapshot === 1);
  await page.tap("#step-on");
  await page.until("the next", () => $("name").textContent === "Brick House");
  await page.tap("#step-back");
  await page.until("back", () => state.preset === 0);

  await page.run(() => { for (const index of [0, 3]) send({ type: "set_favorite", index, starred: true }); });
  await page.until("favorites", () => $("quick-list").children.length === 2);
  assert.deepEqual(await texts("#quick-list button"), ["01A Glass Morning", "01D Velvet Room"]);
  await page.tap("#quick-list button:nth-child(2)");
  await page.until("loaded", () => state.preset === 3);
  assert.deepEqual(await texts("#quick-list [aria-current]"), ["01D Velvet Room"]);
  await page.intercept();
  await page.tap("#quick-list button:nth-child(2)");
  assert.deepEqual(await page.asked(), [], "it is playing already");

  await page.tap("#switch-stage");
  assert.equal(await page.text("#switch-stage"), "Back to stage");
  assert.equal(await page.shown("#chain"), true);
  assert.equal(await page.shown("#tap-tempo"), false);
  await page.tap("#switch-stage");
  assert.equal(await page.shown("#chain"), false);
  await page.tell({ read_only: true });
  assert.equal(await page.shown("#steps"), false);
  assert.equal(await page.shown("#tap-tempo"), false);
});

test("the tempo is tapped on stage", async () => {
  await enterWith("stage");
  await page.intercept();
  const tap = (at) => page.run((now) => { performance.now = () => now; $("tap-tempo").click(); }, at);
  await tap(10000);
  assert.deepEqual(await page.asked(), [], "one tap is no tempo");
  await tap(10500);
  await tap(11020);
  // After a rest it starts anew, and nothing goes past what the pedal takes.
  await tap(20000);
  await tap(20100);
  assert.deepEqual((await page.asked()).map((c) => c.bpm), [120, 118, 240]);
});

test("the tuner says what is played, and stops listening when nobody looks", async () => {
  await enter();
  assert.equal(await page.run(() => hearing), null, "nobody listens before it is open");
  await visit("tuner");
  await page.until("a string that is too low", () => $("tuner-words").textContent === "E: too low");
  assert.equal(await page.text("#tuner-note"), "E2");
  await page.until("then it is right", () => $("tuner-words").textContent === "E: in tune");
  assert.equal(await page.run(() => $("tuner").classList.contains("right")), true);
  await page.until("then it is quiet", () => $("tuner-words").textContent === "Play one string.");
  assert.equal(await page.shown("#tuner .needle"), false);

  const hide = (isHidden) => page.run((value) => {
    window.heardLast = hearing;
    Object.defineProperty(document, "hidden", { value, configurable: true });
    document.dispatchEvent(new Event("visibilitychange"));
  }, isHidden);
  const stops = () => page.until("it stops", () => !hearing && heardLast.readyState === WebSocket.CLOSED);
  await hide(true);
  await stops();
  await hide(false);
  await page.until("it hears again", () => $("tuner-words").textContent.startsWith("E"));
  await page.run(() => { window.heardLast = hearing; });
  await visit("sound");
  await stops();
});

test("every note has its name, and what is wrong is said", async () => {
  await enter();
  const said = await page.run(() => {
    const words = (heard) => {
      takePitch(heard);
      return `${$("tuner-note").textContent} ${$("tuner-words").textContent}`;
    };
    // The low B of a bass, one tuned down to A, a guitar in drop D, one in E flat, and the high E.
    const strings = [30.87, 27.5, 73.42, 77.78, 103.83, 138.59, 185, 233.08, 329.63].map((hz) => words({ hz }));
    return [...strings, words({ hz: 111 }), words({ hz: null }), words({ hz: null, problem: "No pedal." })];
  });
  assert.deepEqual(said, [
    "B0 B: in tune", "A0 A: in tune", "D2 D: in tune", "E♭2 E♭: in tune", "A♭2 A♭: in tune", "D♭3 D♭: in tune",
    "G♭3 G♭: in tune", "B♭3 B♭: in tune", "E4 E: in tune", "A2 A: too high", "A2 A: too high", "– No pedal.",
  ]);
  // What moves a little stays in tune, until it is well off or another string is played.
  const isRight = await page.run(() => [2, 4.5, -4.5, 5.5, 4.5, 2, null, 4.5].map((off) => {
    takePitch({ hz: off === null ? 220 * 2 ** (4.5 / 1200) : 110 * 2 ** (off / 1200) });
    return $("tuner").classList.contains("right");
  }));
  assert.deepEqual(isRight, [true, true, true, false, false, true, false, false]);
  await visit("tuner");
  await page.until("it is connected", () => hearing?.readyState === WebSocket.OPEN);
  await page.run(() => hearing.close());
  await page.until("it says so", () => $("tuner-words").textContent === "The server does not answer.");
  await page.until("and tries again", () => $("tuner-words").textContent.startsWith("E"));

  // A connection can also die without a word.
  await page.run(() => { window.dead = hearing; hearing.onmessage = null; });
  await page.until("it says so too", () => $("tuner-words").textContent === "The server does not answer.");
  await page.until("and connects again", () => hearing !== dead && $("tuner-words").textContent.startsWith("E"));
});

test("the rings of the strobe move as far as the string gains on its note", async () => {
  await enter();
  await visit("tuner");
  await page.until("it is connected", () => hearing?.readyState === WebSocket.OPEN);
  await page.run(() => {
    hearing.onmessage = null; // the test says what is played
    clearTimeout(newsTimer);
    chooseTunerView("strobe");
    cancelAnimationFrame(stripesFrame);
    window.requestAnimationFrame = () => 1; // and when the next picture is due
    // A second of a string that gains so many waves on its note, heard until now.
    window.pluck = (gained, bright = [1, 1, 1], note = 45) => {
      const now = performance.now();
      rings = [];
      stripesFrame = 0;
      for (let ms = 0; ms <= 1000; ms += 40) {
        takeRings({ note, ms, gained: gained.map((all) => all * ms / 1000), bright });
      }
      ringsLate = now - 1000;
      window.lookAfter = (after) => {
        drawRings(now + after);
        return [...$("stripes").children].map((ring) => ["--at", "--sharp", "--bright"]
          .map((name) => Math.round(ring.style.getPropertyValue(name) * 100) / 100));
      };
    };
  });
  const look = (...plucked) => page.run((...plucked) => { pluck(...plucked); return lookAfter(0); }, ...plucked);

  // What is seen was heard 0.12 seconds ago, so 0.88 of the second have gone by.
  assert.deepEqual(await look([0.5, 1, 2]), [[0.44, 1, 1], [0.88, 1, 1], [0.76, 0.67, 1]], "to the right if too high");
  assert.deepEqual(await look([-0.5, -1, 0]), [[0.56, 1, 1], [0.12, 1, 1], [0, 1, 1]], "to the left if too low");
  assert.deepEqual((await look([10, 20, 40])).map((ring) => ring[1]), [0.1, 0.1, 0.1], "too fast to be seen");
  assert.deepEqual((await look([0, 0, 0], [1, 0.5, 0])).map((ring) => ring[2]), [1, 0.5, 0], "as bright as its tone");

  const seen = await page.run(() => {
    pluck([10, 0, 0], [0.5, 1, 1]);
    const news = rings.at(-1);
    takeRings({ ...news }); // the same once more, as when somebody mutes the pedal
    lookAfter(200);
    const ring = $("stripes").firstElementChild;
    return [getComputedStyle(ring).opacity, getComputedStyle(ring, "::after").opacity].map(Number);
  });
  assert.deepEqual(seen, [0.5, 0.1], "a fast ring never gets sharp, as it would flicker");

  const late = await page.run(() => {
    const now = performance.now();
    const news = (ms, late) => {
      performance.now = () => now + ms + late;
      takeRings({ note: 50, ms, gained: [0, 0, 0], bright: [1, 1, 1] });
      return Math.round((ringsLate - now) * 10) / 10;
    };
    const all = [news(0, 30), news(40, 90), news(80, 10), news(120, 200)];
    delete performance.now;
    return all;
  });
  assert.deepEqual(late, [30, 30.5, 10, 10.5], "news that comes late does not hold it up");

  const places = await page.run(() => {
    pluck([1, 1, 1]);
    const at = (after) => {
      lookAfter(after);
      return new DOMMatrix(getComputedStyle($("stripes").firstElementChild, "::after").transform).m41;
    };
    return [at(0), at(50), at(120), at(400)].map(Math.round);
  });
  assert.deepEqual(places, [113, 119, 0, 0], "it moves between two pieces of news, and waits at the last one");

  const left = await page.run(() => {
    const news = (note, ms) => { takeRings({ note, ms, gained: [0, 0, 0], bright: [1, 1, 1] }); return rings.length; };
    pluck([0, 0, 0]);
    const counts = [news(45, 1040) > 20, news(46, 1080), news(46, 1120), news(46, 40)];
    takeRings(null);
    counts.push(rings.length);
    chooseTunerView("needle");
    counts.push(news(45, 80));
    pluck([0, 0, 0]);
    return counts;
  });
  assert.deepEqual(left, [true, 1, 2, 1, 0, 0], "another note or connection begins anew, other views need none of it");
  assert.deepEqual(await page.run(() => {
    chooseTunerView("strobe");
    pluck([0, 0, 0]);
    lookAfter(1000);
    return [stripesFrame, $("stripes").firstElementChild.style.length];
  }), [0, 0], "it rests when there is no more news");
});

test("the strobe shows what the server hears", async () => {
  await enter();
  await visit("tuner");
  await page.tap('[data-view="strobe"]');
  await page.until("a low string drifts to the left, the second ring twice as fast", () => {
    const [first, last] = [rings[0], rings.at(-1)];
    const gained = last?.gained.map((all, i) => all - first.gained[i]);
    return gained && gained[0] < -0.02 && Math.abs(gained[1] / gained[0] - 2) < 0.2;
  });
});

test("the tuner has three views, and the phone remembers which", async () => {
  await enter();
  await visit("tuner");
  await page.until("it is connected", () => hearing?.readyState === WebSocket.OPEN);
  await page.run(() => {
    hearing.onmessage = null; // the test says what is played
    clearTimeout(newsTimer);
    window.play = (off) => takePitch({ hz: off === null ? null : 110 * 2 ** (off / 1200) });
  });
  const shown = () => page.run(() => [".scale", ".strobe", ".fine", ".coarse"]
    .filter((name) => document.querySelector(`#tuner ${name}`).offsetParent).join(" "));
  const chosen = () => page.run(() => document.querySelector('#tuner-views [aria-pressed="true"]').textContent);
  assert.deepEqual([await chosen(), await shown()], ["Needle", ".scale"]);

  await page.tap('[data-view="strobe"]');
  assert.deepEqual([await chosen(), await shown()], ["Strobe", ".strobe"]);
  await page.run(() => $("tuner-views").click());
  assert.equal(await chosen(), "Strobe", "a tap between the buttons chooses nothing");
  await page.run(() => play(0));
  await page.tap('[data-view="pedal"]');
  assert.deepEqual([await chosen(), await shown()], ["Like the pedal", ".fine .coarse"]);
  const lit = (off) => page.run((off) => {
    play(off);
    const tone = $("tuner-note");
    const isLit = (which) => getComputedStyle(tone, which).borderTopColor === getComputedStyle(tone).color;
    const place = (name) => {
      const [box, light] = [name, `${name} .light`].map((what) => document.querySelector(what).getBoundingClientRect());
      return light.width ? Math.round((light.x + light.width / 2 - box.x) / box.width * 100) : null;
    };
    const arrows = (isLit("::before") ? ">" : "") + (isLit("::after") ? "<" : "");
    return [arrows, $("tuner").dataset.distance, place(".coarse"), place(".fine")];
  }, off);
  assert.deepEqual(await lit(-40), [">", "far", 12, null], "well too low: red, on the left");
  assert.deepEqual(await lit(20), ["<", "off", 69, null], "too high: yellow, on the right");
  assert.deepEqual(await lit(-5), [">", "near", 45, 12], "close: the small boxes say the rest");
  assert.deepEqual(await lit(0), ["><", "near", 50, 50], "right: both arrows");
  await page.run(() => drawPitch(null, NO_NOTE));
  assert.equal(await page.shown("#tuner .coarse .light"), false);

  for (const [width, height] of [[320, 568], [375, 667], [568, 320], [820, 1180]]) {
    await page.size(width, height);
    for (const view of ["needle", "strobe", "pedal"]) {
      await page.run((view) => { chooseTunerView(view); play(-5); }, view);
      const isWide = await page.run(() => document.documentElement.scrollWidth > innerWidth);
      assert.equal(isWide, false, `${view} fits ${width} pixels`);
      const canMute = await page.run(() => {
        const { x, bottom, width } = $("mute").getBoundingClientRect();
        return Boolean(document.elementFromPoint(x + width / 2, bottom - 4)?.closest("#mute"));
      });
      assert.ok(canMute || height === 568, `${view} leaves the switch in sight at ${width} by ${height}`);
    }
  }
  await page.size(375, 812);
  await page.open(server.address);
  assert.equal(await page.run(() => $("tuner").dataset.view), "pedal", "it is as it was when the app opens again");
  await page.run(() => chooseTunerView("something else"));
  assert.equal(await chosen(), "Needle", "a view that there is not");
});

test("the pedal can be muted while tuning", async () => {
  await enter();
  await visit("tuner");
  await page.until("it is connected", () => hearing?.readyState === WebSocket.OPEN);
  assert.equal(await page.text("#mute-state"), "Off");
  assert.match(await page.text("#mute-note"), /^This page is not muting the pedal/);
  await page.tap("#mute");
  await page.until("it is muted", () => $("mute").ariaChecked === "true");
  assert.match(await page.text("#mute-note"), /comes back when you leave/);

  // It is heard when the page is left, and muted again on coming back.
  await visit("sound");
  assert.equal(await page.run(() => $("mute").ariaChecked), "false");
  await visit("tuner");
  await page.until("it is muted again", () => $("mute").ariaChecked === "true" && !$("mute").disabled);
  await page.tap("#mute");
  await page.until("it is heard", () => $("mute").ariaChecked === "false");
  await visit("sound");
  await visit("tuner");
  await page.until("a string", () => $("tuner-words").textContent.startsWith("E"));
  assert.equal(await page.text("#mute-state"), "Off");

  await page.run(() => { hearing.onmessage = null; takePitch({ hz: null, mute: "failed" }); });
  assert.match(await page.text("#mute-note"), /still heard/);
  assert.equal(await page.text("#mute-state"), "Off");
  await page.run(() => takePitch({ hz: null, mute: "silent" }));
  assert.match(await page.text("#mute-note"), /silent already/);
  await page.tell({ read_only: true });
  await page.run(() => drawMute("off"));
  assert.equal(await page.run(() => $("mute").disabled), true, "who only views cannot mute");
});

test("a wrong tap on Tuner mutes nothing and stops no track", async () => {
  await enter();
  await page.run(() => {
    remember("mute-tuner", "yes");
    window.tuners = [];
    const Real = WebSocket;
    window.WebSocket = class extends Real {
      constructor(address) { super(address); tuners.push(address); }
    };
  });
  await visit("tuner");
  assert.equal(await page.text("#tuner-words"), "Starting…");
  assert.deepEqual(await page.run(() => [$("mute").ariaChecked, $("mute").disabled]), ["true", true]);
  assert.match(await page.text("#mute-note"), /silent in a moment/);
  await page.run(() => tune()); // such as after news of a recording: the wait does not begin anew
  await visit("sound");
  await page.run(() => new Promise((done) => { setTimeout(done, SURE + 200); }));
  assert.deepEqual(await page.run(() => tuners), [], "the server was never asked");
  await visit("tuner");
  await page.run(() => {
    window.said = new Set();
    window.watch = new MutationObserver(() => said.add($("mute-state").textContent));
    watch.observe($("mute-state"), { childList: true, characterData: true, subtree: true });
  });
  await page.until("it is muted after a moment", () => $("mute-note").textContent.includes("when you leave"));
  assert.deepEqual(await page.run(() => [$("mute-state").textContent, ...said]), ["On"], "it never said Off meanwhile");

  await visit("sound");
  await page.run(() => { remember("mute-tuner", "no"); player.playing = true; });
  await visit("tuner");
  assert.equal(await page.text("#tuner-words"), "Starting…", "a track plays");
  await page.run(() => { player.playing = false; });
  await visit("sound");
  await visit("tuner");
  assert.equal(await page.run(() => Boolean(hearing)), true, "nothing can be lost, so it listens at once");

  // A tap on Mute counts, even if the server has not answered yet.
  await visit("sound");
  await page.run(() => {
    openPage("tuner");
    window.wasOpen = hearing.readyState === WebSocket.OPEN;
    $("mute").click();
  });
  assert.equal(await page.run(() => wasOpen), false);
  await page.until("it is muted", () => $("mute").ariaChecked === "true");
});

test("the tuner does not promise again and again that the pedal goes silent", async () => {
  await enter();
  await page.run(() => {
    remember("mute-tuner", "yes");
    window.tries = 0;
    window.states = [];
    // As with a pedal that is not plugged in: each time, the server says what is wrong, and ends it.
    window.WebSocket = class {
      constructor() {
        tries += 1;
        setTimeout(() => { this.onmessage?.({ data: '{"hz":null,"problem":"The pedal sends no sound."}' }); }, 20);
        setTimeout(() => { this.onclose?.(); }, 60);
      }

      close() { this.isClosed = true; }
    };
    WebSocket.OPEN = 1;
    const state = $("mute-state");
    new MutationObserver(() => states.push(state.textContent))
      .observe(state, { childList: true, characterData: true, subtree: true });
  });
  await visit("tuner");
  await page.until("it tries again", () => tries === 3);
  await page.until("and again", () => $("mute-state").textContent === "Off");
  assert.deepEqual(await page.run(() => states), ["On", "Off"]);

  // Whoever does not want it after all sees that at once.
  await page.run(() => {
    openPage("sound");
    openPage("tuner");
  });
  assert.equal(await page.text("#mute-state"), "On");
  await page.run(() => { $("mute").disabled = false; $("mute").click(); });
  assert.equal(await page.text("#mute-state"), "Off");
  assert.equal(await page.run(() => recall("mute-tuner")), "no");
});

test("offline the tuner says that it needs the pedal", async () => {
  await enter();
  await page.run(() => toStart());
  await page.tap("#go-offline");
  await visit("tuner");
  assert.match(await page.text("#tuner-words"), /needs your pedal/);
  assert.equal(await page.run(() => $("mute").disabled), true);
  assert.equal(await page.run(() => hearing), null);
});

test("a preset is renamed", async () => {
  await enter();
  await page.tap("#open-rename");
  assert.equal(await page.text("#rename-title"), "Rename 01A");
  assert.equal(await page.shown("#rename-text"), false);
  assert.equal(await page.run(() => $("new-name").value), "Glass Morning");
  await page.tap("#cancel-rename");
  await page.tap(`${card(0)} .switch`);
  await page.until("edited", () => state.edited);
  await page.tap("#open-rename");
  assert.equal(await page.shown("#rename-text"), true);
  await page.type("#new-name", "Dad’s “Amp” ");
  await page.tap("#confirm-rename");
  await page.until("the new name", () => $("name").textContent === `Dad's "Amp"`);
  assert.equal((await state()).edited, true, "its sound was not saved");
  await visit("presets");
  assert.ok((await page.text("#preset-list")).includes(`Dad's "Amp"`));

  // The question was about a preset that is no longer playing.
  await visit("sound");
  await page.tap("#open-rename");
  await page.run(() => send({ type: "select_preset", index: 1, discard: true }));
  await page.until("closed", () => !$("rename").open);
  // The same name again is not sent.
  await page.intercept();
  await page.tap("#open-rename");
  await page.tap("#confirm-rename");
  assert.deepEqual(await page.asked(), []);
});

/** Rename a snapshot and copy it over another, as far as the page goes. */
const changeSnapshots = async () => {
  await page.tap("#open-snapshot");
  assert.equal(await page.text("#snapshot-title"), "Snapshot 1: Verse");
  assert.deepEqual(await texts("#snapshot-copies button"), ["Chorus", "Solo", "Dry"]);
  await page.type("#snapshot-name", "Dad\u2019s ");
  await page.tap("#rename-snapshot");
  await page.until("the new name", () => document.querySelector("#snapshots .own").textContent === "Dad's");
  assert.equal((await state()).edited, true);

  const switches = () => page.run(() => state.blocks.map((b) => b.enabled));
  const first = await switches();
  await page.tap("#open-snapshot");
  const { epoch } = await state();
  await page.tap("#snapshot-copies button:nth-child(1)");
  assert.equal(await page.text("#message"), "Copying to Chorus");
  // Until the pedal has copied, a tap is meant for the preset as it was, and is refused. Offline it is there at once.
  await page.until("copied", (before) => offline || state.epoch !== before, epoch);
  await page.tap("#snapshots button:nth-child(2)");
  await page.until("chosen", () => state.snapshot === 1);
  assert.deepEqual(await switches(), first);
  assert.equal(await page.text("#snapshots [aria-pressed=true] .own"), "Chorus", "it keeps its name");
};

test("a snapshot is renamed and copied", async () => {
  await enter();
  await changeSnapshots();
  // The question was about the snapshot that was playing.
  await page.tap("#open-snapshot");
  await page.run(() => edit({ type: "select_snapshot", index: 2 }));
  await page.until("closed", () => !$("snapshot").open);
  // The same name again is not sent.
  await page.intercept();
  await page.tap("#open-snapshot");
  await page.tap("#rename-snapshot");
  await page.tap("#open-snapshot");
  await page.tap("#close-snapshot");
  assert.deepEqual(await page.asked(), []);
  await page.tell({ snapshots: ["", "", "", ""] });
  await page.tap("#open-snapshot");
  assert.deepEqual(await texts("#snapshot-copies button"), ["Snapshot 1", "Snapshot 2", "Snapshot 4"]);
  await page.tell({ read_only: true });
  assert.equal(await page.run(() => $("open-snapshot").checkVisibility()), false);
});

test("a snapshot is renamed and copied offline", async () => {
  await page.open(server.address);
  await page.until("the placeholder", () => !$("go-offline").disabled);
  await page.tap("#go-offline");
  await changeSnapshots();
});

test("the start page can be reached from anywhere", async () => {
  await enter();
  await page.tap(`${card(0)} .switch`);
  await page.until("edited", () => state.edited);
  await visit("gear");
  await page.goTo("start");
  assert.equal(await page.shown("#start"), true);
  assert.equal(await page.shown("#app"), false);
  await page.tap("#go-offline");
  assert.equal(await page.shown("#sound"), true);
  await visit("presets");
  assert.equal(await page.text("#offline-text"), "Offline. Your pedal is connected.");
  await page.goTo("start");
  await page.tap("#proceed");
  assert.equal(await page.shown("#offline"), false);
  assert.equal(await page.shown("#sound"), true, "not the page they were on");
  assert.equal((await state()).edited, true, "nothing was lost on the pedal");
});

test("no page is opened in the way that makes an iPhone load the app again", async () => {
  await enter();
  // Safari loads it all again after a tap that only changes the part of the address after the #.
  await page.run(() => {
    window.risky = [];
    window.navigation.addEventListener("navigate", (event) => {
      if (event.hashChange && event.navigationType !== "traverse") window.risky.push(event.destination.url);
    });
  });
  const opens = async (selector, where) => {
    if (selector.startsWith("#menu-")) await page.goTo(where);
    else await page.tap(selector);
    await page.until(`the ${where} page`, (w) => !$(w).hidden && location.hash === `#${w}`, where);
  };
  for (const where of ["presets", "gear", "system", "sound"]) await opens(`#menu-${where}`, where);
  await opens("#menu-system", "system");
  const under = await page.run(() => UNDER_SYSTEM);
  const further = { preferences: "settings", colors: "look" };
  for (const where of under) {
    const from = further[where];
    if (from) await opens(`#open-${from}`, from);
    await opens(`#open-${where}`, where);
    await opens(`#${where} .back`, from ?? "system");
    if (from) await opens(`#${from} .back`, "system");
  }
  await opens("#menu-sound", "sound");
  await opens("#open-presets", "presets");
  await opens("#preset-list [aria-current]", "sound"); // the one that is playing
  await opens("#open-presets", "presets");
  await opens('#preset-list [data-index="2"]', "sound"); // another one
  assert.deepEqual(await page.run(() => window.risky), []);

  await page.run(() => history.back());
  await page.until("the page before", () => !$("presets").hidden && $("sound").hidden);
  assert.equal(await page.run(() => $("menu-presets").ariaCurrent), "page");
  const before = await page.run(() => history.length);
  await page.goTo("presets");
  assert.equal(await page.run(() => history.length), before, "the page that is open is not opened again");
});

test("going back in the browser before the pedal is there does no harm", async () => {
  await page.before(() => { window.WebSocket = class { close() {} }; });
  await page.open(server.address);
  for (const [address, shows] of [["presets", "presets"], ["no-such-page", "sound"]]) {
    await page.run((a) => { location.hash = a; }, address);
    await page.until(`${shows} is next`, (s) => !$(s).hidden, shows);
    assert.equal(await page.shown("#start"), true);
    assert.equal(await page.shown("#app"), false);
  }
});

test("the placeholder can be used without a pedal", async () => {
  await page.open(server.address);
  await page.until("connected", () => isOnline);
  await page.tell({ simulated: false, problem: "Plug the pedal in." });
  await page.run(() => { window.sent = []; socket.send = (text) => window.sent.push(text); });
  await page.tap("#go-offline");
  assert.equal(await page.text("#offline-text"), "Offline: placeholder presets");
  assert.equal(await page.text("#name"), "Glass Morning");
  assert.equal(await page.shown("#simulator"), false);
  assert.equal(await page.shown("#chain .add"), false);
  assert.equal(await page.shown("#open-menu"), true, "for the colors");

  await page.tap("#snapshots button:nth-child(2)");
  assert.equal((await state()).blocks[1].enabled, true);
  await page.tap(`${card(0)} .switch`);
  assert.equal(await page.text(`${card(0)} .switch`), "Off");
  await page.tap("#snapshots button:nth-child(1)");
  assert.equal(await page.text(`${card(0)} .switch`), "On", "each snapshot has its own switches");
  await openCard(0);
  const before = (await state()).blocks[0].params[0].value;
  await dragBy("#piece-0 .slider", 0.25);
  assert.ok((await state()).blocks[0].params[0].value > before);
  assert.equal(await page.text("#piece-0 output"), (await state()).blocks[0].params[0].value.toFixed(1));
  await dragBy("#tempo .slider", 0.25);
  assert.equal((await state()).tempo, 142);
  for (const [block, to, expected] of [[1, 3, [0, 2, 3, 1, 4, 5, 6]], [1, 2, [0, 1, 2, 3, 4, 5, 6]]]) {
    await page.run((b) => reveal(b), block);
    await page.tap(`${card(block)} button[aria-label^='Move']`);
    await page.run((t) => moveTo(t), to);
    assert.deepEqual(await order(), expected);
  }
  await openCard(0);
  await page.tap(`${card(0)} .remove`);
  await page.tap("#confirm-remove");
  assert.equal(await count(".piece"), 6);
  assert.deepEqual((await state()).blocks.map((b) => b.enabled), [false, true, true, true, true, true]);
  await page.tap("#open-save");
  await page.tap("#confirm-save");
  assert.equal(await page.shown("#open-save"), false, "it is saved");
  await page.tap("#open-rename");
  await page.type("#new-name", "Mine");
  await page.tap("#confirm-rename");
  assert.equal(await page.text("#name"), "Mine");
  await page.tap("#next");
  assert.equal(await page.text("#name"), "Brick House");
  await page.tap("#next");
  await page.run(() => { reveal(0); moving = { block: 0, epoch: state.epoch }; moveTo(3); });
  assert.deepEqual(await order(), [3, 1, 2, 4, 6, 7, 0, 5], "from one path to the other");
  await page.tap("#open-save");
  await lookedUp();
  assert.deepEqual(await listed(), ["Blocks: in other places"], "worked out without the server");
  await page.tap("#cancel-save");
  await page.run(() => send({ type: "select_preset", index: 0 }));
  assert.equal(await page.text("#name"), "Mine");
  assert.equal(await count(".piece"), 6, "as it was saved");

  await visit("presets");
  await page.tap("[data-star='2']");
  await page.tap("[data-star='1']");
  assert.deepEqual(await texts(".star[aria-pressed=true]"), ["★", "★"]);
  await page.tap("[data-star='2']");
  assert.deepEqual(await page.run(() => [...favorites]), [1]);
  await visit("gear");
  assert.ok(await count("#gear-list button") > 50);
  assert.deepEqual(await page.run(() => window.sent), [], "nothing was sent");

  // The pedal is back. Nothing changes until somebody goes back for it.
  await page.tell({ simulated: false, problem: null });
  assert.equal(await page.text("#offline-text"), "Offline. Your pedal is connected.");
  await visit("sound");
  assert.equal(await count(".piece"), 6);
  await page.tap("#leave-offline");
  assert.equal(await page.shown("#offline"), false);
  assert.equal(await page.text("#usb"), "Connected to the HX Stomp XL.");
  await page.tap("#proceed");
  assert.equal(await count(".piece"), 7, "the real one");
  assert.equal(await page.run(() => favorites.size), 0);
});

/** Presets as from a backup: the placeholder's, but for an amp with its cab, wide gaps and a damaged one. */
const ownPresets = async (taken, isFull) => {
  const own = await (await fetch(`${server.address}placeholder`)).json();
  delete own.state;
  own.taken = taken;
  const names = { 0: "My Lead", 1: "My Rhythm", 2: "My Mishap" };
  for (const [index, name] of Object.entries(names)) own.presets[index].name = own.stored[index].name = name;
  // The pretend pedal has only a few. Some tests need more.
  for (let index = 4; isFull && index < 8; index++) {
    const name = `Preset ${index}`;
    own.stored[index] = { ...structuredClone(own.stored[[0, 1, 3][index % 3]]), name };
    own.presets[index].name = name;
  }
  const [first, , broken] = own.stored;
  for (const block of first.blocks) block.position *= 2;
  const amp = first.blocks[3];
  first.blocks.push(
    { ...amp, id: 1003, part_of: amp.id, category: "cab", name: "Its Cab", position: amp.position + 1 },
  );
  for (const { enabled } of first.snapshots) enabled.push(enabled[3]);
  first.snapshot = 1;
  first.blocks[0].params[0].text = "as Line 6 says it";
  Object.assign(broken, { is_damaged: true, blocks: [], assignments: [] });
  for (const snapshot of broken.snapshots) snapshot.enabled = [];
  return own;
};

/** Have the server answer with these. */
const withOwnPresets = async (taken, isFull) => {
  await page.before((own) => {
    window.own = own;
    const ask = window.fetch;
    window.fetch = async (path, options) =>
      (path === "/own-presets" ? new Response(JSON.stringify(window.own)) : ask(path, options));
  }, await ownPresets(taken, isFull));
  await page.open(server.address);
  await page.until("ready", () => isOnline && !$("go-offline").disabled);
};
const DAY = 24 * 60 * 60;

test("the own presets are shown offline, as of the newest backup", async () => {
  await withOwnPresets(1766923200);
  const day = await page.run(() => dayOf(1766923200));
  assert.match(day, /2025/);
  assert.equal(await page.text("#offline-shows"), `Offline shows your presets as they were backed up on ${day}.`);
  await page.run(() => {
    heard.presets = { type: "presets", presets: [{ name: "My Lead" }, { name: "Another" }, { name: "My Mishap" }] };
    heard.favorites = { type: "favorites", presets: [0, 1] };
    heard.notes = { type: "notes", notes: { 0: "Mine", 1: "Not of this one" } };
  });
  await page.tell({ simulated: false, problem: "Plug the pedal in." });
  await page.run(() => { window.sent = []; socket.send = (text) => window.sent.push(text); });
  await page.tap("#go-offline");
  assert.equal(await page.text("#offline-text"), `Offline: your copy from ${day}`);
  assert.equal(await page.text("#name"), "My Lead");
  assert.equal((await state()).snapshot, 1, "the one it was saved with");
  assert.deepEqual(await page.run(() => [[...favorites], notes]), [[0], { 0: "Mine" }], "what is about these presets");
  await openCard(0);
  assert.equal(await page.text("#piece-0 output"), "as Line 6 says it");

  // The cab goes along with its amp.
  const cab = async () => (await state()).blocks.find((b) => b.id === 1003);
  const wasOn = (await cab()).enabled;
  await page.run(() => send({ type: "set_enabled", epoch: state.epoch, block: 3, enabled: !state.blocks[3].enabled }));
  assert.equal((await cab()).enabled, !wasOn);
  const places = () => page.run(() => state.blocks.map((b) => [b.id, b.position]));
  const before = await places();
  await page.run(() => send({ type: "move_block", epoch: state.epoch, block: 3, to: 1 }));
  assert.deepEqual(await places(), before.map(([id, at]) => [id, { 1: 4, 2: 6, 3: 2, 1003: 3 }[id] ?? at]));
  await page.run(() => send({ type: "remove_block", epoch: state.epoch, block: 3 }));
  assert.equal(await cab(), undefined);
  assert.equal(await page.run(() => offline.playing.snapshots.every((s) => s.enabled.length === state.blocks.length)),
    true);

  await page.run(() => send({ type: "select_preset", index: 2 }));
  assert.match(await page.text("#message"), /looks empty here, as its copy/);
  await page.run(() => askToDelete(presets[1]));
  assert.match(await page.text("#delete-text"), /only changes the copy/);
  await page.tap("#cancel-delete");
  assert.deepEqual(await page.run(() => window.sent), [], "nothing was sent");

  await page.tell({ simulated: false, problem: null });
  assert.equal(await page.text("#offline-text"), "Offline copy. Pedal connected.");
  await page.tap("#leave-offline");
  await page.tap("#go-offline");
  assert.equal(await page.text("#name"), "My Lead");
  assert.equal(await count(".piece"), 8, "nothing was kept");
});

test("a new backup brings newer presets for offline", async () => {
  await withOwnPresets(1766923200);
  await page.run((later) => { window.own.taken = later; window.own.presets[0].name = "Newer"; }, 1766923200 + DAY);
  await page.tell({ backups: { ...NONE, latest: 1766923200 + DAY } });
  await page.until("newer ones", () => own.presets[0].name === "Newer");
  // No answer does not take away those that are there.
  await page.run(() => { window.fetch = async () => new Response(null, { status: 500 }); });
  await page.run(() => loadOwn());
  await page.tap("#go-offline");
  assert.equal(await page.text("#name"), "Newer");
});

/** The app around the page, which has these edits already and keeps what it gets. */
const inApp = (edits = null) => page.before((had) => {
  window.calls = [];
  const keep = (now) => {
    window.calls.push(now);
    return window.isFull ? Promise.reject(new Error("full")) : Promise.resolve();
  };
  window.firewalkerApp = { offline: { edits: had, keep } };
}, edits);
const lastKept = () => page.run(() => window.calls.at(-1));
const offlineDo = (command) => page.run((c) => send({ epoch: state.epoch, ...c }), command);
const TAKEN = 1766923200;

test("an app around the page keeps what is changed offline", async () => {
  await inApp();
  await withOwnPresets(TAKEN);
  await page.tell({ simulated: false, problem: "Plug the pedal in." });
  await page.tap("#go-offline");
  assert.equal(await page.text("#offline-text"), "Offline. Changes are not on your pedal.");
  assert.equal(await page.shown("#edited-here"), false);
  assert.equal(await page.run(() => window.calls.length), 0, "looking changes nothing");
  assert.equal(await page.run(() => $("open-put-back").disabled), true);

  // A knob that is turned comes in groups, and its last value in any case.
  const { id: block, params: [{ id: param, min, max }] } = (await state()).blocks[0];
  const first = (min + max) / 2;
  await page.run((command, values) => {
    for (const value of values) send({ ...command, epoch: state.epoch, value });
  }, { type: "set_param", block, param }, [first, max]);
  assert.deepEqual([await page.shown("#edited"), await page.shown("#edited-here")], [true, false], "one says enough");
  await page.until("it is kept", () => window.calls.length === 1);
  const { format, slots } = await lastKept();
  assert.deepEqual([format, Object.keys(slots), slots[0].taken, slots[0].snapshot], [1, ["0"], TAKEN, 1]);
  assert.deepEqual(slots[0].base, await page.run(() => window.own.stored[0]), "untouched");
  assert.deepEqual(slots[0].stored, slots[0].base);
  assert.equal(slots[0].playing.blocks[0].params[0].value, max);
  await offlineDo({ type: "set_param", block, param, value: max });
  await offlineDo({ type: "set_param", block, param, value: first + 0.01 });
  await page.run(() => dispatchEvent(new PointerEvent("pointerup", { pointerId: 7 })));
  assert.equal((await lastKept()).slots[0].playing.blocks[0].params[0].value, first + 0.01, "once it is let go");
  await page.run(() => { window.calls.length = 1; });
  await offlineDo({ type: "set_param", block, param, value: first });
  await page.run(() => dispatchEvent(new Event("pagehide")));
  assert.equal((await lastKept()).slots[0].playing.blocks[0].params[0].value, first, "before the page is gone");

  // With the saved version playing, the changes are still what is kept.
  await offlineDo({ type: "compare", saved: true });
  await offlineDo({ type: "compare", saved: false });
  assert.equal(await page.run(() => window.calls.length), 2);
  await page.tap("#open-save");
  await page.until("the question", () => $("save").open);
  assert.match(await page.text("#save-text"), /Your changes are saved only on this phone, not on the pedal\.$/);
  await page.tap("#confirm-save");
  const saved = (await lastKept()).slots[0];
  assert.equal(saved.playing, undefined);
  assert.equal(await page.shown("#edited-here"), true);
  assert.equal(saved.stored.blocks[0].params[0].value, first);

  // What goes to other slots is an edit of those. What is as before is none.
  await offlineDo({ type: "rename", name: "Better" });
  await offlineDo({ type: "copy_preset", from: 0, to: 9, name: "Better" });
  await offlineDo({ type: "delete_preset", index: 1 });
  assert.deepEqual(Object.keys((await lastKept()).slots), ["0", "1", "9"]);
  const left = await page.run(() => {
    const listed = presets;
    presets = presets.map((p) => ({ ...p, unused: false }));
    send({ type: "delete_preset", index: 2, epoch: state.epoch });
    presets = listed;
    return offline.stored[2].name === listed[2].name && $("message").textContent;
  });
  assert.equal(left, "Nothing was deleted. Offline, this needs another slot that is empty.");
  await page.run(() => say(""));
  await visit("presets");
  assert.match(await page.text('[data-index="0"]'), /Better\s*Changed here$/);
  assert.equal(await page.shown("#choose-moved"), false);
  await page.run(() => askToDelete(presets[0]));
  assert.match(await page.text("#delete-text"), /Everything you changed in it on this phone will be lost\.$/);
  await page.run(() => $("delete").close());
  await visit("sound");
  await page.tap("#open-put-back");
  assert.match(await page.text("#put-back-text"), /^This brings back “My Lead”, as it was backed up on /);
  await page.tap("#cancel-put-back");
  await page.tap("#open-put-back");
  await page.tap("#confirm-put-back");
  assert.equal(await page.text("#name"), "My Lead");
  assert.equal(await page.shown("#edited-here"), false);
  assert.deepEqual(Object.keys((await lastKept()).slots), ["1", "9"]);

  // A phone without room says so, and the next change brings all of them again.
  await page.run(() => { window.isFull = true; });
  await offlineDo({ type: "set_tempo", bpm: 99 });
  await page.until("the trouble", () => /^Your phone could not keep this change/.test($("message").textContent));
  await page.run(() => { window.isFull = false; });
  const isAtOnce = await page.run(() => {
    send({ type: "set_tempo", epoch: state.epoch, bpm: 98 });
    const count = window.calls.length;
    $("leave-offline").click();
    return window.calls.length === count + 1;
  });
  assert.ok(isAtOnce, "leaving keeps it");
  assert.match(await page.text("#offline-shows"), /\. 3 presets have changes that are only on this phone\./);
  assert.equal((await lastKept()).slots[0].playing.tempo, 98);
  await page.tap("#go-offline");
  assert.equal((await state()).tempo, 98);
});

test("offline says early that what switches a block cannot be sent, and it can be changed back", async () => {
  await enter();
  await openAssigned(1);
  assert.equal(await page.shown("#assign-offline"), false);
  await page.tap("#close-assign");
  await inApp();
  await withOwnPresets(TAKEN, true);
  await page.tap("#go-offline");
  const before = (await state()).assignments;
  const { id } = (await state()).blocks.find((block) => block.part_of === null);
  await page.run((i) => openAssign(state.blocks.find((block) => block.id === i)), id);
  assert.equal(await page.text("#assign-offline"),
    "If you change something here, this preset cannot be sent to the pedal yet.");
  await offlineDo({ type: "assign_switch", block: id, number: 7 });
  assert.notDeepEqual((await state()).assignments, before);
  await offlineDo({ type: "undo" });
  assert.deepEqual((await state()).assignments, before);
});

test("kept edits come back, also over a newer backup", async () => {
  const own = await ownPresets(TAKEN);
  const base = own.stored[1];
  const stored = { ...structuredClone(base), name: "Mine now" };
  const playing = { ...structuredClone(stored), tempo: 77 };
  await inApp({ format: 1, slots: {
    1: { taken: TAKEN - DAY, base, stored, playing, snapshot: 2 },
    999: { taken: TAKEN, base, stored },
  } });
  await withOwnPresets(TAKEN);
  await page.run(() => { own.stored[1].name = own.presets[1].name = "Newer"; own.stored[3].name = "Also newer"; });
  await page.tap("#go-offline");
  const { preset, tempo, snapshot, edited } = await state();
  assert.deepEqual([preset, tempo, snapshot, edited], [1, 77, 2, true], "where it was left");
  assert.equal(await page.text("#name"), "Mine now");
  await offlineDo({ type: "select_preset", index: 3, discard: true });
  const { slots } = await lastKept();
  assert.deepEqual([slots[1].playing, slots[1].base.name, slots[1].taken], [undefined, base.name, TAKEN - DAY]);
  await offlineDo({ type: "set_tempo", bpm: 66 });
  await offlineDo({ type: "save_as", to: 9, name: "Slower" });
  const { 3: left, 9: made } = (await lastKept()).slots;
  assert.deepEqual([left, made.stored.name, made.stored.tempo, made.playing], [undefined, "Slower", 66, undefined]);
  await page.tap("#open-put-back");
  assert.match(await page.text("#put-back-text"), /^The slot was empty on .* “Slower” is only on this phone/);
  await page.tap("#cancel-put-back");
  await offlineDo({ type: "put_back", index: 1 });
  assert.equal(await page.run(() => presets[1].name), base.name, "what the edit began from");
  assert.equal((await lastKept()).slots[1], undefined);
  await page.tap("#leave-offline");
  await page.tap("#go-offline");
  assert.equal(await page.run(() => presets[1].name), "Newer", "once it is no edit any more");
});

test("an edit keeps the fingerprint of what it began from", async () => {
  const own = await ownPresets(TAKEN);
  const edited = (index, more) => {
    const base = own.stored[index];
    return { taken: TAKEN, base, stored: { ...base, name: `Mine ${index}` }, ...more };
  };
  // From before there were any: of this backup, of an older one, and one that never was in it like that.
  const slots = {
    0: edited(0), 1: edited(1, { taken: TAKEN - DAY }), 3: edited(3, { base: { ...own.stored[3], tempo: 41 } }),
    4: edited(4, { fingerprint: "its own" }), 5: edited(5),
  };
  await inApp({ format: 1, slots });
  await withOwnPresets(TAKEN);
  assert.equal(await page.run(() => window.calls.length), 0, "this server does not know any");
  await page.tap("#go-offline");
  await offlineDo({ type: "select_preset", index: 6 });
  await offlineDo({ type: "rename", name: "Mine 6" });
  assert.equal("fingerprint" in (await lastKept()).slots[6], false);
  await page.tap("#leave-offline");

  // While Offline is open, and the phone cannot keep it at first.
  await page.tap("#go-offline");
  await page.run(() => { window.isFull = true; say(""); });
  const calls = await page.run(async () => {
    window.own.fingerprints = own.presets.map((_, index) => (index === 5 ? null : `of ${index}`));
    const before = window.calls.length;
    await loadOwn();
    await loadOwn();
    return window.calls.length - before;
  });
  assert.equal(calls, 1, "once is enough");
  assert.equal(await page.text("#message"), "", "nobody changed anything");
  await offlineDo({ type: "select_preset", index: 0, discard: true });
  await page.run(async () => {
    const { id, params: [{ id: param, min, max }] } = state.blocks[0];
    send({ type: "set_param", epoch: state.epoch, block: id, param, value: (min + max) / 2 });
    say("");
    delete kept.slots[6].fingerprint;
    await loadOwn();
  });
  await page.until("the trouble", () => /^Your phone could not keep this change/.test($("message").textContent));
  await page.run(() => { window.isFull = false; });
  await offlineDo({ type: "select_preset", index: 0, discard: true });
  await offlineDo({ type: "set_tempo", bpm: 70 });
  const kept = async () => Object.entries((await lastKept()).slots).map(([index, edit]) => [index, edit.fingerprint]);
  const known = [["0", "of 0"], ["1", undefined], ["3", undefined], ["4", "its own"], ["5", null], ["6", "of 6"]];
  assert.deepEqual(await kept(), known);

  await page.tap("#leave-offline");

  // They stay as they are with a newer backup, and a new edit has one from the start.
  await page.run(async (later) => {
    Object.assign(window.own, { taken: later, fingerprints: own.presets.map((_, index) => `later ${index}`) });
    await loadOwn();
  }, TAKEN + DAY);
  await page.tap("#go-offline");
  await offlineDo({ type: "select_preset", index: 0 });
  await offlineDo({ type: "set_tempo", bpm: 71 });
  await offlineDo({ type: "save" });
  await offlineDo({ type: "copy_preset", from: 0, to: 9, name: "Another" });
  assert.deepEqual(await kept(), [...known, ["9", "later 9"]]);
});

test("edits come back whatever the order of their parts, and with the last name", async () => {
  const turnedAround = (value) => (Array.isArray(value) ? value.map(turnedAround)
    : value && typeof value === "object"
      ? Object.fromEntries(Object.entries(value).reverse().map(([key, part]) => [key, turnedAround(part)])) : value);
  const { stored: [base] } = await ownPresets(TAKEN);
  const other = turnedAround(base);
  await inApp({ format: 1, slots: {
    0: { taken: TAKEN, base, stored: other, playing: { ...other, tempo: base.tempo + 1 }, snapshot: 0 },
  } });
  await withOwnPresets(TAKEN);
  assert.match(await page.text("#offline-shows"), /\. 1 preset has changes that are only on this phone\./);
  await page.tap("#go-offline");
  await offlineDo({ type: "set_tempo", bpm: base.tempo });
  assert.equal((await state()).edited, false, "changed back");
  await page.run(() => dispatchEvent(new Event("pagehide")));
  assert.deepEqual((await lastKept()).slots, {});

  await offlineDo({ type: "set_tempo", bpm: base.tempo + 1 });
  await offlineDo({ type: "compare", saved: true });
  await offlineDo({ type: "rename", name: "Better" });
  const { stored, playing } = (await lastKept()).slots[0];
  assert.deepEqual([stored.name, playing.name, playing.tempo], ["Better", "Better", base.tempo + 1]);
});

/** A server that takes offline edits, and answers each with the next of `window.answers`. */
const withTaker = async (isAsked = false) => {
  await page.before(() => {
    window.posted = [];
    window.answers = [];
    const before = window.fetch;
    window.fetch = async (path, options) => {
      if (path !== "/offline-edits") return before(path, options);
      if (options.method !== "POST") return Response.json({ takes: true, blocks: window.builds });
      const edit = JSON.parse(options.body);
      if (edit.only_check) return Response.json(window.checks?.[edit.slot] ?? { answer: "ready", words: "Fine." });
      window.posted.push(edit);
      const answer = window.answers.shift() ?? {};
      if (answer === "lost") throw new TypeError("no line");
      const done = { answer: "done", fingerprint: `new ${edit.slot}`, at: 2e9, words: "It is there." };
      return Response.json({ ...done, ...answer });
    };
  });
  await withOwnPresets(TAKEN, true);
  await page.run(() => {
    window.told = [];
    socket.send = (text) => window.told.push(JSON.parse(text));
    window.own.fingerprints = own.presets.map((_, index) => `of ${index}`);
  });
  await page.run(() => loadOwn());
  // It asks at once. Most tests open the list with the button instead.
  if (!isAsked) await page.run(() => { $("ask-sending").close(); });
};
/** The words in the list of what is to be sent, by slot. */
const sendingRows = () => page.run(() => [...document.querySelectorAll(".sending-row")].map((row) => row.innerText));
/** Tap the button with these words in the list. */
const answerRow = async (words) => {
  await page.run((text) => {
    const all = [...document.querySelectorAll(".sending-answers button")];
    const button = all.find((b) => b.textContent.startsWith(text));
    button.focus();
    button.click();
  }, words);
  await page.until("it is sent", () => !isSending);
};
const sendThem = async () => {
  await page.tap("#send-edits");
  await page.until("all are sent", () => !isSending);
};
const posted = () => page.run(() => window.posted);

test("what was changed offline is sent when somebody asks for it", async () => {
  const own = await ownPresets(TAKEN, true);
  const edited = (index, change, more) => {
    const base = own.stored[index];
    return { taken: TAKEN, fingerprint: `of ${index}`, base, stored: { ...structuredClone(base), ...change },
      copied_from: null, ...more };
  };
  const empty = { ...own.stored[9], name: "New Preset", blocks: [], assignments: [] };
  const other = structuredClone(own.stored[4]);
  other.blocks[0].params[0].value += 0.01;
  other.snapshots[1].enabled[0] = !other.snapshots[1].enabled[0];
  other.snapshots[1].name = "Solo";
  await inApp({ format: 1, slots: {
    0: edited(0, { tempo: 77 }, { playing: { ...own.stored[0], tempo: 78 }, snapshot: 0 }),
    1: edited(1, empty),
    3: edited(3, { blocks: own.stored[3].blocks.slice(1) }),
    4: edited(4, { blocks: other.blocks, snapshots: other.snapshots, name: "Better" }),
    5: edited(5, { name: "Höher" }),
    6: edited(6, {}, { playing: { ...own.stored[6], tempo: 61 }, snapshot: 0 }),
    7: { ...edited(7, { name: "Not noted" }), copied_from: undefined },
  } });
  await withTaker();
  assert.equal(await page.text("#open-sending"), "Send changes to the pedal…");
  await page.tap("#open-sending");
  const rows = (await sendingRows()).join("\n\n");
  assert.match(rows, /My Lead\s+Only what you saved is sent\.[^]*\s+Tempo\s+[\d.]+ → 77/);
  assert.match(rows, /My Rhythm\s+Deletes “My Rhythm” from the pedal\./);
  assert.match(rows, /This server cannot send presets with added, replaced, moved or removed blocks\./);
  assert.match(rows, /Better\s+Name\s+\S.* → Better\s+\S.*\s+(on → off|off → on) in snapshot 2\s+\S/);
  assert.match(rows, /Snapshot 2\s+.* → Solo/);
  assert.match(rows, /Höher[^]*The pedal can only show plain letters/);
  assert.match(rows, /You have not saved these changes yet\./);
  assert.match(rows, /may be a copy of another preset/);
  assert.equal(await page.text("#send-edits"), "Send 2 presets", "a preset is not deleted without a tick");
  await page.tap('[data-slot="4"] input');
  assert.equal(await page.text("#send-edits"), "Send 1 preset");
  await page.tap('[data-slot="4"] input');
  await page.tap('[data-slot="1"] input');
  assert.equal(await page.text("#send-edits"), "Send 2 presets, delete 1");
  await sendThem();
  assert.equal(await page.text("#sending-text"), "3 presets are done. The others are still only on this phone.");
  const sent = await posted();
  assert.deepEqual(sent.map(({ slot, what, fingerprint }) => [slot, what, fingerprint]),
    [[0, "change", "of 0"], [1, "delete", "of 1"], [4, "change", "of 4"]]);
  assert.ok(sent[0].id && sent[0].id !== sent[1].id);
  assert.equal(sent[0].stored.tempo, 77, "not what is not saved");
  assert.deepEqual(await page.run(() => window.told), [{ type: "back_up" }], "once, at the end");

  // They stay until a backup has them, but are no news any more.
  const { slots } = await lastKept();
  assert.deepEqual([slots[0].sent.fingerprint, slots[0].playing.tempo, slots[0].fingerprint], ["new 0", 78, "new 0"]);
  assert.deepEqual([slots[4].sent, slots[4].base.name], [{ fingerprint: "new 4", at: 2e9, before: null }, "Better"]);
  await page.tap("#close-sending");
  await page.until("it counts again", () => /\. 5 presets have changes/.test($("offline-shows").textContent));
  await page.tap("#go-offline");
  assert.equal(await page.run(() => presets[4].name), "Better");
  assert.equal(await page.shown("#open-sending"), false);
  await page.tap("#leave-offline");
  await page.run(async () => {
    window.own.fingerprints[0] = "new 0";
    await loadOwn();
  });
  const after = (await lastKept()).slots;
  assert.deepEqual([after[0].sent, after[0].playing.tempo, Boolean(after[4].sent)], [undefined, 78, true]);
  await page.run(async () => {
    window.own.taken = 2e9 + 1;
    await loadOwn();
  });
  assert.deepEqual(Object.keys((await lastKept()).slots), ["0", "3", "5", "6", "7"], "also if it has changed since");
});

test("nothing that nobody here has seen is replaced without a question", async () => {
  const own = await ownPresets(TAKEN, true);
  const tempo = (index, more) => ({ taken: TAKEN, fingerprint: `of ${index}`, base: own.stored[index],
    stored: { ...own.stored[index], tempo: 77 }, copied_from: null, ...more });
  await inApp({ format: 1, slots: {
    0: tempo(0), 1: tempo(1), 3: tempo(3, { fingerprint: null }), 4: tempo(4),
    5: { ...tempo(5), stored: { ...own.stored[9], name: "New Preset", blocks: [], assignments: [] } },
  } });
  await withTaker();
  const now = { name: "Theirs", fingerprint: "theirs", is_blank: false, moved_to: 2 };
  await page.run((there) => {
    const words = "01A has changed.";
    window.answers = [
      { answer: "ask", why: "changed", now: there, words }, { answer: "ask", why: "changed", now: there, words },
      { answer: "ask", why: "unknown", now: there, words }, { answer: "ask", why: "playing", now: there, words },
      { answer: "ask", why: "changed", now: { ...there, is_blank: true }, words },
    ];
  }, now);
  await page.tap("#open-sending");
  await page.tap('[data-slot="5"] input');
  await sendThem();
  const asked = () => page.run(() => [...document.querySelectorAll(".sending-row")]
    .map((row) => [...row.querySelectorAll("button")].map((b) => b.textContent.replace(/\d\d[A-D]$/, "…"))));
  assert.deepEqual(await asked(), [
    ["Not now", "Replace the one on the pedal", "Keep both, put mine in …"],
    ["Not now", "Replace the one on the pedal", "Keep both, put mine in …"],
    ["Not now", "Replace the one on the pedal"], ["Not now", "Send it now"], ["Not now", "Delete “Theirs”"],
  ]);
  assert.equal(await page.text("#sending-text"), "5 presets need an answer from you.");
  const [first] = await sendingRows();
  assert.match(first, /“Theirs” now\. The version .* is in 01C now\. If you replace that, it is backed up first\./);
  assert.match((await sendingRows())[4], /02B on the pedal is empty now\./);
  assert.equal(await page.run(() => $("send-edits").disabled), true);
  assert.deepEqual(await page.run(() => window.told), []);

  // Yes, but by now it plays. Both yeses go along.
  const nextAsks = (why) => page.run((ask) => { window.answers = [ask]; }, { answer: "ask", why, now, words: "Well." });
  await nextAsks("playing");
  await answerRow("Replace the one");
  await answerRow("Send it now");
  const last = (await posted()).at(-1);
  assert.deepEqual([last.slot, last.replace, last.even_playing], [0, "theirs", true]);

  // Keep both: the slot was taken meanwhile, so it asks with another one.
  await nextAsks("taken");
  await answerRow("Keep both");
  await answerRow("Keep both");
  const both = (await posted()).at(-1);
  assert.deepEqual([both.only_if_blank, both.fingerprint, both.replace], [true, "of 1", undefined]);
  assert.notEqual(both.slot, 1);
  const { slots } = await lastKept();
  assert.deepEqual([slots[1], slots[both.slot].sent.fingerprint], [undefined, `new ${both.slot}`]);
  await answerRow("Not now");
  assert.equal(await page.run(() => document.activeElement.className), "sending-row", "the focus stays");
  assert.ok((await lastKept()).slots[3], "it stays on the phone");
  await page.tap("#close-sending");
  await page.until("what was sent is backed up", () => window.told.length);
  assert.deepEqual(await page.run(() => window.told), [{ type: "back_up" }]);
});

test("the list shows each change with its value before and now, and a new question is never out of sight", async () => {
  await page.size(320, 568);
  const own = await ownPresets(TAKEN, true);
  const edited = (index, change) => {
    const stored = structuredClone(own.stored[index]);
    change(stored);
    return { taken: TAKEN, fingerprint: `of ${index}`, base: own.stored[index], stored, copied_from: null };
  };
  const turn = (param) => { param.value = param.value === param.max ? param.min : param.max; param.text = null; };
  const slots = {
    0: edited(0, (stored) => {
      const block = stored.blocks.findIndex(({ params }) => params.filter((p) => !p.options.length).length > 5);
      stored.blocks[block].params.filter((p) => !p.options.length).slice(0, 6).forEach(turn);
      for (const snapshot of stored.snapshots) snapshot.enabled[block] = !snapshot.enabled[block];
    }),
    1: edited(1, (stored) => { stored.blocks.splice(0, 1); stored.snapshots.forEach((s) => s.enabled.shift()); }),
    3: edited(3, (stored) => { stored.blocks[0].position += 20; }),
    4: edited(4, (stored) => { stored.something = "new"; }),
    5: edited(5, (stored) => {
      stored.tempo = 77;
      stored.footswitches = [];
      for (const at of [0, 2]) stored.snapshots[at].enabled[0] = !stored.snapshots[at].enabled[0];
    }),
  };
  slots[7] = edited(7, (stored) => { stored.blocks[0].model += "Stereo"; stored.tempo += 0.01; });
  // An app may keep the parts of a preset in another order.
  const turnedRound = (part) => (Array.isArray(part) ? part.map(turnedRound) : part && typeof part === "object"
    ? Object.fromEntries(Object.entries(part).reverse().map(([key, value]) => [key, turnedRound(value)])) : part);
  slots[6] = { ...edited(6, () => {}), stored: { ...turnedRound(own.stored[0]), name: "Twin" }, copied_from: "of 0" };
  assert.ok(own.stored[0].assignments.length);
  // Snapshots can differ already, and then a block is not switched the same way in all.
  slots[0].base = structuredClone(slots[0].base);
  slots[0].base.snapshots.forEach((s) => s.enabled.fill(true));
  const isTurned = slots[0].stored.blocks.findIndex((b, i) => b.params.some((p, at) =>
    p.value !== slots[0].base.blocks[i].params[at].value));
  slots[0].stored.snapshots.forEach((s) => s.enabled.forEach((_, i) => { s.enabled[i] = i !== isTurned; }));
  await inApp({ format: 1, slots });
  await withTaker();
  await page.tap("#open-sending");
  const changes = (slot) => page.run((index) => [...document.querySelectorAll(`[data-slot="${index}"] .changes li`)]
    .flatMap(({ children: [what, ...hows] }) => hows.map((how) => [what.textContent, how.textContent])), slot);
  const [first, ...others] = await changes(0);
  assert.equal(first[1], "on → off", "in all snapshots, so none is named");
  assert.equal(others.length, 2, "only a few at first");
  for (const [what, how] of others) {
    assert.equal(what, first[0], "each says of which block");
    assert.match(how, /^\S.* \S+.* → \S+/);
  }
  assert.equal(await page.run(() => document.querySelectorAll('[data-slot="0"] .changes li').length), 1,
    "the block is named once");
  const more = '[data-slot="0"] .more-changes';
  assert.equal(await page.text(more), "Show 4 more changes");
  await page.run((button) => { document.querySelector(button).focus(); }, more);
  await page.tap(more);
  assert.equal((await changes(0)).length, 7);
  assert.equal(await page.shown(more), false);
  assert.equal(await page.run(() => document.activeElement.dataset.slot), "0", "the focus stays");
  assert.deepEqual((await changes(1)).map(([, how]) => how), ["removed"]);
  assert.deepEqual(await changes(3), [["Blocks", "in other places"]]);
  assert.deepEqual(await changes(4), [["Some settings", "changed"]]);
  const [tempo, ...rest] = (await changes(5)).map((change) => change.join(" "));
  assert.match(tempo, /^Tempo [\d.]+ → 77$/);
  assert.match(rest[0], / (on → off|off → on) in snapshots 1 and 3$/);
  assert.match((await sendingRows()).join(), /If you never played one of the other snapshots on/);
  assert.deepEqual(rest.slice(1), ["Footswitches and pedals do something else"]);
  assert.equal(await page.run(() => document.documentElement.scrollWidth), 320);

  const seventh = (await changes(7)).map(([, how]) => how);
  assert.deepEqual(seventh, ["slightly different", "another model with the same name"]);
  assert.deepEqual(await changes(6), []);
  assert.match(await page.run(() => document.querySelector('[data-slot="6"]').innerText),
    /A copy of “My Lead”\. It replaces “Preset 6”\.$/);

  // The question goes to the top, and the list goes there too.
  for (const slot of [0, 4]) await page.tap(`[data-slot="${slot}"] input`);
  const now = { name: "Theirs", fingerprint: "theirs", is_blank: false, moved_to: null };
  await page.run((ask) => { window.answers = [ask]; }, { answer: "ask", why: "changed", now, words: "It changed." });
  await page.run(() => { $("sending-list").scrollTop = $("sending-list").scrollHeight; });
  assert.ok(await page.run(() => $("sending-list").scrollTop > 0));
  await sendThem();
  assert.equal(await page.run(() => $("sending-list").scrollTop), 0);
  const isSeen = () => document.querySelector(".sending-answers").getBoundingClientRect().bottom
    <= $("sending-list").getBoundingClientRect().bottom;
  assert.ok(await page.run(isSeen), "and the answers are in sight");
  const isSaid = () => page.run(() => document.querySelector('[data-slot="5"]').innerText
    .includes("Compared with the version you started from:"));
  assert.ok(await isSaid());
  await page.run((ask) => { window.answers = [ask]; }, { answer: "ask", why: "playing", now, words: "It plays." });
  await answerRow("Replace the one on the pedal");
  assert.ok(await isSaid(), "also with the next question");
  await answerRow("Not now");
  assert.ok(await isSaid(), "the pedal still has another one");
});

test("the list writes values as the pedal does, and never mixes them with others", async () => {
  const own = await ownPresets(TAKEN, true);
  const knob = { id: 0, name: "Drive", value: 0.35, text: "3.5", min: 0, max: 1, step: 0.01, unit: "", options: [] };
  const [block] = own.stored[1].blocks;
  const params = [knob, { ...knob, id: 3, name: "Mix" }];
  Object.assign(block, { name: "Loud", based_on: null, model: "An_Amp", params });
  const turned = (index, value) => {
    const stored = structuredClone(own.stored[index]);
    stored.blocks[0].params.forEach((param, i) => Object.assign(param, { value: [value, 0.25][i], text: null }));
    return { taken: TAKEN, fingerprint: `of ${index}`, base: own.stored[index], stored, copied_from: null };
  };
  await inApp({ format: 1, slots: { 1: turned(1, 0.75) } });
  await withTaker();
  await page.run(() => {
    const before = window.fetch;
    window.asked = [];
    window.texts = null;
    window.fetch = async (path, options) => {
      if (path !== "/offline-edits/values") return before(path, options);
      const all = JSON.parse(options.body);
      const mine = all.filter(([model]) => model === "An_Amp");
      window.asked.push(mine);
      const texts = all.map((one) => (mine.includes(one) ? window.texts?.[mine.indexOf(one)] : "1"));
      return window.texts ? Response.json(texts) : new Response("", { status: 404 });
    };
  });
  const hows = () => page.run(() => [...document.querySelectorAll(".changes span")].map((how) => how.textContent));
  await page.tap("#open-sending");
  await page.until("it has asked", () => window.asked.length);
  assert.deepEqual(await hows(), ["Drive turned up", "Mix turned down"], "an older server does not know it");
  assert.deepEqual(await page.run(() => window.asked), [[["An_Amp", 0, 0.75], ["An_Amp", 3, 0.25]]]);
  await page.tap("#close-sending");
  await page.run(() => { window.texts = ["7.5", null]; });
  await page.tap("#open-sending");
  await page.until("the words are there", () => document.querySelector(".changes").textContent.includes("7.5"));
  assert.deepEqual(await hows(), ["Drive 3.5 → 7.5", "Mix turned down"]);
  for (const _ of ["it learns the last one", "it knows them all"]) {
    await page.tap("#close-sending");
    await page.run(() => { window.texts = ["2.5"]; });
    await page.tap("#open-sending");
    await page.until("all is known", () => document.querySelector(".changes").textContent.includes("Mix 3.5 → 2.5"));
  }
  assert.equal(await page.run(() => window.asked.length), 3, "what is known is not asked for again");
});

test("the list says what each preset was made from, and when all is sent", async () => {
  const own = await ownPresets(TAKEN, true);
  const as = (index, stored, more) => ({ taken: TAKEN, fingerprint: `of ${index}`, base: own.stored[index],
    stored: { ...own.stored[index], ...stored }, copied_from: null, ...more });
  const forked = { lane: 1, position: 2, blocks: own.stored[3].blocks };
  await inApp({ format: 1, slots: {
    8: as(8, { ...own.stored[3], name: "Twin", tempo: 77 }, { copied_from: "of 3" }),
    9: as(9, { ...own.stored[3], name: "Lost Twin" }, { copied_from: "long gone" }),
    10: as(10, { blocks: forked.blocks, name: "From Nothing" }),
    3: { ...as(3, { tempo: 77 }), base: { ...own.stored[3], fork: { split: 1, join: 3 } } },
  } });
  await withTaker();
  await page.tap("#open-sending");
  const rows = await sendingRows();
  assert.match(rows[0], /cannot send presets with added/, "a path was taken away");
  assert.match(rows[1], /Twin\s+A copy of “.*”\s+Tempo\s+[\d.]+ → 77$/);
  assert.match(rows[2], /Lost Twin\s+A copy of another preset$/);
  assert.match(rows[3], /From Nothing\s+New in an empty slot\s+This server cannot send presets/);
  for (const slot of [3, 10]) await page.run((index) => { delete kept.slots[index]; }, slot);
  const now = { name: "Theirs", fingerprint: "theirs", is_blank: false, moved_to: null };
  const next = (why) => page.run((ask) => { window.answers = [ask]; }, { answer: "ask", why, now, words: "Well." });
  await next("taken");
  await page.run(() => { sendAll(chosenEdits().map((index) => [index])); return sendAll([[9]]); });
  await page.until("both are through", () => !isSending);
  assert.equal(await page.text("#sending-text"), "1 preset needs an answer from you.");
  const origins = (await posted()).map(({ slot, copied_from: from }) => [slot, from]);
  assert.deepEqual(origins, [[8, "of 3"], [9, "long gone"]]);
  await page.run(() => sendAll([[8]]));
  assert.equal(await page.text("#sending-text"), "All your changes are on the pedal.");
  assert.match((await sendingRows()).join(), /Twin/);

  // What is deleted is called that in every question.
  await page.run(([base, taken]) => {
    const stored = { ...own.stored[11], name: "New Preset" };
    kept.slots[1] = { taken, fingerprint: "of 1", base, stored, copied_from: null };
    leftOut.clear();
    drawSending();
  }, [own.stored[1], TAKEN]);
  assert.equal(await page.text("#send-edits"), "Delete 1 preset");
  await next("changed");
  await sendThem();
  assert.match((await sendingRows())[0], /It has “Theirs” now\. If you delete that, it is backed up first\./);
  await next("playing");
  await answerRow("Delete “Theirs”");
  await answerRow("Delete it now");
  const last = (await posted()).at(-1);
  assert.deepEqual([last.what, last.replace, last.even_playing], ["delete", "theirs", true]);
  assert.match((await sendingRows()).join(), /The old one is under Earlier versions\./);

  // With another name alone, the server keeps no earlier version.
  await page.run(([base, taken]) => {
    kept.slots = { 2: { taken, fingerprint: "of 2", base, stored: { ...base, name: "Renamed" }, copied_from: null } };
    outcomes.clear();
    drawSending();
  }, [own.stored[2], TAKEN]);
  await sendThem();
  const renamed = (await sendingRows()).join();
  assert.match(renamed, /Renamed/);
  assert.doesNotMatch(renamed, /Earlier versions/);
});

test("once the pedal is there, it asks whether to send what was changed offline", async () => {
  await page.size(390, 760);
  const own = await ownPresets(TAKEN, true);
  const as = (index, more) => ({ taken: TAKEN, fingerprint: `of ${index}`, base: own.stored[index],
    stored: { ...own.stored[index], tempo: 77 }, copied_from: null, ...more });
  await inApp({ format: 1, slots: { 0: as(0), 1: as(1) } });
  const open = () => page.run(() => document.querySelector("dialog[open]")?.id);
  await withTaker(true);
  await page.until("it asks", () => $("ask-sending").open);
  assert.equal(await page.text("#ask-sending-title"), "You changed 2 presets offline");
  assert.equal(await page.run(() => document.activeElement.id), "send-later", "the harmless one first");
  await page.until("a finger on its way is over", () => !$("review-edits").disabled);
  assert.equal(await page.text("#review-edits"), "Review and send");

  // Without an answer, it asks again. With one, it does not.
  await page.tell({ problem: "Plug the pedal in." });
  assert.equal(await open(), undefined);
  assert.equal(await page.run(() => $("open-sending").disabled), true);
  await page.tell({ problem: null });
  assert.equal(await open(), "ask-sending");
  await page.tap("#send-later");
  await page.tell({ problem: "Plug the pedal in." });
  await page.tell({ problem: null });
  assert.equal(await open(), undefined);
  const places = () => page.run(() => ["open-sending", "proceed"].map((id) => $(id).getBoundingClientRect().top));
  const [send, proceed] = await places();
  assert.ok(send > 0 && send < proceed, "it is above the other buttons");

  // Not while somebody plays, and not when they are taken back to where they were.
  await page.run(() => { hasAskedToSend = false; });
  await page.tap("#proceed");
  await page.tell({ problem: "Plug the pedal in." });
  await page.tell({ problem: null });
  assert.equal(await page.shown("#start"), false);
  assert.equal(await open(), undefined);

  // Somebody can still be in Offline when the pedal is there.
  await page.run(() => toStart());
  await page.tap("#send-later");
  await page.tap("#go-offline");
  assert.equal(await page.text("#offline-text"), "Offline. Your pedal is here, but not your changes.");
  await page.tell({ problem: "Plug the pedal in." });
  assert.equal(await page.text("#offline-text"), "Offline. Changes are not on your pedal.");
  await page.tell({ problem: null });
  await page.tap("#leave-offline");
  await page.until("it can be answered", () => !$("review-edits").disabled);
  await page.tap("#review-edits");
  assert.equal(await open(), "sending");
  await page.tap("#close-sending");

  // Nobody is asked about what cannot be sent. The list says why.
  await page.run(() => {
    delete kept.slots[1];
    const [edit] = Object.values(kept.slots);
    Object.assign(edit, { stored: edit.base, playing: { ...edit.base, tempo: 78 }, snapshot: 0 });
  });
  await page.tap("#go-offline");
  await page.tap("#leave-offline");
  assert.equal(await open(), undefined);
  assert.equal(await page.run(() => $("open-sending").disabled), false);
});

test("it does not ask over the Live page, and never twice for an update", async () => {
  const own = await ownPresets(TAKEN, true);
  await inApp({ format: 1, slots: { 0: { taken: TAKEN, fingerprint: "of 0", base: own.stored[0],
    stored: { ...own.stored[0], tempo: 77 }, copied_from: null } } });
  await page.before(() => {
    const before = window.fetch;
    window.fetch = (path, options) => (path === "/build"
      ? Promise.resolve(new Response(sessionStorage.getItem("version") ?? "older")) : before(path, options));
  });
  await withTaker(true);
  await page.until("it asks", () => $("ask-sending").open);
  const unplug = () => page.tell({ problem: "Plug the pedal in." });
  const now = () => page.run(() => [$("ask-sending").open, started]);

  // An update loads the page again, and notes where somebody was.
  await unplug();
  await page.run(() => {
    place = { page: "sound", scrolled: 0, at: Date.now(), cards: [], openIn: null, isEditing: false };
  });
  await page.tell({ problem: null });
  assert.deepEqual(await now(), [false, true], "they go on playing");

  // After a longer time, they stay on the start page.
  await unplug();
  await page.run(() => { left.at -= 2 * STILL_THERE; });
  await page.tell({ problem: null });
  assert.deepEqual(await now(), [true, false]);

  // The question does not keep an old page, which would send to a newer server.
  await page.run(() => {
    window.isOld = true;
    sessionStorage.setItem("version", "newer");
    checkBuild();
  });
  await page.until("the new page asks", () => !window.isOld && document.readyState === "complete"
    && $("ask-sending").open);
});

test("an app that was opened without the server asks once it is there", async () => {
  const own = await ownPresets(TAKEN, true);
  await inApp({ format: 1, slots: { 0: { taken: TAKEN, fingerprint: "of 0", base: own.stored[0],
    stored: { ...own.stored[0], tempo: 77 }, copied_from: null } } });
  await page.before(() => {
    const before = window.fetch;
    window.says = null;
    window.fetch = async (path, options) => {
      if (path !== "/offline-edits") return before(path, options);
      if (!window.says) throw new TypeError("no line");
      return window.says === 200 ? Response.json({ takes: true }) : new Response("", { status: window.says });
    };
  });
  await withOwnPresets(TAKEN, true);
  await page.until("the page is there", () => isOnline && own);
  const again = (status) => page.run(async (now) => {
    window.says = now;
    connect();
    await new Promise((done) => { socket.addEventListener("open", done); });
    await askWhetherTaken();
    return [$("ask-sending").open, $("open-sending").hidden, $("open-sending").disabled];
  }, status);
  assert.deepEqual(await again(null), [false, false, true], "no answer is not a no");
  assert.deepEqual(await again(502), [false, false, true]);
  await again(200);
  await page.until("it asks", () => $("ask-sending").open);
  await page.tap("#send-later");
  assert.deepEqual(await again(404), [false, true, true], "a server that is too old");
});

/** An app with a change, whose server answers nothing at all, not even the live connection, until `isThere`. */
async function withNobodyThere() {
  const theirs = await ownPresets(TAKEN, true);
  await inApp({ format: 1, slots: { 0: { taken: TAKEN, fingerprint: "of 0", base: theirs.stored[0],
    stored: { ...theirs.stored[0], tempo: 77 }, copied_from: null } } });
  theirs.fingerprints = theirs.presets.map((_, index) => `of ${index}`);
  await page.before((answer) => {
    const [Socket, before] = [window.WebSocket, window.fetch];
    window.isThere = false;
    window.asked = [];
    window.WebSocket = class {
      static OPEN = 1;
      constructor(url) {
        if (window.isThere) return new Socket(url);
        setTimeout(() => this.onclose?.({}), 20);
      }
      close() {}
      send() {}
    };
    window.fetch = async (path, options) => {
      if (!window.isThere) throw new TypeError("no line");
      window.asked.push(path);
      if (path === "/own-presets") return Response.json(answer);
      return path === "/offline-edits" ? Response.json({ takes: true }) : before(path, options);
    };
  }, theirs);
  await page.open(server.address);
}

test("an app that was opened while nothing answers has all of it once the server is there", async () => {
  await withNobodyThere();
  await page.until("it tried", () => retryTimer);
  assert.deepEqual(await page.run(() => [placeholder, own, $("go-offline").disabled]), [null, null, true]);
  await page.run(() => { window.isThere = true; });
  await page.until("it asks", () => $("ask-sending").open);
  await page.until("Offline works, too", () => !$("go-offline").disabled);
  assert.equal(await page.run(() => window.asked.filter((path) => path === "/placeholder").length), 1);
});

test("who goes offline after an update is not taken to another page later", async () => {
  await withNobodyThere();
  await page.run(async () => {
    window.isThere = true;
    clearTimeout(retryTimer);
    await loadPlaceholder();
    place = { page: "sound", scrolled: 0, at: Date.now(), cards: [], openIn: null, isEditing: false };
  });
  await page.tap("#go-offline");
  await page.run(() => connect());
  await page.until("online", () => isOnline);
  await page.tap("#leave-offline");
  await page.until("it asks", () => $("ask-sending").open);
  await page.run(() => receive(heard.state));
  assert.equal(await page.shown("#start"), true);
});

test("the pedal builds presets with other blocks after one yes for all", async () => {
  const own = await ownPresets(TAKEN, true);
  const as = (index, change) => ({ taken: TAKEN, fingerprint: `of ${index}`, base: own.stored[index],
    stored: { ...own.stored[index], ...change }, copied_from: null });
  const without = (index) => as(index, {
    blocks: own.stored[index].blocks.slice(1),
    snapshots: own.stored[index].snapshots.map((s) => ({ ...s, enabled: s.enabled.slice(1) })),
  });
  await inApp({ format: 1, slots: { 0: as(0, { tempo: 77 }), 1: without(1), 3: without(3), 4: without(4) } });
  await withTaker();
  await page.run(() => {
    window.builds = true;
    window.checks = { 4: { answer: "refused", words: "The pedal cannot add that." } };
    return askWhetherTaken();
  });
  await page.tap("#open-sending");
  await page.until("it says what cannot be built", () =>
    document.querySelector('[data-slot="4"]').textContent.includes("cannot add that"));
  const rows = await sendingRows();
  assert.match(rows[1], /The pedal has to build this one\./);
  assert.doesNotMatch(rows[0] + rows[3], /has to build/);
  assert.equal(await page.text("#send-edits"), "Send 3 presets");
  await page.tap("#send-edits");
  assert.equal(await page.text("#build-title"), "The pedal builds 2 presets");
  assert.equal(await page.shown("#build-tries"), false);
  await page.tap("#build-later");
  await page.run(() => { state.tries = [1]; });
  await page.tap("#send-edits");
  assert.match(await page.text("#build-tries"), /has one try\. It will be gone, so save it first/);
  await page.tap("#build-later");
  await page.run(() => { state.tries = [1, 2]; });
  await page.tap("#send-edits");
  assert.match(await page.text("#build-tries"), /has 2 tries\. They will be gone, so save what you/);
  await page.tap("#build-later");
  assert.deepEqual(await posted(), [], "nothing happens without a yes");

  // What holds all of them up is said before anybody turns the amp down.
  await page.tap("#close-sending");
  await page.run(() => { window.checks = { 1: { answer: "wait", words: "None is blank." } }; });
  await page.tap("#open-sending");
  await page.until("it says so", () => $("sending-text").textContent === "None is blank.");
  await page.tap("#close-sending");
  const left = await page.run(async () => {
    hindrance = "";
    await learnWhatCanBeBuilt();
    return hindrance;
  });
  assert.equal(left, "", "an answer that comes after the list was closed changes nothing");
  await page.run(() => { window.checks = { 4: { answer: "refused", words: "The pedal cannot add that." } }; });
  await page.tap("#open-sending");
  await page.until("it is known again", () => $("send-edits").textContent === "Send 3 presets");

  // Somebody has heard enough after the first one that is built.
  await page.run(() => {
    const answer = window.fetch;
    window.fetch = (path, options) => {
      if (window.posted.length === 1) {
        window.said = $("sending-text").textContent;
        $("stop-sending").click();
        window.stops = $("stop-sending").textContent;
      }
      return answer(path, options);
    };
  });
  assert.ok(await page.run(() => $("stop-sending").hidden));
  await page.tap("#send-edits");
  await page.tap("#build-now");
  await page.until("it has stopped", () => !isSending);
  assert.deepEqual((await posted()).map(({ slot, even_building: yes }) => [slot, yes]), [[0, undefined], [1, true]]);
  assert.deepEqual(await page.run(() => [window.said, window.stops]),
    ["Building and sending 01B, 2 of 3. You can hear it. Leave the pedal alone.", "Stopping after this one…"]);
  assert.equal(await page.text("#send-edits"), "Send 1 preset");

  // The phone could not know of this one.
  const now = { name: "Theirs", fingerprint: "theirs", is_blank: false, moved_to: null };
  await page.run((ask) => { window.answers = [ask]; sendAll([[3]]); },
    { answer: "ask", why: "building", now, words: "The pedal has to build it." });
  await page.until("it asks", () => !isSending);
  await answerRow("Build it now");
  assert.equal((await posted()).at(-1).even_building, true);
  await page.tap("#close-sending");
});

test("the list says which preset is being sent", async () => {
  const own = await ownPresets(TAKEN, true);
  const as = (index) => ({ taken: TAKEN, fingerprint: `of ${index}`, base: own.stored[index],
    stored: { ...own.stored[index], tempo: 77 }, copied_from: null });
  await lamp(true);
  await inApp({ format: 1, slots: { 0: as(0), 1: as(1) } });
  await withTaker();
  await page.tap("#open-sending");
  assert.deepEqual(await lit(), []);
  const said = await page.run(async () => {
    const answer = window.fetch;
    const heard = [];
    window.fetch = (path, options) => {
      if (options?.method === "POST") heard.push($("sending-text").textContent, window.lamps.at(-1)?.released);
      return answer(path, options);
    };
    $("send-edits").click();
    while (isSending) await new Promise((done) => { setTimeout(done, 10); });
    return [...heard, $("sending-text").textContent];
  });
  // The screen stays on, as a phone that sleeps would stop it.
  assert.deepEqual(said, ["Sending 01A, 1 of 2…", false, "Sending 01B, 2 of 2…", false,
    "All your changes are on the pedal."]);
  assert.deepEqual(await lit(), [false], "it may go off again");
});

test("an answer that makes no sense does not lock the list", async () => {
  const own = await ownPresets(TAKEN, true);
  const edit = { taken: TAKEN, fingerprint: "of 0", base: own.stored[0], stored: { ...own.stored[0], tempo: 77 },
    copied_from: null };
  await inApp({ format: 1, slots: { 0: edit } });
  await withTaker();
  await page.run(() => {
    const answer = window.fetch;
    window.fetch = (path, options) => (
      options?.method === "POST" ? Promise.resolve(Response.json(null)) : answer(path, options));
  });
  await page.tap("#open-sending");
  await sendThem();
  assert.match((await sendingRows())[0], /The server did not answer\./);

  // Whatever else goes wrong, it can be closed.
  await page.run(async () => {
    const before = sendEdit;
    sendEdit = () => Promise.reject(new Error("This is a test."));
    await sendAll([[0]]).catch(() => {});
    sendEdit = before;
  });
  assert.deepEqual(await page.run(() => [isSending, $("close-sending").disabled]), [false, false]);
  await page.tap("#close-sending");
});

test("nothing can be changed offline while it is being sent, and trying again is no second copy", async () => {
  const own = await ownPresets(TAKEN, true);
  const as = (index, stored, more) => ({ taken: TAKEN, fingerprint: `of ${index}`, base: own.stored[index],
    stored: { ...own.stored[index], ...stored }, copied_from: null, ...more });
  const old = as(4, { ...own.stored[1], name: "Old Copy" });
  delete old.copied_from;
  await inApp({ format: 1, slots: { 0: as(0, { tempo: 77 }), 4: old } });
  await withTaker();
  await page.tap("#open-sending");
  await page.run(() => {
    const answer = window.fetch;
    window.fetch = async (path, options) => {
      if (options?.method === "POST" && window.held) await window.held;
      return answer(path, options);
    };
    window.held = new Promise((done) => { window.letGo = done; });
    $("send-edits").click();
  });
  assert.equal(await page.run(() => $("close-sending").disabled), true);
  assert.equal(await page.text("#sending-text"), "Sending 01A…");
  await page.until("it says that this can take a while", () => (
    $("sending-text").textContent.endsWith("up to a minute. Your changes are safe on this phone.")));
  const closes = () => page.run(() => $("sending").dispatchEvent(new Event("cancel", { cancelable: true })));
  assert.equal(await closes(), false, "Escape does not close it");
  await page.run(() => {
    $("sending").close(); // a browser may still do that
    $("go-offline").click();
  });
  assert.deepEqual(await page.run(() => [offline, $("sending").open]), [null, true]);
  const now = { name: "Theirs", fingerprint: "theirs", is_blank: false, moved_to: null };
  await page.run((there) => {
    window.answers = [{ answer: "ask", why: "changed", now: there, words: "Well." }];
    window.held = null;
    window.letGo();
  }, now);
  await page.until("it is through", () => !isSending);
  assert.equal(await closes(), true);

  // No answer to "Keep both": the same goes to the same slot again.
  await page.run(() => { window.answers = ["lost"]; });
  await answerRow("Keep both");
  await sendThem();
  const [, first, second] = await posted();
  assert.ok(first.only_if_blank && first.slot !== 0);
  assert.deepEqual(second, first);

  // Nobody knows what the old one was made from, so nobody knows that of its copy either.
  await page.tap("#close-sending");
  await page.tap("#go-offline");
  await offlineDo({ type: "copy_preset", from: 4, to: 9, name: "Old Copy" });
  const { slots } = await lastKept();
  assert.equal(slots[9].stored.name, "Old Copy");
  assert.deepEqual([4, 9].filter((slot) => "copied_from" in slots[slot]), []);
});

test("one that the server cannot read does not hold up the others", async () => {
  const own = await ownPresets(TAKEN, true);
  const edited = (index) => ({ taken: TAKEN, fingerprint: `of ${index}`, base: own.stored[index],
    stored: { ...own.stored[index], tempo: 77 }, copied_from: null });
  await inApp({ format: 1, slots: { 0: edited(0), 1: edited(1) } });
  await withTaker();
  await page.run(() => {
    const answer = window.fetch;
    window.fetch = (path, options) => (options?.method === "POST" && JSON.parse(options.body).slot === 0
      ? Promise.resolve(new Response("", { status: 422 })) : answer(path, options));
  });
  await page.tap("#open-sending");
  await sendThem();
  const rows = await sendingRows();
  assert.match(rows[0], /The server cannot read this one\./);
  assert.match(rows[1], /My Rhythm\s+It is there\./);
  assert.equal(await page.run(() => $("send-edits").disabled), true, "it is not offered again");
});

test("sending stops where it cannot go on, and nothing is lost", async () => {
  const own = await ownPresets(TAKEN, true);
  const edited = (index) => ({ taken: TAKEN, fingerprint: `of ${index}`, base: own.stored[index],
    stored: { ...own.stored[index], tempo: 77 }, copied_from: null });
  await inApp({ format: 1, slots: { 0: edited(0), 1: edited(1) } });
  await withTaker();
  await page.run(() => { window.answers = ["lost"]; });
  await page.tap("#open-sending");
  await sendThem();
  assert.match((await sendingRows())[0], /The server did not answer\..*The ones after it were not sent\./);
  const [{ id }] = await posted();
  assert.equal((await lastKept()).slots[0].id, id, "the phone has it, also after it was closed");
  await page.run(() => { window.answers = [{ answer: "refused", words: "Not this one." }]; });
  await sendThem();
  const all = await posted();
  assert.deepEqual(all.map((edit) => edit.slot), [0, 0, 1]);
  assert.equal(all[1].id, id, "the same again");
  assert.match((await sendingRows()).join(), /Not this one\./);
  await page.tell({ problem: "Plug the pedal in." });
  assert.equal(await page.text("#sending-text"), "The pedal is not connected right now.");
  assert.equal(await page.run(() => $("send-edits").disabled), true);
  await page.tap("#close-sending");
  assert.equal(await page.run(() => $("open-sending").disabled), true);

  // What is changed again gets another name, and a copy says of what it is.
  await page.tap("#go-offline");
  await offlineDo({ type: "copy_preset", from: 3, to: 9, name: "Copy" });
  await offlineDo({ type: "copy_preset", from: 9, to: 10, name: "Copy" });
  const copies = (await lastKept()).slots;
  assert.deepEqual([copies[9].copied_from, copies[10].copied_from, copies[0].id], ["of 3", "of 3", id]);
  await offlineDo({ type: "set_tempo", bpm: 78 });
  await offlineDo({ type: "save" });
  assert.equal((await lastKept()).slots[0].id, undefined);
  await offlineDo({ type: "rename", name: "Höher" });
  assert.equal(await page.text("#message"), "The pedal can only show plain letters, numbers and signs.");
  await offlineDo({ type: "delete_preset", index: 9 });
  assert.equal((await lastKept()).slots[9], undefined);
});

test("a preset that the backup could not read is left alone in the app", async () => {
  await inApp();
  await withOwnPresets(TAKEN);
  const index = await page.run(() => {
    const at = own.stored.findIndex((p) => p.is_damaged);
    own.stored[at].name = own.presets[at].name = "New Preset";
    return at;
  });
  await page.tap("#go-offline");
  await page.run(() => listOffline());
  assert.equal(await page.run((at) => presets[at].unused, index), false, "nobody knows what is in it");
  await offlineDo({ type: "copy_preset", from: index, to: 9, name: "x" });
  await offlineDo({ type: "select_preset", index });
  for (const command of [{ type: "rename", name: "x" }, { type: "set_tempo", bpm: 99 }]) {
    await offlineDo(command);
    assert.match(await page.text("#message"), /in the backup cannot be read, so it cannot be changed/);
  }
  assert.equal(await page.run(() => window.calls.length), 0);
});

test("edits of a newer app are left alone", async () => {
  await inApp({ format: 2, things: [] });
  await withOwnPresets(TAKEN);
  await page.tap("#go-offline");
  assert.match(await page.text("#message"), /^The changes on this phone were made with a newer version/);
  await offlineDo({ type: "set_tempo", bpm: 99 });
  await offlineDo({ type: "save" });
  await page.tap("#leave-offline");
  assert.equal(await page.run(() => window.calls.length), 0);
});

test("edits without their presets are not forgotten", async () => {
  const [base] = (await ownPresets(TAKEN)).stored;
  await inApp({ format: 1, slots: { 0: { taken: TAKEN, base, stored: { ...base, name: "Mine" } } } });
  await page.open(server.address);
  await page.until("the placeholder", () => !$("go-offline").disabled);
  await page.tap("#go-offline");
  assert.match(await page.text("#message"), /^Your changes are still on this phone/);
  await page.tell({ simulated: false, problem: "Plug the pedal in." });
  assert.equal(await page.text("#offline-text"), "Offline: placeholder presets. Changes are not kept.");
  await offlineDo({ type: "rename", name: "Nobody's" });
  assert.equal(await page.run(() => window.calls.length), 0);
});

test("what the copy does not know cannot be changed in the app", async () => {
  await inApp();
  await withOwnPresets(TAKEN);
  await page.run(() => {
    const [first] = own.stored;
    const { id, params: [param] } = first.blocks[0];
    first.assignments = [{ block: id, param: param.id, controller: { kind: "snapshots" }, travel: null }];
  });
  await page.tap("#go-offline");
  await openCard(0);
  assert.match(await page.text("#piece-0"), /Snapshots change this knob, so it needs the pedal\./);
  assert.equal(await page.run(() => document.querySelectorAll("#piece-0 .param .helix").length), 1);
  await page.run(() => openAssign(state.blocks[0]));
  const menus = await page.run(() => [...document.querySelectorAll("#control-rows > div > .param > select")]
    .map((select) => [select.disabled, [...select.options].some((option) => option.value === "snapshots")]));
  assert.deepEqual(menus.slice(0, 2), [[true, true], [false, false]]);
  await page.run(() => $("assign").close());
  const { blocks: [{ id: block, params: [{ id: param, max }, { id: another }] }] } = await state();
  for (const [command, reason] of [
    [{ type: "set_param", block, param, value: max }, /^Knobs that snapshots change need the pedal/],
    [{ type: "assign_control", block, param: another, controller: { kind: "snapshots" } }, /^Knobs that snapshots/],
    [{ type: "copy_snapshot", from: 0, to: 1 }, /does not have all of their values/],
    [{ type: "set_favorite", index: 3, starred: true }, /^Your server keeps favorites and notes/],
    [{ type: "set_note", index: 3, note: "x" }, /^Your server keeps favorites and notes/],
    [{ type: "move_preset", from: 0, to: 1, swap: true }, /^Presets cannot be moved/],
  ]) {
    await offlineDo(command);
    assert.match(await page.run(() => $("message").textContent), reason);
  }
  await page.tap("#open-snapshot");
  await page.tap("#snapshot-copies button");
  assert.match(await page.text("#message"), /does not have all of their values/, "and not that it is being done");
  assert.equal(await page.shown("#add-note"), false);
  assert.equal(await page.run(() => window.calls.length), 0);
  assert.equal(await page.run(() => offline.before.length), 0);
});

/** Choose something in the list of gear, as in `"With cab: Fender Bassman"`. */
const choose = async (start) => {
  await page.until("the list", () => $("models").open);
  await page.run((label) => document.querySelector(`#model-list [aria-label^="${label}"]`).click(), start);
};
/** What plays, short enough to compare: each block's name, place, and whether it is on in each snapshot. */
const built = () => page.run(() => offline.playing.blocks.map(({ name, lane, position }, i) =>
  [name, lane, position, offline.playing.snapshots.map((s) => Number(s.enabled[i])).join("")]));
const spotsNow = () => page.run(() => state.spots.map(({ lane, position }) => [lane, position]));
const numberOf = (id) => page.run((wanted) => models.find((m) => m.id === wanted).choices[0].model, id);

test("a preset is built from an empty slot in the app, without the server", async () => {
  await inApp();
  await withOwnPresets(TAKEN);
  await page.tap("#go-offline");
  const index = await page.run(() => presets.find(isNew).index);
  await offlineDo({ type: "select_preset", index });
  await page.run(() => { window.fetch = () => Promise.reject(new Error("no network")); });
  assert.deepEqual(await spotsNow(), [[0, 6]], "in the middle");
  await page.tap("#chain .add");
  await choose("With cab: ");
  const [amp, cab] = await built();
  assert.deepEqual([amp.slice(1), cab.slice(1)], [[0, 6, "1111"], [0, 7, "1111"]]);
  assert.deepEqual(await spotsNow(), [[0, 2], [0, 10]]);

  await page.tap("#chain .add:last-child");
  await choose("Stereo: ");
  assert.match(await page.text("#message"), /^Your pedal may not have enough processing power/);
  await page.tap("#open-save");
  await page.until("the question", () => $("save").open);
  assert.match(await page.text("#save-text"), /not on the pedal\. Your pedal may not have enough processing power/);
  await page.run(() => $("save").close());
  await page.run(() => document.querySelector("#chain .add").click());
  await choose("Mono: ");
  const names = (await built()).map(([name, , position]) => [position, name]).sort(([a], [b]) => a - b);
  assert.deepEqual(names.map(([position]) => position), [2, 6, 7, 10]);
  const kept = (await lastKept()).slots[index];
  assert.equal(kept.playing.blocks.length, 4);
  assert.equal(kept.stored.blocks.length, 0);
  assert.equal(new Set(kept.playing.blocks.map((b) => b.id)).size, 4);

  // At the start, the others move up. A wah comes as the pedal brings it: off, on a footswitch and a pedal.
  const wah = await numberOf("HD2_WahUKWah846");
  const ids = await page.run(() => ({ first: wholeBlocks().sort((a, b) => a.position - b.position)[0].id,
    spot: state.spots.at(-1).id }));
  await offlineDo({ type: "add_block", spot: ids.spot, before: ids.first, model: wah, cab: null });
  assert.deepEqual((await built()).at(-1), ["UK Wah 846", 0, 2, "0000"]);
  const { assignments } = await state();
  assert.deepEqual(assignments.map(({ controller }) => controller),
    [{ kind: "footswitch", number: 8 }, { kind: "pedal", number: 1 }]);
  assert.ok(assignments.every((a) => a.block === ids.spot));

  // All of it is undone one by one, and made again.
  await offlineDo({ type: "undo" });
  assert.equal((await built()).length, 4);
  await offlineDo({ type: "redo" });

  // There is room for eight, and that is said.
  const gate = await numberOf("HD2_GateNoiseGate");
  while ((await spotsNow()).length) {
    const spot = await page.run(() => state.spots[0].id);
    await offlineDo({ type: "add_block", spot, model: gate, cab: null });
  }
  assert.equal(await page.run(() => wholeBlocks().length), 8);
  assert.deepEqual(await page.run(() => wholeBlocks().map((b) => b.position).sort((a, b) => a - b)),
    [0, 2, 4, 6, 8, 10, 12, 14]);
  assert.equal(await page.shown("#full"), true);
  await page.run(() => { $("message").textContent = ""; });
  await offlineDo({ type: "add_block", spot: 1, model: 99999, cab: null });
  assert.match(await page.text("#message"), /^This phone does not know that block yet/);
});

test("a new block never has the number of one that was removed", async () => {
  await inApp();
  await withOwnPresets(TAKEN);
  await page.tap("#go-offline");
  const ids = () => page.run(() => state.blocks.map((b) => b.id));
  const before = await ids();
  // The lowest number, which a new one would take.
  const first = 1;
  assert.ok(before.includes(first));
  await offlineDo({ type: "remove_block", block: first });
  // Also once that is saved, as the pedal still has the old one.
  await offlineDo({ type: "save" });
  const gate = await numberOf("HD2_GateNoiseGate");
  await offlineDo({ type: "add_block", spot: await page.run(() => state.spots[0].id), model: gate, cab: null });
  assert.equal((await built()).at(-1)[0], "Noise Gate");
  assert.ok(!before.includes((await ids()).at(-1)), "a number of its own");
  // Not one that the pedal could have given either, as the phone may not have the original of a copy any more.
  assert.ok((await ids()).at(-1) >= 100);
  // A copy in another slot has the numbers of its original.
  const empty = await page.run(() => presets.find(isNew).index);
  await offlineDo({ type: "select_preset", index: empty, discard: true });
  const isKnown = await page.run((id) => {
    Object.assign(offline.bases[offline.preset], { copied_from: "of 0" });
    Object.assign(own, { fingerprints: own.stored.map((_, i) => `of ${i}`) });
    return usedIds(offline.playing).has(id);
  }, first);
  assert.equal(isKnown, true);
});

test("blocks are added to two paths in the app", async () => {
  await inApp();
  await withOwnPresets(TAKEN);
  await page.run(() => {
    const [first] = own.stored;
    const [one, two, three] = first.blocks.filter((b) => b.part_of === null);
    Object.assign(first, { fork: { split: 4, join: 10 }, blocks: [one, two, three], assignments: [] });
    for (const snapshot of first.snapshots) snapshot.enabled = [true, true, false];
    Object.assign(one, { lane: 0, position: 0 });
    Object.assign(two, { lane: 0, position: 4 });
    Object.assign(three, { lane: 1, position: 6 });
  });
  await page.tap("#go-offline");
  // Not beside a block, and not past the end of a path.
  assert.deepEqual(await spotsNow(), [[0, 2], [0, 8], [1, 8], [0, 12]]);
  const ids = await page.run(() => ({ beside: state.spots[2].id, near: state.spots[1].id, one: state.blocks[0].id }));
  const gate = await numberOf("HD2_GateNoiseGate");
  await offlineDo({ type: "add_block", spot: ids.beside, model: gate, cab: null });
  assert.deepEqual((await built()).at(-1), ["Noise Gate", 1, 8, "1111"]);

  // A block moves to a free place too.
  await offlineDo({ type: "undo" });
  await offlineDo({ type: "move_block", block: ids.one, to: ids.near });
  assert.deepEqual((await built()).map(([, lane, position]) => [lane, position]), [[0, 8], [0, 4], [1, 6]],
    "nobody gets out of the part beside the other path");
  await offlineDo({ type: "undo" });
  await page.run(() => { offline.playing.blocks[0].position = 8; show(offlineState()); });
  await offlineDo({ type: "move_block", block: ids.one, to: await page.run(() => state.blocks[1].id) });
  assert.deepEqual((await built()).map(([, lane, position]) => [lane, position]), [[0, 4], [0, 8], [1, 6]]);

  // Without anything on it, there is no second path.
  await offlineDo({ type: "remove_block", block: await page.run(() => state.blocks[2].id) });
  assert.equal((await state()).fork, null);
  assert.ok((await spotsNow()).every(([lane]) => lane === 0));
  await offlineDo({ type: "undo" });
  assert.deepEqual((await state()).fork, { split: 4, join: 10 });
});

test("a block is changed for another in the app", async () => {
  await inApp();
  await withOwnPresets(TAKEN);
  await page.tap("#go-offline");
  const wah = await numberOf("HD2_WahUKWah846");
  const was = (await built()).length;
  const amp = await page.run(() => state.blocks.find((b) => b.category === "amp").id);
  const now = () => page.run((id) => offline.playing.blocks.find((b) => b.id === id), amp);
  const knob = (block, name) => block.params.find((p) => p.name === name).value;
  // The placeholder's amp has knobs of its own.
  await offlineDo({ type: "change_block", block: amp, model: await numberOf("HD2_AmpBrit2204"), cab: null });
  await offlineDo({ type: "save" });
  const first = await now();
  const drive = first.params.find((p) => p.name === "Drive");
  const master = first.params.find((p) => p.name === "Master");
  await offlineDo({ type: "assign_control", block: amp, param: drive.id, controller: { kind: "pedal", number: 1 } });
  await offlineDo({ type: "assign_switch", block: amp, number: 3 });
  await offlineDo({ type: "set_param", block: amp, param: drive.id, value: 0.33 });
  await offlineDo({ type: "set_param", block: amp, param: master.id, value: 0.11 });
  await offlineDo({ type: "set_enabled", block: amp, enabled: false });
  await openCard(amp);

  // One after another with the arrows. The knobs stay, but not how loud it is, and it stays off.
  await page.tap(`#piece-${amp} [data-step="1"]`);
  const second = await now();
  assert.notEqual(second.name, first.name);
  assert.ok(Math.abs(knob(second, "Drive") - 0.33) < 0.001);
  assert.notEqual(knob(second, "Master"), 0.11);
  const isOn = () => page.run((id) => state.blocks.find((b) => b.id === id).enabled, amp);
  assert.equal(await isOn(), false);
  const controllers = (await state()).assignments.filter((a) => a.block === amp).map((a) => a.controller.kind);
  assert.deepEqual(controllers, ["footswitch"], "it has other knobs now");
  const [bass] = second.params.filter((p) => p.name === "Bass");
  await offlineDo({ type: "set_param", block: amp, param: bass.id, value: 0.12 });
  await page.tap(`#piece-${amp} [data-step="1"]`);
  await page.tap(`#piece-${amp} [data-step="-1"]`);
  assert.deepEqual([(await now()).name, knob(await now(), "Bass")], [second.name, 0.12], "as it was left");
  await page.tap(`#piece-${amp} [data-step="1"]`);
  const { snapshot } = await state();
  await offlineDo({ type: "select_snapshot", index: 3 - snapshot });
  await page.tap(`#piece-${amp} [data-step="-1"]`);
  assert.equal((await state()).snapshot, 3 - snapshot, "nobody asked for another one");
  assert.equal((await state()).can_redo, true);
  await offlineDo({ type: "save" });
  await page.tap(`#piece-${amp} [data-step="1"]`);
  const edited = (await lastKept()).slots[0];
  const nameIn = ({ blocks }) => blocks.find((b) => b.id === amp).name;
  assert.notEqual(nameIn(edited.playing), nameIn(edited.stored));
  await offlineDo({ type: "undo" });
  assert.equal((await state()).edited, false, "what was saved is not undone along with it");

  // One from the list is remembered for the arrows too. One that was only passed by is not.
  await page.run(() => { offline.replaced = []; });
  const loud = (await now()).params.find((p) => p.name === "Master").id;
  await offlineDo({ type: "set_param", block: amp, param: loud, value: 0.07 });
  const here = (await now()).name;
  const goTo = async (wanted, step) => offlineDo({ type: "change_block", block: amp, cab: null, keep: true, step,
    model: await page.run((name) => models.find((m) => m.name === name).choices[1].model, wanted) });
  await goTo("US Double Nrm", false);
  await goTo("Tweed Blues Nrm", true);
  await goTo(here, true);
  assert.equal(knob(await now(), "Master"), 0.07);
  await offlineDo({ type: "set_param", block: amp, param: drive.id, value: 0.44 });
  await goTo("Tweed Blues Nrm", true);
  assert.ok(Math.abs(knob(await now(), "Drive") - 0.44) < 0.001, "not as when it was passed by");

  // Once a block was added before it, as on the server, none is remembered.
  await page.run((model) => send({ type: "add_block", epoch: state.epoch, model, cab: null, spot: state.spots[0].id,
    before: offline.playing.blocks.find((b) => b.part_of === null).id }), wah);
  await goTo(here, true);
  assert.notEqual(knob(await now(), "Master"), 0.07);
  await offlineDo({ type: "undo" });
  await offlineDo({ type: "undo" });

  // The same switch again is no change.
  await offlineDo({ type: "assign_switch", block: 0, number: 2 });
  await offlineDo({ type: "save" });
  await offlineDo({ type: "assign_switch", block: amp, number: 3 });
  assert.equal((await state()).edited, false);

  // From the list, with a cab and without. It is on then, and its cab too.
  await page.tap(`#piece-${amp} .all-amps`);
  await choose("With cab: ");
  const [, its] = await page.run((id) => offline.playing.blocks.filter((b) => isPartOf(b, id)), amp);
  assert.equal(its.category, "cab");
  assert.equal(await isOn(), true);
  const paired = await built();
  await page.tap(`#piece-${amp} [data-step="1"]`);
  assert.equal((await built()).length, paired.length, "it comes with its own cab");
  await page.tap(`#piece-${amp} [data-step="-1"]`);
  assert.deepEqual(await built(), paired);
  await page.run(() => { $("keep-knobs").checked = false; });
  await offlineDo({ type: "change_block", block: amp, model: wah, cab: null, keep: false });
  assert.equal((await now()).name, "UK Wah 846");
  const { blocks: after, snapshots } = await page.run(() => offline.playing);
  assert.ok(snapshots.every((s) => s.enabled.length === after.length));
  assert.equal(after.length, was);
  await offlineDo({ type: "save" });
  await page.run((id) => send({ type: "remove_block", epoch: state.epoch, block: id }), amp);
  assert.equal(await now(), undefined);
  await page.tap("#open-save");
  await page.until("the question", () => $("save").open);
  assert.match(await page.text("#save-text"), /not on the pedal\.$/, "fewer blocks need less power");
});

test("offline, each value of each knob is written as the server writes it", async () => {
  await inApp();
  await withOwnPresets(TAKEN);
  await page.until("how they are written", () => newBlocks);
  const [asked, wrong] = await page.run(async () => {
    const all = Object.values(newBlocks).flatMap(({ block }) => block.params.filter((p) => !p.options.length)
      .flatMap((param) => Array.from({ length: 41 }, (_, i) => {
        const value = Math.fround(param.min + (param.max - param.min) * i / 40);
        return [block, param, param.step === 1 ? Math.round(value) : value];
      })));
    const right = [];
    for (let at = 0; at < all.length; at += 400) {
      const some = all.slice(at, at + 400).map(([block, param, value]) => [block.model, param.id, value]);
      const body = JSON.stringify(some);
      const headers = { ...OWN_MARK.headers, "content-type": "application/json" };
      right.push(...await (await fetch("/offline-edits/values", { method: "POST", headers, body })).json());
    }
    const both = all.map(([block, param, value], i) =>
      [block.model, param.name, value, writtenHere(block, param, value), right[i]]);
    return [both.length, both.filter(([,,, here, there]) => here !== there)];
  });
  assert.ok(asked > 1000, `only ${asked}`);
  assert.deepEqual(wrong.slice(0, 20), [], `${wrong.length} of ${asked}`);
});

test("numbers are put into patterns as the server does it", async () => {
  await enter();
  const written = await page.run(() => [["%.1f", 7.25], ["%.1f", 7.75], ["%+.1f dB", 2], ["%+.1f dB", -2], ["%+d", 3],
    ["%d %%", -0.4], ["%03d", 5], ["%03d", -5], ["%4d", -5], ["Center", 3], ["%.0f", 2.5], ["%f", 7]]
    .map(([pattern, value]) => inPattern(pattern, value)));
  assert.deepEqual(written, ["7.2", "7.8", "+2.0 dB", "-2.0 dB", "+3", "0 %", "005", "-05", "  -5", "Center",
    "2", "7"]);
  assert.deepEqual(await page.run(() => [3, 0.5, 0.126, -1.25].map(shortened)), ["3", "0.5", "0.13", "-1.25"]);
  const own = await page.run(() => {
    const range = { min: 0, max: 5 };
    ways.set("mine", new Map([[0, { ...range, first: 1, words: ["Low", "High"] }],
      [1, { ...range, factor: 2, plus: 1, pieces: [{}] }], [2, range]]));
    return [[0, 2], [0, 3], [1, 0.25], [2, 1], [3, 1], [1, 0.25, 10]].map(([id, value, max = 5]) =>
      writtenHere({ model: "mine" }, { id, min: 0, max, options: [] }, value));
  });
  assert.deepEqual(own, ["High", null, "1.5", null, null, null]);
});

test("offline, a turned knob shows its value as the pedal writes it", async () => {
  await inApp();
  await withOwnPresets(TAKEN);
  await page.tap("#go-offline");
  // The placeholder presets count from 0 to 10 themselves.
  const [block, param] = await page.run(() => {
    const has = offline.playing.blocks.find((b) => b.params.some((p) => p.max === 10 && ways.get(b.model)?.has(p.id)));
    return [has.id, has.params.find((p) => p.max === 10 && ways.get(has.model).has(p.id)).id];
  });
  await offlineDo({ type: "set_param", block, param, value: 5.8 });
  const now = () => page.run((b, p) => state.blocks.find((x) => x.id === b).params.find((x) => x.id === p).text, block,
    param);
  assert.equal(await now(), null);
  await page.run((b, p) => {
    for (const preset of [offline.playing, offline.stored[state.preset]]) {
      const has = preset.blocks.find((x) => x.id === b);
      has.params[has.params.findIndex((x) => x.id === p)] =
        structuredClone(Object.values(newBlocks).find(({ block: known }) => known.model === has.model).block.params[p]);
    }
  }, block, param);
  await offlineDo({ type: "set_param", block, param, value: 0.58 });
  assert.equal(await now(), "5.8");
  // An older version of the page kept it without the words.
  await page.run((b, p) => {
    const { playing } = Object.values(kept.slots)[0];
    playing.blocks.find((x) => x.id === b).params.find((x) => x.id === p).text = null;
  }, block, param);
  // The same for how far a pedal moves it.
  const ends = () => page.run((b, p) => {
    const { travel } = state.assignments.find((a) => a.block === b && a.param === p);
    return [travel.min_text, travel.max_text];
  }, block, param);
  await offlineDo({ type: "assign_control", block, param, controller: { kind: "pedal", number: 1 } });
  assert.deepEqual(await ends(), ["0.0", "10.0"]);
  await offlineDo({ type: "set_travel", block, param, end: "max", value: 0.6 });
  assert.deepEqual(await ends(), ["0.0", "6.0"]);
  await page.run((b, p) => {
    const { travel } = Object.values(kept.slots)[0].playing.assignments.find((a) => a.block === b && a.param === p);
    travel.max_text = null;
  }, block, param);
  await page.tap("#leave-offline");
  await page.tap("#go-offline");
  assert.equal(await now(), "5.8");
  assert.deepEqual(await ends(), ["0.0", "6.0"]);
});

test("with a server that does not say how values are written, Offline shows the mere ones", async () => {
  await inApp();
  await page.before(() => {
    const before = window.fetch;
    window.fetch = async (path, options) => {
      const answer = await before(path, options);
      if (path !== "/new-blocks") return answer;
      const { ways: _, ...older } = await answer.json();
      for (const block of Object.values(older.blocks)) delete block.ways;
      return Response.json(older);
    };
  });
  await withOwnPresets(TAKEN);
  await page.tap("#go-offline");
  assert.equal(await page.run(() => canBuild()), true);
  const text = await page.run(() => {
    const [{ id }] = state.blocks;
    send({ type: "set_param", epoch: state.epoch, block: id, param: 0, value: 0.6 });
    return state.blocks[0].params[0].text;
  });
  assert.equal(text, null);
});

test("without the list of new blocks, nothing is added in the app", async () => {
  await inApp();
  await page.before(() => {
    const before = window.fetch;
    window.asked = 0;
    window.fetch = async (path, options) => {
      if (path !== "/new-blocks") return before(path, options);
      window.asked += 1;
      throw new TypeError("no network");
    };
  });
  await withOwnPresets(TAKEN);
  await page.tap("#go-offline");
  assert.deepEqual(await spotsNow(), []);
  assert.equal(await page.shown("#cannot-add"), true);
  await openCard(0);
  assert.equal(await page.shown("#piece-0 .change"), false);
  await page.tap("#leave-offline");
  await page.tap("#go-offline");
  assert.equal(await page.run(() => window.asked), 1, "once is enough");
});

test("the own presets fit small phones offline", async () => {
  await withOwnPresets(1766923200);
  for (const width of [320, 393]) {
    await page.size(width, 700);
    for (const problem of ["Plug the pedal in.", null]) {
      await page.tell({ simulated: false, problem });
      await page.tap("#go-offline");
      const { words, wide } = await page.run(() => ({
        words: $("offline-text").scrollWidth - $("offline-text").clientWidth,
        wide: document.documentElement.scrollWidth - innerWidth,
      }));
      assert.ok(words <= 0 && wide <= 0);
      // Phones have letters of different widths, and the page makes room for the bar with any of them.
      for (const spacing of ["0px", "10px"]) {
        await page.run((space) => { $("offline-text").style.letterSpacing = space; }, spacing);
        await page.until("room for the bar", () =>
          getComputedStyle(document.body).paddingBottom === `${$("offline").offsetHeight}px`);
      }
      assert.ok(await page.run(() => $("offline").offsetHeight > 60), "that was more than two lines");
      await page.run(() => { $("offline-text").style.letterSpacing = ""; });
      await page.tap("#leave-offline");
    }
  }
});

test("the placeholder works without the server too", async () => {
  await enter();
  await page.until("its pictures to be fetched", () => {
    const fetched = new Set(performance.getEntriesByType("resource").map((entry) => entry.name));
    const files = placeholder?.stored.flatMap((p) => p.blocks).flatMap((b) => [b.picture, b.drawing]).filter(Boolean);
    return files?.every((file) => fetched.has(new URL(addressOf(file), location.href).href));
  });
  page.offline = true;
  await server.stop();
  await page.tap("#go-offline");
  await page.run(() => askPasscode());
  assert.equal(await count("#sign-in"), 0, "nothing to sign in to");
  await page.tap("#next");
  assert.equal(await page.text("#name"), "Brick House");
  assert.equal(await page.shown("#link"), false);
  await page.until("the pictures that were kept", () => (
    [...document.querySelectorAll("#chain img")].every((i) => i.complete && i.naturalWidth)
  ));
  await sleep(3500); // longer than it takes to give up on the server
  assert.equal(await page.shown("#app"), true);
  await page.tap("#leave-offline");
  assert.equal(await page.text("#usb"), "Lost the server. Reconnecting…");
});

const SCREENS = {
  "the smallest iPhone": [320, 568],
  "an iPhone": [393, 852],
  "a big iPhone": [440, 956],
  "an iPhone on its side": [852, 393],
  "a big iPhone on its side": [956, 440],
  "an iPad mini": [744, 1133],
  "an iPad": [820, 1180],
  "an iPad on its side": [1180, 820],
  "a big iPad on its side": [1376, 1032],
  "an iPad sharing its screen": [507, 1024],
};
for (const [device, [width, height]] of Object.entries(SCREENS)) {
  test(`it fits ${device}`, async () => {
    await page.size(width, height);
    await enter();
    await openCard(2);
    const box = (selector) => page.run((s) => document.querySelector(s).getBoundingClientRect().toJSON(), selector);
    const [stage, pieces, first, second] = [
      await box("#snapshots"),
      await box("#pieces"),
      await box("#piece-2 .param"),
      await box("#piece-2 .param + .param"),
    ];
    assert.equal(first.y === second.y, width >= 660, "knobs go side by side where there is room");
    assert.equal(stage.right <= pieces.left, width >= 980 && height >= 600, "and so do the two halves of the page");
    assert.equal(
      await page.run(
        () => [...document.querySelectorAll("#snapshots :is(button, .own)")].some((b) => b.scrollWidth > b.clientWidth),
      ),
      false,
      "names are whole",
    );
    const fits = async (what) => assert.equal(await page.run(() => document.documentElement.scrollWidth), width, what);
    for (const where of ["sound", "presets", "system", "colors", "look", "gear"]) {
      await visit(where);
      await fits(where);
    }
    for (const name of ["board", "stage", "cards"]) {
      await page.run((n) => useLook(n), name);
      await visit("sound");
      await fits(name);
    }
    await openAssigned(1);
    await fits("assignments");
    const wide = await page.run(() => {
      const sheet = document.querySelector("#assign .list");
      return sheet.scrollWidth - sheet.clientWidth;
    });
    assert.ok(wide <= 0, "nothing sticks out of the sheet");
    await page.tap("#close-assign");
    await visit("gear");
    await page.choose("#gear-type", "Cab");
    await fits("subtypes");
    assert.equal(
      await page.run(
        () => [...document.querySelectorAll("#gear select")].every((s) => s.getBoundingClientRect().width >= 130),
      ),
      true,
      "both menus can be read",
    );
    await page.tap(".gear > button");
    const sheet = await box("#details");
    assert.ok(sheet.top >= 0 && sheet.bottom <= height && sheet.left >= 0 && sheet.right <= width, "a sheet fits");
    assert.equal(sheet.height < height, width >= 660 && height >= 600, "and floats on an iPad");
    await page.tap("#close-details");
    assert.equal(await page.shown("#details"), false);
    await page.tell({ backups: NONE });
    for (const where of ["backups", "files", "settings", "preferences"]) {
      await visit(where);
      await fits(where);
    }
    // Offline, the last thing on the page can still be reached.
    await page.run(() => toStart());
    await fits("start");
    await page.tap("#go-offline");
    await visit("sound");
    await fits("offline");
    const covered = await page.run(() => {
      scrollTo(0, document.body.scrollHeight);
      return $("open-copy").getBoundingClientRect().bottom > $("offline").getBoundingClientRect().top
        || $("offline").getBoundingClientRect().bottom > $("bottom-bar").getBoundingClientRect().top + 1;
    });
    assert.equal(covered, false, "nothing is under the offline bar");
  });
}

test("turning the screen keeps everything as it was", async () => {
  await page.size(820, 1180);
  await enter();
  await openCard(2);
  await page.size(1180, 820);
  assert.equal(await page.shown("#piece-2 .slider"), true);
  await page.size(820, 1180);
  assert.equal(await page.shown("#piece-2 .slider"), true);
  await page.tap(`${card(0)} .switch`);
  await page.until("it still works", () => !state.blocks[0].enabled);
});

test("everything that can be pressed has a name", async () => {
  await enter();
  await openCard(2);
  for (const look of ["cards", "board", "stage"]) {
    const nameless = await page.run((name) => {
      useLook(name);
      return [...document.querySelectorAll("button, a, input, select, [role=slider]")]
        .filter((n) => !(n.ariaLabel || n.labels?.length || n.textContent.trim() || n.hidden)).map((n) => n.outerHTML);
    }, look);
    assert.deepEqual(nameless, [], look);
  }
});

test("everything on the Live page is big enough for a finger, in each look", async () => {
  await enter();
  await page.run(() => send({ type: "set_favorite", index: 0, starred: true }));
  await page.until("a favorite", () => favorites.has(0));
  for (const [width, height] of [[320, 568], [852, 393], [1180, 820]]) {
    await page.size(width, height);
    for (const look of ["cards", "board", "stage"]) {
      const small = await page.run((name) => {
        useLook(name);
        return [...document.querySelectorAll("#live :is(button, .stomp, [role=slider])")]
          .filter((n) => n.checkVisibility()).map((n) => [n, n.getBoundingClientRect()])
          .filter(([, box]) => box.width < 43.5 || box.height < 43.5)
          .map(([n, box]) => `${n.id || n.className} ${box.width} x ${box.height}`);
      }, look);
      assert.deepEqual(small, [], `${look} at ${width}`);
    }
  }
});

test("storage that is refused does not stop the app", async () => {
  await page.before(() => {
    Object.defineProperty(window, "localStorage", { get() { throw new DOMException("refused", "SecurityError"); } });
  });
  await enter("#presets");
  await page.tap("#toggle-new");
  await page.tap("#show-favorites");
  await page.tap("#show-all");
  assert.equal(await count("[data-index]"), 128);
  await visit("gear");
  await page.tap("#names-line6");
  await visit("colors");
  await page.tap("#palettes [data-palette=surf]");
  assert.equal(await page.run(() => document.documentElement.dataset.palette), "surf");
  await visit("sound");
  assert.equal(await page.text(`${card(0)} .piece-name`), "Red Squeeze");
});

/* ---------- Movement ---------- */

/** Note everything that moves, from before the page is there. */
const watchMovement = () => page.before(() => {
  window.moves = [];
  const { animate } = Element.prototype;
  Element.prototype.animate = function (frames, options) {
    window.moves.push(`${this.id || this.className} ${(frames.translate ?? frames.height)[0]}`);
    return animate.call(this, frames, options);
  };
  addEventListener("animationstart", ({ target, animationName }) => {
    const from = getComputedStyle(target).getPropertyValue("--from");
    window.moves.push(`${target.id} ${animationName} ${from}`.trim());
  });
});
/** Wait for this to move, and forget it and whatever moved before. */
const moved = async (what) => {
  await page.until(`${what} moves`, (w) => window.moves.includes(w), what);
  await page.run(() => { window.moves.length = 0; });
};
/** Nothing that moves may make the page wider than the screen. */
const isWide = () => page.run(() => document.documentElement.scrollWidth > innerWidth);

test("pages, presets and cards come from where they are", async () => {
  await page.movement(true);
  await watchMovement();
  await enter();
  await moved("sound arrive");
  await visit("presets");
  assert.equal(await isWide(), false);
  await moved("presets arrive 28px 0");
  await visit("sound");
  await moved("sound arrive -28px 0");

  // The first preset comes after the last, so back from it goes to the left.
  await page.tap("#previous");
  await moved("name -28px 0");
  assert.equal((await state()).preset, 127);
  await page.tap("#next");
  assert.equal(await isWide(), false);
  await moved("name 28px 0");

  const [first] = (await state()).blocks;
  const height = () => page.run((c) => document.querySelector(c).offsetHeight, card(first.id));
  const closed = await height();
  await openCard(first.id);
  await moved(`piece ${closed}px`);
  await page.until("the card is open", (id) => !$(`piece-${id}`).parentElement.getAnimations().length, first.id);
  const opened = await height();
  assert.ok(opened > closed + 40, `${closed} to ${opened}`);
  await openCard(first.id);
  await moved(`piece ${opened}px`);
  await page.until(
    "the card is closed",
    (c, h) => document.querySelector(c).offsetHeight === h, card(first.id), closed,
  );

  // News about the same preset moves nothing.
  await page.tell({ tempo: 99 });
  assert.deepEqual(await page.run(() => window.moves), []);
});

test("a dialog comes and goes, and is out of the way at once", async () => {
  await page.movement(true);
  await watchMovement();
  await enter();
  await page.tap("#open-rename");
  await moved("rename pop");
  await page.tap("#cancel-rename");
  assert.equal(await page.run(() => getComputedStyle($("rename")).pointerEvents), "none");
  await page.tap("#next"); // it was behind the question
  await page.until("the next preset", () => state.preset === 1);
  await page.until("the question is gone", () => !$("rename").checkVisibility());
});

test("colors and names fade over, and are kept", async () => {
  await page.movement(true);
  await enter("#system");
  await page.run(() => {
    window.fades = 0;
    const fade = document.startViewTransition.bind(document);
    document.startViewTransition = (work) => { window.fades++; return fade(work); };
  });
  await visit("colors");
  await page.tap("#palettes [data-palette=surf]");
  await page.until("the color", () => document.documentElement.dataset.palette === "surf");
  await page.until("the fade is over", () => !document.getAnimations().length);
  await visit("gear");
  await page.tap("#names-line6");
  await page.until("the names", () => $("names-line6").ariaPressed === "true");
  assert.equal(await page.run(() => window.fades), 2);
});

test("transitions are switched off and on under Settings, and remembered", async () => {
  await page.movement(true);
  await watchMovement();
  await enter("#look");
  const shown = () => page.run(() => [$("movement").ariaChecked, $("movement-state").textContent]);
  assert.deepEqual(await shown(), ["true", "On"]);
  await page.tap("#movement");
  assert.deepEqual(await shown(), ["false", "Off"]);
  await enter();
  await page.run(() => { window.moves.length = 0; });
  await visit("presets");
  await visit("sound");
  await openCard(0);
  await page.tap("#open-rename");
  await page.tap("#cancel-rename");
  assert.equal(await page.shown("#rename"), false, "gone at once");
  assert.deepEqual(await page.run(() => [window.moves, document.getAnimations().length]), [[], 0]);
  await visit("look");
  assert.deepEqual(await shown(), ["false", "Off"], "also after opening the app again");
  await page.tap("#movement");
  assert.deepEqual(await shown(), ["true", "On"]);
  await visit("presets");
  await moved("presets arrive -28px 0");

  // The phone's own setting comes first.
  await page.movement(false);
  await visit("look");
  await page.until("it follows the phone", () => $("movement").disabled);
  assert.deepEqual(await shown(), ["false", "Off"]);
  assert.equal(await page.text("#movement-summary"), "Your phone is set to reduce motion.");
  await page.movement(true);
  await page.until("it is back on", () => $("movement").ariaChecked === "true");
});

test("nothing moves for somebody who asked for that", async () => {
  await page.movement(false);
  await watchMovement();
  await enter();
  await visit("presets");
  await visit("sound");
  await page.tap("#next");
  await page.until("the next preset", () => state.preset === 1);
  await openCard((await state()).blocks[0].id);
  await page.run(() => document.querySelector("#palettes [data-palette=surf]").click());
  await page.tap("#open-rename");
  await page.tap("#cancel-rename");
  assert.equal(await page.shown("#rename"), false, "gone at once");
  assert.deepEqual(await page.run(() => [window.moves, document.getAnimations().length]), [[], 0]);
});

/* ---------- The tests for a real phone ---------- */

/** Do what one of those tests asks somebody to do. */
async function doAsAsked(what) {
  const idOf = async (name) => {
    // The page can hear of it a moment after the other phone.
    await page.until(`${name} is on the page`, (n) => state.blocks.some((b) => b.name === n), name);
    return page.run((n) => state.blocks.find((b) => b.name === n).id, name);
  };
  const tile = async (name) => `#chain [data-place="${await idOf(name)}"]`;
  if (/^In the row of pictures|^Tap (it again|the Tube Screamer)/.test(what)) return page.tap(await tile("Scream 808"));
  if (/^Open the Tube Screamer's card/.test(what)) {
    await openCard(await idOf("Scream 808"));
    return dragBy(".piece:not([hidden]) .param .slider", 1.5);
  }
  if (/^In the row, press and hold/.test(what)) {
    const [from, to] = [await tile("Scream 808"), await tile("70s Chorus")];
    await page.run((s) => document.querySelector(s).scrollIntoView({ block: "center" }), from);
    const [at, there] = [await middle(from), await middle(to)];
    await page.touch("touchStart", at);
    await page.until("it lifts", () => document.querySelector(".ghost"));
    await slide(at, { x: there.x + 20, y: there.y });
    return drop();
  }
  if (/^Tap the first \+/.test(what)) {
    await page.tap("#chain .add");
    await page.type("#model-search", "klon");
    return page.tap("#model-list .ways button");
  }
  if (/^Tap Undo/.test(what)) return page.tap("#undo");
  if (/^Tap Rename/.test(what)) {
    await page.tap("#open-rename");
    await page.type("#new-name", "Dad\u2019s test"); // as an iPhone does
    return page.tap("#rename .go");
  }
  assert.match(what, /^On the pedal itself/); // which here is another phone
  return null;
}

test("what is asked of somebody with a real phone can be done", async () => {
  await page.ask("Emulation.setTouchEmulationEnabled", { enabled: true });
  await enter();
  const phone = await new Phone(server.address).join();
  phone.settle = () => sleep(50); // a pretend pedal is quicker than a real one
  const at = { work: phone.presets.findLast((p) => p.name === "New Preset").index };
  const models = await phone.fetch("/models");
  const asked = [];
  const person = {
    async does(what, check) {
      // Nobody is so fast that the page has not heard yet what the other phone did.
      const { epoch, blocks } = phone.state;
      const isHere = (e, all) => state.epoch === e && JSON.stringify(state.blocks) === all;
      await page.until("it is here too", isHere, epoch, JSON.stringify(blocks));
      if (!await doAsAsked(what)) await turnOnPedal(phone, what);
      await phone.until(what, check);
      asked.push(what);
    },
    async sees(question) { asked.push(question); },
  };
  for (const check of Object.values(HAND_CHECKS)) {
    await phone.load(at.work);
    await page.until("it plays here too", (index) => state.preset === index && !state.edited, at.work);
    try {
      await check({ phone, person, models, at });
    } catch (error) {
      if (!(error instanceof Skipped && /https/.test(error.message))) throw error;
    }
    // The set itself puts the slot back from its backup, which a pretend pedal does not have.
    const { name } = phone.presets[at.work];
    if (name === "New Preset") continue;
    phone.send({ type: "delete_preset", index: at.work, name, discard: true });
    await phone.until("the slot is blank", () => phone.presets[at.work].name === "New Preset");
    await phone.settle(); // the state comes after the names
  }
  phone.leave();
  assert.ok(asked.length > Object.keys(HAND_CHECKS).length);
});

/** Turn a knob from elsewhere, if that is what is asked. */
async function turnOnPedal(phone, what) {
  if (!what.startsWith("On the pedal itself")) return;
  const block = phone.state.blocks.find((b) => b.name === "Scream 808");
  phone.edit("set_param", { block: block.id, param: block.params[0].id, value: block.params[0].min });
}

test("somebody with a real phone can say no, skip, or leave", async () => {
  const input = new PassThrough();
  const phone = { isClosed: false, state: { problem: null, preset: 9 } };
  const person = new Person(phone, input);
  person.slot = 9;
  const asked = (...lines) => {
    const done = person.sees("Is it red?");
    for (const line of lines) input.write(`${line}\n`);
    return done;
  };
  const told = (line) => {
    const done = person.does("Tap it.", () => false);
    input.write(`${line}\n`);
    return done;
  };
  await asked("what?", "Yes");
  await assert.rejects(asked("n it is blue"), /No: Is it red\? it is blue/);
  await assert.rejects(asked("s"), Skipped);
  await person.does("Tap it.", () => true);
  await assert.rejects(told("n nothing happens"), /does not work: Tap it\. nothing happens/);
  await assert.rejects(told("s"), Skipped);
  person.answers.push("y"); // typed too early, for the question before
  await assert.rejects(asked("n"), /No: Is it red/);
  phone.state.preset = 3;
  await assert.rejects(person.does("Tap it.", () => true), /^Error: Another preset is playing/);
  await assert.rejects(asked("y"), /^Error: Another preset is playing/);
  phone.state.preset = 9;
  phone.state.problem = "Plug the pedal in.";
  await assert.rejects(person.does("Tap it.", () => false), Lost);
  phone.state.problem = null;
  phone.isClosed = true;
  await assert.rejects(person.sees("Is it red?"), Lost);
  phone.isClosed = false;
  input.end();
  await assert.rejects(person.sees("Is it red?"), Skipped);
});

/* ---------- On a PC ---------- */

/** Be a PC with a mouse and no touch, this wide. */
async function atDesk(width, height = 768) {
  await page.ask("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });
  await page.ask("Emulation.setTouchEmulationEnabled", { enabled: false });
}

test("a mouse sees what it can click, and reaches the whole row", async () => {
  await enter();
  const look = (selector) => page.run((s) => {
    const { backgroundImage, cursor } = getComputedStyle(document.querySelector(s));
    return [backgroundImage !== "none", cursor];
  }, selector);
  // A phone that can be touched has none of it.
  await page.ask("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await page.until("a phone", () => matchMedia("(hover: none)").matches);
  assert.equal(await page.run(() => getComputedStyle($("chain")).scrollbarWidth), "none");
  assert.notEqual((await look("#next"))[1], "pointer");
  await atDesk(1000);
  // GitHub's computers have no mouse, and Chrome cannot be told otherwise there. So what is for one is switched on.
  const found = await page.run(() => {
    const rules = [...document.styleSheets].flatMap((sheet) => [...sheet.cssRules]);
    const forMouse = rules.filter((rule) => rule.conditionText === "(hover: hover) and (pointer: fine)");
    for (const rule of forMouse) rule.media.mediaText = "all";
    return forMouse.length;
  });
  assert.equal(found, 1);
  for (const selector of ["#next", "#chain .block", "#open-menu", "#snapshots button"]) {
    assert.deepEqual(await look(selector), [false, "pointer"], selector);
    await page.mouse("mouseMoved", await middle(selector));
    assert.deepEqual(await look(selector), [true, "pointer"], selector);
  }
  assert.equal(await page.run(() => getComputedStyle($("chain")).scrollbarWidth), "thin");
  assert.ok(await page.run(() => $("chain").scrollWidth > $("chain").clientWidth), "there is more than fits");
  assert.ok(await page.run(() => $("chain").offsetHeight > $("chain").clientHeight), "the bar has room of its own");
});

test("a keyboard keeps its place after adding and saving", async () => {
  await enter();
  await atDesk(1366);
  const place = () => page.run(() => {
    const { id, className, textContent } = document.activeElement;
    return id || `${className} ${textContent}`;
  });
  await page.run(() => { document.querySelector("#chain .add:last-child").focus(); });
  await page.key("Enter");
  await page.type("#model-search", "pro co rat");
  const many = (await state()).blocks.length;
  await page.run(() => { document.querySelector("#model-list button").focus(); });
  await page.key("Enter");
  await page.until("added", (n) => state.blocks.length > n && !$("models").open, many);
  assert.match(await place(), /^toggle .*RAT/);

  await page.run(() => $("open-save").focus());
  await page.key("Enter");
  await page.until("asked", () => $("save").open);
  assert.equal(await page.text("#confirm-save"), "Save to 01A");
  await page.run(() => $("confirm-save").focus());
  await page.key("Enter");
  await page.until("saved", () => !state.edited);
  assert.equal(await place(), "open-presets");
  await page.tap(`${card(0)} .switch`);
  await page.until("edited", () => state.edited);
  // One that fails can be tried again at once.
  await page.intercept();
  await page.run(() => $("open-save").focus());
  await page.key("Enter");
  await page.until("asked again", () => $("save").open);
  await page.run(() => $("confirm-save").focus());
  await page.key("Enter");
  await page.run(() => show({ type: "error", message: "No." }));
  assert.equal(await place(), "open-save");
});

test("a keyboard keeps its place after removing a block", async () => {
  await enter();
  await atDesk(1366);
  const names = async () => (await state()).blocks.filter((b) => b.part_of === null).map((b) => b.name);
  const removeWithKeys = async (at) => {
    const many = (await names()).length;
    await page.run((n) => {
      const card = $("pieces").children[n];
      card.querySelector(".toggle").click();
      card.querySelector(".remove").focus();
    }, at);
    await page.key("Enter");
    await page.until("asked", () => $("remove").open);
    await page.run(() => $("confirm-remove").focus());
    await page.key("Enter");
    await page.until("removed", (n) => state.blocks.filter((b) => b.part_of === null).length < n, many);
    return page.run(() => [...$("pieces").children].findIndex((n) => n.contains(document.activeElement)));
  };
  assert.equal(await removeWithKeys(1), 1, "on the one that is there now");
  assert.equal(await removeWithKeys((await names()).length - 1), (await names()).length - 1, "on the last");
  while ((await names()).length > 1) await removeWithKeys(0);
  assert.equal(await removeWithKeys(0), -1);
  assert.equal(await page.run(() => document.activeElement.matches("#chain .add")), true);
});

test("the first knob on a card is not under the button to save", async () => {
  await enter();
  await atDesk(1366);
  await page.tap(`${card(0)} .switch`);
  await page.until("edited", () => state.edited);
  for (const at of [0, 2]) {
    await openCard(at);
    const isHidden = await page.run((n) => {
      const slider = $(`piece-${n}`).querySelector(".slider");
      slider.focus();
      slider.scrollIntoView({ block: "nearest" });
      return slider.getBoundingClientRect().bottom > $("open-save").getBoundingClientRect().top;
    }, at);
    assert.equal(isHidden, false);
  }
});

test("a card begins with its knobs", async () => {
  await enter();
  for (const look of ["cards", "board"]) {
    await page.run((name) => useLook(name), look);
    if (look === "cards") await openCard(0);
    const order = await page.run(() => [...document.querySelector("#pieces .piece > [id]").children]
      .map((node) => (node.matches(".param") ? "knob" : node.className)));
    assert.equal(order[0], "knob");
    assert.deepEqual(order.slice(order.lastIndexOf("knob") + 1), [...Array(3).fill("option-row change"), "foot"]);
  }
});

/** The cab of the first preset, its Position knob from 0 to 1, and how far the mic is from the middle. */
const micOf = () => page.run(() => {
  const { id, params } = state.blocks.find((b) => b.category === "cab");
  const { value: now, min, max } = params.find((p) => p.name === "Position");
  const value = (now - min) / (max - min);
  const [picture, mic, cap] = [".speaker", ".speaker .head", ".speaker .cap"]
    .map((s) => document.querySelector(`#piece-${id} ${s}`)?.getBoundingClientRect());
  if (!mic) return { id, value };
  return {
    id, value, y: picture.y + picture.height / 2, x: mic.x + mic.width / 2, width: picture.width,
    isLevel: Math.abs(mic.y + mic.height / 2 - cap.y - cap.height / 2) < 1,
    off: (mic.x + mic.width / 2 - picture.x - picture.width / 2) / picture.width,
  };
});
/** How far off the middle the mic belongs, in widths of the picture. */
const belongs = (value) => value * (165 / 400);

test("the mic stands on the speaker where the knob has it, in each look", async () => {
  await enter();
  await openCard((await micOf()).id);
  for (const look of ["cards", "stage", "board"]) {
    await page.run((name) => { useLook(name); isEditing = true; draw(); }, look);
    const { id, value } = await micOf();
    if (look === "board") await page.run((n) => pick(state.blocks.find((b) => b.id === n)), id);
    const { off, isLevel } = await micOf();
    assert.ok(isLevel, "at the center it is in the middle of the speaker, not above it");
    assert.ok(Math.abs(off - belongs(value)) < 0.01, `${look}: ${off} for ${value}`);
  }
  // Somebody turns it on the pedal, or elsewhere.
  const { id } = await micOf();
  await page.run((block) => {
    const { epoch, blocks } = state;
    const { id: param, max } = blocks.find((b) => b.id === block).params.find((p) => p.name === "Position");
    send({ type: "set_param", epoch, block, param, value: max });
  }, id);
  await until("the mic is at the rim", async () => Math.abs((await micOf()).off - belongs(1)) < 0.01);
});

test("dragging the mic turns its knob, and one undo takes it back", async () => {
  await enter();
  const before = await micOf();
  await openCard(before.id);
  await page.run(() => document.querySelector(".speaker").scrollIntoView({ block: "center" }));
  const { x, y, width } = await micOf();
  await page.mouse("mousePressed", { x, y });
  for (const part of [0.1, 0.2, 0.3]) await page.mouse("mouseMoved", { x: x + part * width * (165 / 400), y });
  await page.mouse("mouseReleased", { x, y });
  // Next to the mic, a finger only scrolls.
  await page.mouse("mousePressed", { x: x - width * 0.2, y });
  await page.mouse("mouseMoved", { x, y });
  await page.mouse("mouseReleased", { x, y });
  const value = before.value + 0.3;
  await until("the pedal has it", async () => Math.abs((await micOf()).value - value) < 0.02);
  assert.ok(Math.abs((await micOf()).off - belongs(value)) < 0.02, "it stays under the finger");
  await page.tap("#undo");
  await until("it is back", async () => (await micOf()).value === before.value);
  assert.equal(await page.run(() => state.edited), false);
});

test("only a cab that says where its mic is has the picture", async () => {
  await enter();
  const pictures = await page.run(() => {
    const position = {
      id: 1, name: "Position", value: 5, min: 0, max: 10, step: 0.1, unit: "", options: [], text: null,
    };
    const drawn = (category, param) => speaker({ category, params: [param] }, [control(param, false, () => {})]);
    return [
      drawn("cab", position), drawn("cab", { ...position, name: "Distance" }), drawn("wah", position),
      drawn("volume", position),
    ].map((nodes) => nodes.length);
  });
  assert.deepEqual(pictures, [1, 0, 0, 0]);
});

test("the striped palettes show their stripes where they are chosen", async () => {
  await page.open(server.address);
  const art = await page.run(() => palettes.map((button) =>
    /stripes[^"]*/.exec(getComputedStyle(button, "::before").backgroundImage)?.[0] ?? null));
  assert.deepEqual(art.filter(Boolean), ["stripes.svg", "stripes-yellow.svg", "stripes-white.svg"]);
  assert.deepEqual(art.slice(3).filter(Boolean), []);
});

/* ---------- Updates ---------- */

/** Have the page hear this about versions, and remember what it asks for. Nothing goes online. */
const pretendUpdates = (about) => page.run((answer) => {
  window.realFetch ??= window.fetch;
  window.about = answer;
  window.wishes ??= [];
  window.fetch = (address, options) => {
    if (address !== "/update") return window.realFetch(address, options);
    if (options.method === "POST") window.wishes.push(JSON.parse(options.body));
    return Promise.resolve(options.method === "POST" ? new Response(null, { status: 204 })
      : new Response(JSON.stringify(window.about)));
  };
  return openUpdates();
}, about);
const UP_TO_DATE = {
  version: "1.1.0", build: "abc1234", can_install: true, can_check: true, work: null, check: null,
  newest: { version: "1.1.0", notes: "", page: "https://github.com/x", is_newer: false },
};

test("a search puts whole words first", async () => {
  await enter();
  assert.deepEqual(await page.run(() => {
    const made = (name, category) => ({ name, category, based_on: null, subtypes: [], choices: [] });
    const list = [made("Arbitrator", "Drive"), made("Rate", "Drive"), made("Rat", "Drive"), made("Amp", "Amp"),
      made("Twin Harmony", "Pitch"), made("Twinny", "Delay")];
    const names = (search) => sorted(list, "", search).flatMap(([, group]) => group.map((m) => m.name));
    return [names("rat"), names("twin"), names("")];
  }), [["Rat", "Rate", "Arbitrator"], ["Twin Harmony", "Twinny"],
    ["Arbitrator", "Rat", "Rate", "Amp", "Twin Harmony", "Twinny"]]);
});

test("a newer version is announced, and installed after a question", async () => {
  await enter();
  await visit("system");
  const notes = ["## New", "One", "two", "", "- **Better**", "  [knobs](http://x),", "  and more of them,", "  at last",
    "- More", "1. First", "2. Second"].join("\r\n");
  const newest = { version: "1.2.0", notes, is_newer: true, page: "https://github.com/x" };
  await pretendUpdates({ ...UP_TO_DATE, newest });
  assert.equal(await page.text("#update-summary"), "Version 1.2.0 is available.");
  await visit("updates");
  await page.until("it says which", () => !$("update-offer").hidden);
  assert.equal(await page.text("#version-now"), "You have version 1.1.0, build abc1234.");
  assert.equal(await page.text("#offer-notes"), [
    "New", "One two", "", "• Better knobs, and more of them, at last", "• More", "1. First", "2. Second",
  ].join("\n"));
  await page.tap("#install-update");
  assert.match(await page.text("#confirm-update-text"), /presets and settings stay.* version 1\.1\.0 comes back\.$/);
  await page.tap("#no-update");
  assert.deepEqual(await page.run(() => window.wishes), []);
  await page.run(() => { state.edited = true; });
  await page.run(() => $("install-update").click());
  assert.match(await page.text("#confirm-update-text"), /unsaved changes/);
  await page.tap("#yes-update");
  await page.until("it installs", () => $("update-status").textContent.startsWith("Installing version 1.2.0"));
  assert.deepEqual(await page.run(() => window.wishes), [{ to: "install", version: "1.2.0" }]);
  assert.equal(await page.shown("#update-offer"), false);
  const words = "Version 1.2.0 did not run, so 1.1.0 is back.";
  await pretendUpdates({ ...UP_TO_DATE, newest, work: { state: "back", version: "1.2.0", words, at: 5 } });
  assert.equal(await page.text("#update-status"), words);
  assert.equal(await page.shown("#update-offer"), true, "to try again");
  // Nobody takes the wish if that is switched off on the Pi.
  await pretendUpdates({ ...UP_TO_DATE, newest });
  await page.tap("#install-update");
  await page.tap("#yes-update");
  await page.until("it waits", () => $("update-status").textContent.startsWith("Installing version 1.2.0"));
  await page.run(() => { installingSince -= 61_000; return openUpdates(); });
  assert.match(await page.text("#update-status"), /did not begin to install version 1\.2\.0\./);
  assert.equal(await page.shown("#install-update"), true);
  // Until it does after all.
  await pretendUpdates({ ...UP_TO_DATE, newest, work: { state: "working", version: "1.2.0", at: 9 } });
  assert.match(await page.text("#update-status"), /^Installing version 1\.2\.0/);
  await pretendUpdates({ ...UP_TO_DATE, newest, can_install: false, can_check: false });
  assert.deepEqual([await page.shown("#install-update"), await page.shown("#installation")], [false, false],
    "elsewhere than on a Pi there is only the link");
  assert.equal(await page.text("#offer-link"), "Read about version 1.2.0 on GitHub");
  await pretendUpdates({ ...UP_TO_DATE, work: { state: "done", version: "1.1.0", at: 5 } });
  assert.equal(await page.text("#update-status"), "Version 1.1.0 is installed.");
  assert.equal(await page.text("#offer-link"), "Read about version 1.1.0 on GitHub");
});

test("the installed files are checked, and repaired from the same version", async () => {
  await enter();
  await visit("system");
  await pretendUpdates(UP_TO_DATE);
  await visit("updates");
  await page.until("it knows the newest", () => $("update-status").textContent === "That is the newest version.");
  await page.tap("#check-installation");
  await page.until("it checks", () => $("check-status").textContent === "Checking…");
  assert.equal(await page.run(() => $("check-installation").disabled), true);
  const fine = { version: "1.1.0", files: 140, changed: [], missing: [], unknown: [], rights: [], published: "same",
    at: 1700000000 };
  await pretendUpdates({ ...UP_TO_DATE, check: fine });
  assert.match(await page.text("#check-status"), /: all 140 files are as they were installed\. .* published one\.$/);
  assert.equal(await page.shown("#repair"), false);
  const missing = Array.from({ length: 21 }, (_, number) => `photos/${number}.jpg`);
  await pretendUpdates({ ...UP_TO_DATE, check: { ...fine, changed: ["<b>firewalker</b>"], missing } });
  assert.match(await page.text("#check-status"), /22 things are not as installed/);
  const listed = await texts("#check-list li");
  assert.deepEqual([listed.length, listed[0], listed.at(-1)], [21, "Changed: <b>firewalker</b>", "And 2 more"]);
  await page.tap("#repair");
  assert.equal(await page.text("#confirm-update-title"), "Install version 1.1.0 again?");
  await page.tap("#no-update");
  const newest = { ...UP_TO_DATE.newest, version: "1.2.0", is_newer: true };
  await pretendUpdates({ ...UP_TO_DATE, newest, check: { ...fine, missing } });
  assert.equal(await page.text("#repair"), "Repair by installing version 1.2.0");
  await page.tap("#repair");
  assert.equal(await page.text("#confirm-update-title"), "Install version 1.2.0?");
  await page.tap("#no-update");
  await pretendUpdates({ ...UP_TO_DATE, newest: { ...newest, version: "1.0.0", is_newer: false },
    check: { ...fine, missing } });
  assert.equal(await page.shown("#repair"), false, "an older one repairs nothing");
  await pretendUpdates({ ...UP_TO_DATE, work: { state: "done", version: "1.1.0", at: fine.at + 1 },
    check: { ...fine, missing } });
  assert.equal(await page.text("#check-status"), "Not checked since version 1.1.0 was installed.");
  assert.deepEqual([await page.shown("#repair"), (await texts("#check-list li")).length], [false, 0]);
  await pretendUpdates({ ...UP_TO_DATE, check: { ...fine, version: null } });
  assert.match(await page.text("#check-status"), /no list of what was installed/);
  await pretendUpdates({ ...UP_TO_DATE, check: { ...fine, unknown: ["mine.conf"], rights: ["wifi.sh"] } });
  assert.deepEqual(await texts("#check-list li"),
    ["Not from Firewalker: mine.conf", "Others could change it: wifi.sh"]);
  // The server of these tests is no Pi.
  await page.run(async () => { window.fetch = window.realFetch; await openUpdates(); });
  assert.equal(await page.shown("#installation"), false);
});

test("looking for a newer version says when it cannot", async () => {
  await enter();
  await visit("system");
  await pretendUpdates({ ...UP_TO_DATE, newest: null });
  await visit("updates");
  await page.tap("#look-for-update");
  await until("it asked", async () => (await page.run(() => window.wishes)).length === 1);
  assert.deepEqual(await page.run(() => window.wishes), [{ to: "look" }]);
  /** What the page says if the server answers like this. */
  const says = (problem) => page.run(async (words) => {
    window.fetch = (address, options) => {
      if (options.method !== "POST") return Promise.resolve(new Response(JSON.stringify(window.about)));
      return words ? Promise.resolve(new Response(JSON.stringify({ problem: words }), { status: 422 }))
        : Promise.reject(new Error("offline"));
    };
    window.said = [];
    window.realSay ??= say;
    say = (text) => { window.said.push(text); }; // eslint-disable-line no-global-assign
    await $("look-for-update").onclick();
    await $("check-installation").onclick();
    say = window.realSay;
    return window.said;
  }, problem);
  assert.deepEqual(await says("GitHub could not be reached."), Array(2).fill("GitHub could not be reached."));
  assert.deepEqual(await says(null), Array(2).fill("The server did not answer. Try again."));
  assert.equal(await page.run(() => $("look-for-update").disabled || $("check-installation").disabled), false);
});
