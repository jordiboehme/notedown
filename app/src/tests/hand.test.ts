import { beforeEach, describe, expect, it, vi } from "vitest";
import { render } from "svelte/server";
import type { HandLine, HandLook, HandState } from "../settings/api";

type Args = Record<string, unknown> | undefined;
const calls: { command: string; args: Args }[] = [];
const handlers = new Map<string, (event: { payload: unknown }) => void>();
/** What a command answers in a test: a value, or a function of its arguments. */
let answers: Record<string, unknown> = {};

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn((command: string, args?: Record<string, unknown>) => {
    calls.push({ command, args });
    const answer = answers[command];
    return Promise.resolve(typeof answer === "function" ? answer(args) : (answer ?? null));
  }),
}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn((name: string, handler: (event: { payload: unknown }) => void) => {
    handlers.set(name, handler);
    return Promise.resolve(() => {});
  }),
}));

const { HAND_TEXT, answered, handRows, svgPath, takenBack } = await import("../settings/hand");
const store = await import("../settings/handState.svelte");
const { hand } = store;
const HandwritingPage = (await import("../settings/pages/HandwritingPage.svelte")).default;

// Made-up lines.
const line = (n: number): HandLine => ({
  id: `line-${n}`,
  text: `made up line ${n}`,
  note: "Garden/Plan.note",
  page: n,
  strokes: [
    [
      [0, 0],
      [10, 20],
    ],
  ],
});
const look = (change: Partial<HandLook> = {}): HandLook => ({
  good: 564,
  ask: [line(1), line(2), line(3)],
  leftOut: 240,
  waiting: 0,
  unreadable: 0,
  landscape: 0,
  practice: 0,
  rare: "",
  ...change,
});
const state = (change: Partial<HandState> = {}): HandState => ({
  base: true,
  model: false,
  before: false,
  look: look(),
  learning: false,
  running: null,
  ...change,
});
const view = (change: Partial<Parameters<typeof handRows>[0]> = {}) => ({
  state: state(),
  unread: null,
  loggedIn: true,
  learned: null,
  learnEnd: null,
  deleting: false,
  ...change,
});

const sent = (command: string) => calls.filter((c) => c.command === command).map((c) => c.args);
const event = (name: string, payload: unknown) => handlers.get(name)!({ payload });
const settle = () => new Promise((done) => setTimeout(done));
const ids = () => hand.state?.look?.ask.map((l) => l.id);
const refuse = (text: string) => () => Promise.reject(text);
/** A promise that the test ends itself. */
function later<T>() {
  let end!: (value: T) => void;
  const promise = new Promise<T>((resolve) => (end = resolve));
  return { promise, end };
}

let account = 0;
/** Opens the page of a new account with this state. */
async function open(now: HandState, more: Record<string, unknown> = {}) {
  answers = { hand_status: now, hand_write: { strokes: [[[0, 0]]], hardToRead: false }, ...more };
  account += 1;
  await store.openHand(`account-${account}`);
  await settle();
  calls.length = 0;
}

describe("svgPath", () => {
  it("is empty without strokes, with a valid box", () => {
    expect(svgPath([])).toEqual({ d: "", viewBox: "0 0 1 1" });
  });

  it("shows one point as a dot", () => {
    const { d, viewBox } = svgPath([[[5, 7]]]);
    expect(d).toBe("M5 7L5 7");
    const [x, y, width, height] = viewBox.split(" ").map(Number);
    expect(width).toBeGreaterThan(0);
    expect(height).toBeGreaterThan(0);
    expect(x).toBeLessThan(5);
    expect(y).toBeLessThan(7);
  });

  it("keeps two strokes apart and has room for the pen around them", () => {
    const { d, viewBox } = svgPath([
      [
        [0, 0],
        [10, 20],
      ],
      [
        [30, 5.25],
        [100, 0],
      ],
    ]);
    expect(d).toBe("M0 0L10 20M30 5.25L100 0");
    expect(viewBox).toBe("-2 -2 104 24");
  });
});

describe("handRows", () => {
  it("not logged in: only the reason", () => {
    const rows = handRows(view({ state: null, unread: "Log in first.", loggedIn: false }));
    expect(rows.notice).toEqual({ text: "Log in first.", tone: "secondary", retry: false });
    expect([rows.base, rows.lines, rows.ask, rows.learn, rows.result, rows.remove]).toEqual(Array(6).fill(false));
  });

  it("a state that cannot be read: the reason and a way to try again", () => {
    const rows = handRows(view({ state: null, unread: "No state." }));
    expect(rows.notice).toEqual({ text: "No state.", tone: "bad", retry: true });
  });

  it("no base model: only the download", () => {
    const rows = handRows(view({ state: state({ base: false, look: null }) }));
    expect(rows.notice).toBe(null);
    expect(rows.base).toBe(true);
    expect([rows.lines, rows.ask, rows.learn, rows.result, rows.remove]).toEqual(Array(5).fill(false));
  });

  it("never looked: only Look for Lines", () => {
    const rows = handRows(view({ state: state({ look: null }) }));
    expect(rows.lines).toBe(true);
    expect(rows.counts).toBe(null);
    expect([rows.base, rows.learn, rows.result, rows.remove]).toEqual(Array(4).fill(false));
  });

  it("23 good lines: says how many are missing, Learn is off", () => {
    const rows = handRows(view({ state: state({ look: look({ good: 23 }) }) }));
    expect(rows.missing).toBe(
      "You need 27 more good lines. Look at the unsure ones or copy some practice sentences.",
    );
    expect(rows.learn).toBe(true);
    expect(rows.canLearn).toBe(false);
  });

  it("564 good lines: the counts, and Learn with the warning of the first time", () => {
    const rows = handRows(view({ state: state({ look: look({ ask: Array.from({ length: 194 }, (_, n) => line(n)) }) }) }));
    expect(rows.counts).toBe("564 good lines, 194 to look at, 240 left out");
    expect(rows.missing).toBe(null);
    expect(rows.canLearn).toBe(true);
    expect(rows.firstTime).toBe(true);
    expect(rows.result).toBe(false);
    expect(rows.remove).toBe(true);
  });

  it("learning: no other step starts and the models stay", () => {
    const running = { job: "learn", value: 0.4 } as const;
    const rows = handRows(view({ state: state({ model: true, before: true, learning: true, running }) }));
    expect(rows.running).toEqual(running);
    expect(rows.canStart).toBe(false);
    expect(rows.canLearn).toBe(false);
    expect(rows.canSwap).toBe(false);
    expect(rows.elsewhere).toBe(false);
  });

  it("a learning that the app did not start is named", () => {
    const rows = handRows(view({ state: state({ learning: true }) }));
    expect(rows.elsewhere).toBe(true);
    expect(rows.canLearn).toBe(false);
  });

  it("learned: how it went, and no model before", () => {
    const learned = { used: 592, readable: 46, words: 80 };
    const rows = handRows(view({ state: state({ model: true }), learned }));
    expect(rows.result).toBe(true);
    expect(rows.readable).toBe("46 of 80 test words can be read");
    expect(rows.firstTime).toBe(false);
    expect(rows.before).toBe(false);
  });

  it("learned with one before: it can be used again", () => {
    const rows = handRows(view({ state: state({ model: true, before: true }) }));
    expect(rows.before).toBe(true);
    expect(rows.canSwap).toBe(true);
    // Not known after a restart.
    expect(rows.readable).toBe(null);
  });

  it("failed or stopped: the model before is still there, if there is one", () => {
    for (const learnEnd of ["failed", "stopped"] as const) {
      expect(handRows(view({ state: state({ model: true }), learnEnd })).kept).toBe(true);
      expect(handRows(view({ learnEnd })).kept).toBe(false);
    }
    expect(handRows(view({ state: state({ model: true }) })).kept).toBe(false);
  });

  it("a delete blocks every step", () => {
    const rows = handRows(view({ state: state({ model: true, before: true }), deleting: true }));
    expect([rows.canStart, rows.canLearn, rows.canSwap]).toEqual([false, false, false]);
  });
});

describe("the texts", () => {
  it("count in singular and plural", () => {
    expect(HAND_TEXT.counts(look({ good: 1, ask: [], leftOut: 0 }))).toBe("1 good line, 0 to look at, 0 left out");
    expect(HAND_TEXT.missing(1, true)).toBe(
      "You need 1 more good line. Look at the unsure ones or copy some practice sentences.",
    );
    expect(HAND_TEXT.missing(2, false)).toBe("You need 2 more good lines. Copy some practice sentences.");
    expect(HAND_TEXT.notUsed(look())).toBe(null);
    expect(HAND_TEXT.notUsed(look({ unreadable: 3, landscape: 2, waiting: 1 }))).toBe(
      "3 notes could not be read. 2 landscape pages were left out. 1 page waits for its text. Look again later.",
    );
    expect(HAND_TEXT.notUsed(look({ unreadable: 1, landscape: 1, waiting: 2 }))).toBe(
      "1 note could not be read. 1 landscape page was left out. 2 pages wait for their text. Look again later.",
    );
  });

  it("say of the look only what is true with a server on another machine", () => {
    expect(HAND_TEXT.look).toBe(
      "Notedown looks for written lines in your notes and checks which ones are good to learn from. This happens on your Mac.",
    );
  });

  it("hold no long dash", () => {
    const sources = import.meta.glob<string>(
      ["../settings/hand.ts", "../settings/handState.svelte.ts", "../settings/**/Hand*.svelte"],
      { query: "?raw", import: "default", eager: true },
    );
    expect(Object.keys(sources).length).toBe(6);
    for (const [path, source] of Object.entries(sources)) expect(source, path).not.toMatch(/[–—]/);
  });
});

describe("the counts", () => {
  it("follow an answer and its undo as the notedown program does", () => {
    const before = look();
    const right = answered(before, "line-2", "good");
    expect([right.good, right.leftOut, right.ask.map((l) => l.id)]).toEqual([565, 240, ["line-1", "line-3"]]);
    expect(takenBack(right, line(2), 1, "good")).toEqual(before);
    const left = answered(before, "line-1", "leftOut");
    expect([left.good, left.leftOut]).toEqual([564, 241]);
    expect(takenBack(left, line(1), 0, "leftOut")).toEqual(before);
  });

  it("do not count a line twice", () => {
    const before = look();
    expect(answered(before, "gone", "good")).toBe(before);
    expect(takenBack(before, line(2), 1, "good")).toBe(before);
  });
});

describe("the lines to look at", () => {
  beforeEach(() => open(state()));

  it("Right on a changed text sends the changed text", async () => {
    hand.draft = "the right text";
    await store.right();
    expect(sent("hand_answer")).toEqual([{ id: "line-1", text: "the right text" }]);
    expect(hand.state?.look?.good).toBe(565);
    expect(ids()).toEqual(["line-2", "line-3"]);
    expect(hand.draft).toBe("made up line 2");
    // The counts are changed here, not asked for.
    expect(sent("hand_status")).toEqual([]);
  });

  it("Right without a text sends nothing", async () => {
    hand.draft = "  ";
    await store.right();
    expect(calls).toEqual([]);
  });

  it("Leave Out sends no text", async () => {
    await store.leaveOut();
    expect(sent("hand_answer")).toEqual([{ id: "line-1", leaveOut: true }]);
    expect(hand.state?.look?.leftOut).toBe(241);
  });

  it("Undo sends the answer without text and shows the line with its old text", async () => {
    store.skip();
    hand.draft = "wrong";
    await store.right();
    calls.length = 0;
    await store.undo();
    expect(sent("hand_answer")).toEqual([{ id: "line-2" }]);
    expect(ids()).toEqual(["line-1", "line-2", "line-3"]);
    expect(hand.at).toBe(1);
    expect(hand.draft).toBe("made up line 2");
    expect(hand.state?.look?.good).toBe(564);
    expect(hand.undo).toEqual([]);
  });

  it("Skip sends nothing and starts again after the last line", () => {
    const seen = [0, 1, 2].map(() => {
      store.skip();
      return hand.draft;
    });
    expect(seen).toEqual(["made up line 2", "made up line 3", "made up line 1"]);
    expect(calls).toEqual([]);
  });

  it("after the last line the first open one comes", async () => {
    store.skip();
    store.skip();
    await store.right();
    expect(hand.at).toBe(0);
    expect(hand.draft).toBe("made up line 1");
  });

  it("a second press while an answer is saved does nothing", async () => {
    await Promise.all([store.right(), store.right()]);
    expect(sent("hand_answer")).toHaveLength(1);
  });

  it("an answer that fails keeps the line and the typed text, and reads the state again", async () => {
    answers.hand_answer = refuse("The disk is full.");
    hand.draft = "typed";
    await store.right();
    await settle();
    expect(hand.problems).toEqual({ ask: "The disk is full." });
    expect(sent("hand_status")).toHaveLength(1);
    expect(ids()).toHaveLength(3);
    expect(hand.draft).toBe("typed");
  });

  it("a new look during an answer: the state is read again and nothing is counted twice", async () => {
    const slow = later<null>();
    answers.hand_answer = () => slow.promise;
    const saving = store.right();
    const fresh = state({ look: look({ good: 1, ask: [line(9)] }) });
    answers.hand_status = fresh;
    event("hand-done", { job: "look", status: fresh, learned: null });
    slow.end(null);
    await saving;
    await settle();
    expect(hand.state).toEqual(fresh);
    expect(hand.undo).toEqual([]);
    expect(sent("hand_status")).toHaveLength(1);
  });
});

describe("the steps", () => {
  it("show their progress and the state after them", async () => {
    await open(state({ look: null }));
    await store.start("look");
    expect(sent("hand_look")).toHaveLength(1);
    expect(hand.state?.running).toEqual({ job: "look", value: 0 });
    event("hand-progress", { job: "look", value: 0.5 });
    expect(hand.state?.running).toEqual({ job: "look", value: 0.5 });
    event("hand-done", { job: "look", status: state(), learned: null });
    expect(hand.state).toEqual(state());
    expect(hand.draft).toBe("made up line 1");
    // The event brought the state.
    expect(sent("hand_status")).toEqual([]);
  });

  it("a job that runs when the page opens is shown", async () => {
    await open(state({ learning: true, running: { job: "learn", value: 0.3 } }));
    event("hand-progress", { job: "learn", value: 0.31 });
    expect(hand.state?.running?.value).toBe(0.31);
  });

  it("a learning brings its result and writes the sample with the new model", async () => {
    await open(state());
    await store.start("learn");
    const learned = { used: 592, readable: 46, words: 80 };
    event("hand-done", { job: "learn", status: state({ model: true }), learned });
    await settle();
    expect(hand.learned).toEqual(learned);
    expect(sent("hand_write").map((a) => a?.text)).toEqual([HAND_TEXT.firstSample]);
    expect(hand.sample?.text).toBe(HAND_TEXT.firstSample);
  });

  it("a learning that fails says why, the model stays and the state is read again", async () => {
    await open(state({ model: true }));
    await store.start("learn");
    event("hand-failed", { job: "learn", done: false, text: "The new model is no better." });
    await settle();
    expect(hand.problems).toEqual({ learn: "The new model is no better." });
    expect(hand.learnEnd).toBe("failed");
    expect(sent("hand_status")).toHaveLength(1);
    expect(hand.state?.running).toBe(null);
  });

  it("the reason stays while the person goes on with the lines", async () => {
    await open(state({ model: true }));
    await store.start("learn");
    event("hand-failed", { job: "learn", done: false, text: "The new model is no better." });
    await settle();
    await store.right();
    await store.write("Hello");
    expect(hand.problems).toEqual({ learn: "The new model is no better." });
    await store.start("learn");
    expect(hand.problems).toEqual({});
  });

  it("a learning that is done without a known state is no failed learning", async () => {
    await open(state({ model: true }));
    await store.start("learn");
    event("hand-failed", {
      job: "learn",
      done: true,
      text: "The state could not be read.",
    });
    await settle();
    expect(hand.learnEnd).toBe(null);
    // There is a new model: the sample is written again.
    expect(sent("hand_write")).toHaveLength(1);
  });

  it("Stop ends the learning; a late progress does not show it again", async () => {
    await open(state({ model: true }), { hand_stop: state({ model: true }) });
    await store.start("learn");
    await store.stop();
    expect(hand.learnEnd).toBe("stopped");
    event("hand-progress", { job: "learn", value: 0.9 });
    expect(hand.state?.running).toBe(null);
  });

  it("a learning that was done before the stop is not stopped", async () => {
    await open(state(), { hand_stop: state({ model: true }) });
    await store.start("learn");
    const stopping = store.stop();
    event("hand-done", { job: "learn", status: state({ model: true }), learned: { used: 60, readable: 1, words: 80 } });
    await stopping;
    expect(hand.learnEnd).toBe(null);
    expect(hand.learned?.used).toBe(60);
  });

  it("a step that is refused shows the reason and what really runs", async () => {
    await open(state(), { hand_learn: refuse("Another handwriting step is running.") });
    await store.start("learn");
    await settle();
    expect(hand.problems).toEqual({ learn: "Another handwriting step is running." });
    expect(hand.state?.running).toBe(null);
    expect(sent("hand_status")).toHaveLength(1);
  });
});

describe("an answer while a step ends", () => {
  /** What the program says before and after the answer for the first line. */
  const old = state({ model: true, before: true });
  const now = state({ model: true, before: true, look: look({ good: 565, ask: [line(2), line(3)] }) });

  for (const job of ["look", "learn", "pull"] as const) {
    it(`an old state of a ${job} that is done does not bring the line back`, async () => {
      await open(old);
      await store.start(job);
      await store.right();
      answers.hand_status = now;
      event("hand-done", { job, status: old, learned: null });
      await settle();
      expect(hand.state).toEqual(now);
      expect(hand.draft).toBe("made up line 2");
      expect(sent("hand_status")).toHaveLength(1);
    });
  }

  it("nor does the state of a stop", async () => {
    const gone = later<HandState>();
    await open(old, { hand_stop: () => gone.promise });
    await store.start("learn");
    const stopping = store.stop();
    await store.right();
    answers.hand_status = now;
    gone.end(old);
    await stopping;
    await settle();
    expect(hand.state).toEqual(now);
    expect(sent("hand_status")).toHaveLength(1);
  });

  it("nor does the state of a swap", async () => {
    const swapped = later<HandState>();
    await open(old, { hand_swap: () => swapped.promise });
    const swapping = store.swap();
    await store.right();
    answers.hand_status = now;
    swapped.end(old);
    await swapping;
    await settle();
    expect(hand.state).toEqual(now);
    expect(sent("hand_status")).toHaveLength(1);
  });

  it("an answer that is still being saved is waited for", async () => {
    await open(old);
    await store.start("learn");
    const slow = later<null>();
    answers.hand_answer = () => slow.promise;
    const saving = store.right();
    event("hand-done", { job: "learn", status: old, learned: null });
    await settle();
    expect(sent("hand_status")).toEqual([]);
    answers.hand_status = now;
    slow.end(null);
    await saving;
    await settle();
    expect(hand.state).toEqual(now);
    expect(sent("hand_status")).toHaveLength(1);
  });

  it("an answer from before the step needs no new read", async () => {
    await open(old);
    await store.right();
    await store.start("learn");
    event("hand-done", { job: "learn", status: now, learned: null });
    await settle();
    expect(sent("hand_status")).toEqual([]);
  });
});

describe("the result", () => {
  it("writes the same text again with another seed", async () => {
    await open(state({ model: true }));
    await store.write("Hello");
    await store.write("Hello");
    const seeds = sent("hand_write").map((a) => a?.seed);
    expect(sent("hand_write").map((a) => a?.text)).toEqual(["Hello", "Hello"]);
    expect(new Set(seeds).size).toBe(2);
    expect(seeds.every((seed) => Number.isSafeInteger(seed) && (seed as number) >= 0)).toBe(true);
  });

  it("writes the first sample once when the page opens, and none without a model", async () => {
    await open(state({ model: true }));
    expect(hand.sample?.text).toBe(HAND_TEXT.firstSample);
    await store.openHand(`account-${account}`);
    await settle();
    expect(sent("hand_write")).toEqual([]);
    await open(state());
    expect(hand.sample).toBe(null);
  });

  it("a sample that fails is not tried again and again", async () => {
    await open(state(), { hand_status: state({ model: true }), hand_write: refuse("The model is damaged.") });
    expect(hand.problems).toEqual({ write: "The model is damaged." });
    expect(sent("hand_write")).toEqual([]);
  });

  it("Use the One Before writes the text again and forgets how the last learning went", async () => {
    const both = state({ model: true, before: true });
    await open(both, { hand_swap: both });
    await store.write("Hello");
    hand.learned = { used: 60, readable: 1, words: 80 };
    await store.swap();
    await settle();
    expect(hand.learned).toBe(null);
    expect(sent("hand_write").map((a) => a?.text)).toEqual(["Hello", "Hello"]);
  });

  it("Export says where the file is; Cancel says nothing", async () => {
    await open(state({ model: true }), { hand_export: "/tmp/my-hand.fchw" });
    await store.exportModel();
    expect(hand.exported).toBe("/tmp/my-hand.fchw");
    answers.hand_export = null;
    await store.exportModel();
    expect(hand.exported).toBe(null);
    expect(hand.problems).toEqual({});
  });
});

describe("Delete", () => {
  const nothing = state({ look: null });

  it("forgets the lines, the sample and the answers, also those that come late", async () => {
    await open(state({ model: true }));
    await store.right();
    const slow = later<unknown>();
    answers.hand_write = () => slow.promise;
    const writing = store.write("Hello");
    const gone = later<HandState>();
    answers.hand_delete = () => gone.promise;
    const deleting = store.remove();
    expect(hand.deleting).toBe(true);
    // Nothing else starts meanwhile.
    calls.length = 0;
    await store.right();
    await store.start("look");
    await store.swap();
    expect(calls).toEqual([]);
    gone.end(nothing);
    await deleting;
    slow.end({ strokes: [[[1, 1]]], hardToRead: false });
    await writing;
    expect(hand.deleting).toBe(false);
    expect(hand.state).toEqual(nothing);
    expect(hand.sample).toBe(null);
    expect(hand.undo).toEqual([]);
    expect(hand.draft).toBe("");
  });

  it("a state from before the delete does not come back", async () => {
    await open(state());
    const old = later<HandState>();
    answers.hand_status = () => old.promise;
    const reading = store.openHand(`account-${account}`);
    answers.hand_delete = nothing;
    await store.remove();
    old.end(state());
    await reading;
    expect(hand.state).toEqual(nothing);
  });
});

describe("another account", () => {
  it("never sees the lines of the one before", async () => {
    await open(state({ model: true }));
    answers = { hand_status: refuse("Log in first.") };
    await store.openHand("other");
    expect(hand.state).toBe(null);
    expect(hand.sample).toBe(null);
    expect(hand.unread).toBe("Log in first.");
  });
});

describe("the question before a delete", () => {
  it("is closed when the account changes and when the page opens again", async () => {
    await open(state());
    for (const next of ["other", "other"]) {
      hand.asking = true;
      const opening = store.openHand(next);
      // At once, not only after the new state is there.
      expect(hand.asking).toBe(false);
      await opening;
    }
  });

  it("is closed by the delete", async () => {
    await open(state(), { hand_delete: refuse("The disk is full.") });
    hand.asking = true;
    await store.remove();
    expect(hand.asking).toBe(false);
  });

  it("shows on the page only while it is asked", async () => {
    await open(state());
    const shown = () => render(HandwritingPage, { props: {} }).body.includes(HAND_TEXT.removeQuestion);
    expect(shown()).toBe(false);
    hand.asking = true;
    expect(shown()).toBe(true);
    await store.openHand("another");
    expect(shown()).toBe(false);
  });
});

describe("the page", () => {
  const body = () => render(HandwritingPage, { props: {} }).body.replace(/<!--[\s\S]*?-->/g, "");

  it("shows the terms with the download and nothing of the later steps", async () => {
    await open(state({ base: false, look: null }));
    const html = body();
    expect(html).toContain(HAND_TEXT.terms);
    expect(html).toContain("15 MB");
    expect(html).not.toContain("Look for Lines");
    expect(html).not.toContain("Practice");
  });

  it("shows a line with a name for its ink and its text in a field", async () => {
    await open(state());
    const html = body();
    expect(html).toMatch(/<svg[^>]*role="img"[^>]*aria-label="[^"]+"/);
    expect(html).toContain('d="M0 0L10 20"');
    expect(html).toContain('value="made up line 1"');
    expect(html).toContain("1 of 3");
    expect(html).toContain("Garden/Plan.note, page 1");
    expect(html).toContain(HAND_TEXT.warning);
  });

  it("Right is off for an empty text", async () => {
    await open(state());
    hand.draft = " ";
    expect(body()).toMatch(/<button[^>]*type="submit"[^>]*disabled[^>]*>Right<\/button>/);
  });

  it("every control is off while a delete runs", async () => {
    await open(state({ model: true, before: true }));
    await store.right();
    hand.deleting = true;
    const controls = body().match(/<(button|input)\b[^>]*>/g) ?? [];
    hand.deleting = false;
    expect(controls.length).toBeGreaterThan(8);
    for (const control of controls) expect(control).toContain("disabled");
  });
});
