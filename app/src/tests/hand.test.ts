import { beforeEach, describe, expect, it, vi } from "vitest";
import { render } from "svelte/server";
import type { HandLine, HandLook, HandState, Stroke } from "../settings/api";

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

const { HAND_TEXT, answered, createDrawing, createPen, handRows, penPoints, svgPath, takenBack, unfinished } = await import("../settings/hand");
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
  stored: true,
  problem: null,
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

  it("never has a box without a size, also for very small ink", () => {
    for (const size of [0.00001, 0.0004, 0.004, 0.02, 0.5]) {
      for (const end of [[size, size], [size, 0], [0, size]] as Stroke) {
        const [, , width, height] = svgPath([[[0, 0], end]]).viewBox.split(" ").map(Number);
        expect(width).toBeGreaterThan(0);
        expect(height).toBeGreaterThan(0);
      }
    }
  });
});

describe("createDrawing", () => {
  const drawn = (...points: [number, number][]) => {
    const drawing = createDrawing();
    points.forEach(([x, y], i) => (i === 0 ? drawing.down(x, y) : drawing.move(x, y)));
    return drawing;
  };

  it("keeps two strokes apart, in the order of the pen", () => {
    const drawing = drawn([10.5, 20.25], [11, 21]);
    drawing.up();
    drawing.down(3, 4);
    drawing.move(5, 6);
    drawing.up();
    expect(drawing.strokes()).toEqual([
      [
        [10.5, 20.25],
        [11, 21],
      ],
      [
        [3, 4],
        [5, 6],
      ],
    ]);
  });

  it("shows the stroke while the pen is down, and what was given out stays as it is", () => {
    const drawing = drawn([1, 1]);
    const seen = drawing.strokes();
    drawing.move(2, 2);
    expect(seen).toEqual([[[1, 1]]]);
    expect(drawing.strokes()).toEqual([
      [
        [1, 1],
        [2, 2],
      ],
    ]);
  });

  it("drops a point that is equal to the one before, not one that comes back later", () => {
    expect(drawn([1, 1], [1, 1], [2, 1], [2, 1], [1, 1]).strokes()).toEqual([
      [
        [1, 1],
        [2, 1],
        [1, 1],
      ],
    ]);
  });

  it("a dot is a stroke", () => {
    const drawing = drawn([1, 1]);
    drawing.up();
    expect(drawing.strokes()).toEqual([[[1, 1]]]);
  });

  it("a move without the pen down does nothing", () => {
    const drawing = createDrawing();
    drawing.move(1, 1);
    expect(drawing.strokes()).toEqual([]);
    drawing.down(1, 1);
    drawing.up();
    drawing.move(9, 9);
    drawing.up();
    expect(drawing.strokes()).toEqual([[[1, 1]]]);
  });

  it("drops points that are no numbers", () => {
    const drawing = drawn([NaN, 1], [1, 1], [Infinity, 2], [2, -Infinity], [3, 3]);
    drawing.up();
    expect(drawing.strokes()).toEqual([
      [
        [1, 1],
        [3, 3],
      ],
    ]);
    drawing.down(NaN, NaN);
    drawing.up();
    expect(drawing.strokes()).toHaveLength(1);
  });

  it("Undo removes the last stroke, also one that is not done", () => {
    const drawing = drawn([1, 1]);
    drawing.up();
    drawing.down(2, 2);
    drawing.undo();
    drawing.move(3, 3);
    expect(drawing.strokes()).toEqual([[[1, 1]]]);
    drawing.undo();
    drawing.undo();
    expect(drawing.strokes()).toEqual([]);
  });

  it("Clear removes all of them", () => {
    const drawing = drawn([1, 1]);
    drawing.up();
    drawing.down(2, 2);
    drawing.clear();
    drawing.move(3, 3);
    expect(drawing.strokes()).toEqual([]);
  });
});

describe("penPoints", () => {
  const at = (clientX: number, clientY: number) => ({ clientX, clientY });

  it("gives all points of a fast pen, from the corner of the area", () => {
    const event = { ...at(30, 40), getCoalescedEvents: () => [at(20.5, 30.25), at(30, 40)] };
    expect(penPoints(event, { left: 10, top: 20 })).toEqual([
      [10.5, 10.25],
      [20, 20],
    ]);
  });

  it("gives the point of the event when there is no more", () => {
    const corner = { left: -5, top: 0 };
    expect(penPoints(at(1, 2), corner)).toEqual([[6, 2]]);
    expect(penPoints({ ...at(1, 2), getCoalescedEvents: () => [] }, corner)).toEqual([[6, 2]]);
  });
});

describe("createPen", () => {
  const corner = { left: 0, top: 0 };
  /** A pointer event at (n, n). The main button is down unless `change` says else. */
  const at = (n: number, change: object = {}) => ({
    clientX: n,
    clientY: n,
    pointerId: 1,
    button: 0,
    buttons: 1,
    ctrlKey: false,
    ...change,
  });
  const hover = { button: -1, buttons: 0 };
  const dots = (...places: number[]): Stroke => places.map((n) => [n, n]);

  function setup() {
    const drawing = createDrawing();
    const pen = createPen({
      down: (points) => points.forEach(([x, y], i) => (i === 0 ? drawing.down(x, y) : drawing.move(x, y))),
      move: (points) => points.forEach(([x, y]) => drawing.move(x, y)),
      up: drawing.up,
    });
    return { pen, drawing };
  }

  it("writes from the press to the release", () => {
    const { pen, drawing } = setup();
    expect(pen.down(at(1), corner)).toBe(true);
    expect(pen.move(at(2, { button: -1 }), corner)).toBe(true);
    pen.end(at(2, { buttons: 0 }));
    pen.move(at(3, hover), corner);
    pen.down(at(4), corner);
    expect(drawing.strokes()).toEqual([dots(1, 2), dots(4)]);
  });

  it("a lost release: hover moves are no ink, and the pointer is given free", () => {
    const { pen, drawing } = setup();
    pen.down(at(1), corner);
    pen.move(at(2), corner);
    expect(pen.move(at(3, hover), corner)).toBe(false);
    pen.move(at(4, hover), corner);
    // Also when a button is down again that was not pressed here.
    pen.move(at(5), corner);
    expect(drawing.strokes()).toEqual([dots(1, 2)]);
  });

  it("a lost release: the next press starts a new stroke", () => {
    const { pen, drawing } = setup();
    pen.down(at(1), corner);
    pen.move(at(2), corner);
    expect(pen.down(at(8), corner)).toBe(true);
    pen.move(at(9), corner);
    expect(drawing.strokes()).toEqual([dots(1, 2), dots(8, 9)]);
  });

  it("a second pointer does not disturb the stroke", () => {
    const { pen, drawing } = setup();
    const other = { pointerId: 2 };
    pen.down(at(1), corner);
    expect(pen.down(at(50, other), corner)).toBe(false);
    pen.move(at(51, other), corner);
    pen.move(at(52, { ...other, ...hover }), corner);
    pen.end(at(52, other));
    pen.move(at(2), corner);
    expect(drawing.strokes()).toEqual([dots(1, 2)]);
  });

  it("a lost release: the pen can come back with another id", () => {
    const { pen, drawing } = setup();
    pen.down(at(1, { pointerType: "pen" }), corner);
    pen.move(at(2, { pointerType: "pen" }), corner);
    expect(pen.down(at(8, { pointerType: "pen", pointerId: 2 }), corner)).toBe(true);
    pen.move(at(9, { pointerType: "pen", pointerId: 2 }), corner);
    expect(drawing.strokes()).toEqual([dots(1, 2), dots(8, 9)]);
  });

  it("a hand on the paper does not disturb the pen, and a second finger not the first", () => {
    for (const first of ["pen", "touch"]) {
      const { pen, drawing } = setup();
      pen.down(at(1, { pointerType: first }), corner);
      expect(pen.down(at(50, { pointerType: "touch", pointerId: 2 }), corner)).toBe(false);
      pen.move(at(2, { pointerType: first }), corner);
      expect(drawing.strokes()).toEqual([dots(1, 2)]);
    }
  });

  it("a pointercancel ends the stroke", () => {
    const { pen, drawing } = setup();
    pen.down(at(1), corner);
    pen.end({ pointerId: 1 });
    pen.move(at(2), corner);
    expect(drawing.strokes()).toEqual([dots(1)]);
  });

  it("a right click during a stroke does not end it, the release of the main button does", () => {
    const { pen, drawing } = setup();
    pen.down(at(1), corner);
    // The second button comes as a move, and as a press in some web views.
    pen.move(at(2, { button: 2, buttons: 3 }), corner);
    expect(pen.down(at(2, { button: 2, buttons: 3 }), corner)).toBe(false);
    pen.move(at(3, { button: -1, buttons: 3 }), corner);
    pen.move(at(4, { button: 0, buttons: 2 }), corner);
    pen.move(at(5, { button: -1, buttons: 2 }), corner);
    expect(drawing.strokes()).toEqual([dots(1, 2, 3)]);
  });

  it("a Ctrl-click and another button draw nothing, and end a stroke whose release was lost", () => {
    for (const press of [{ ctrlKey: true }, { button: 2, buttons: 2 }]) {
      const { pen, drawing } = setup();
      expect(pen.down(at(1, press), corner)).toBe(false);
      pen.move(at(2, press), corner);
      expect(drawing.strokes()).toEqual([]);
      pen.down(at(3), corner);
      expect(pen.down(at(4, press), corner)).toBe(false);
      pen.move(at(5), corner);
      expect(drawing.strokes()).toEqual([dots(3)]);
    }
  });
});

describe("unfinished", () => {
  /** One stroke of `n` points. */
  const ink = (n: number): Stroke[] => [Array.from({ length: n }, (_, x) => [x, 0])];

  it("needs 3 points for each letter, without the spaces", () => {
    expect(unfinished("ab cd", ink(11))).toBe(true);
    expect(unfinished("ab cd", ink(12))).toBe(false);
    expect(unfinished("ab cd", [...ink(6), ...ink(6)])).toBe(false);
    expect(unfinished("ab cd", [])).toBe(true);
  });
});

describe("handRows", () => {
  it("not logged in: only the reason", () => {
    const rows = handRows(view({ state: null, unread: "Log in first.", loggedIn: false }));
    expect(rows.notice).toEqual({ text: "Log in first.", tone: "secondary", retry: false, logIn: true });
    expect([rows.base, rows.lines, rows.ask, rows.learn, rows.result, rows.remove]).toEqual(Array(6).fill(false));
  });

  it("a state that cannot be read: the reason and a way to try again", () => {
    const rows = handRows(view({ state: null, unread: "No state." }));
    expect(rows.notice).toEqual({ text: "No state.", tone: "bad", retry: true, logIn: false });
  });

  it("a later read that fails: the reason, and the sections of the last state", () => {
    const rows = handRows(view({ unread: "No state." }));
    expect(rows.notice).toEqual({ text: `No state. ${HAND_TEXT.old}`, tone: "bad", retry: true, logIn: false });
    expect([rows.lines, rows.ask, rows.learn]).toEqual([true, true, true]);
  });

  it("a file that cannot be read: what to do, the result and Delete", () => {
    const problem = "Update Notedown to use it.";
    const rows = handRows(view({ state: state({ look: null, model: true, before: true, problem }) }));
    expect(rows.notice).toEqual({ text: problem, tone: "bad", retry: false, logIn: false });
    expect([rows.result, rows.before, rows.remove]).toEqual([true, true, true]);
    expect([rows.lines, rows.ask, rows.practice, rows.learn]).toEqual(Array(4).fill(false));
  });

  it("a file that cannot be read while a step runs: Stop stays", () => {
    for (const job of ["look", "learn"] as const) {
      const running = { job, value: 0.4 };
      const rows = handRows(view({ state: state({ look: null, problem: "Damaged.", running }) }));
      expect([rows.lines, rows.learn]).toEqual([job === "look", job === "learn"]);
    }
  });

  it("no base model: only the download", () => {
    const rows = handRows(view({ state: state({ base: false, look: null, stored: false }) }));
    expect(rows.notice).toBe(null);
    expect(rows.base).toBe(true);
    expect([rows.lines, rows.ask, rows.practice, rows.learn, rows.result, rows.remove]).toEqual(Array(6).fill(false));
  });

  it("never looked: Look for Lines and Practice", () => {
    const rows = handRows(view({ state: state({ look: null, stored: false }) }));
    expect([rows.lines, rows.practice]).toEqual([true, true]);
    expect(rows.counts).toBe(null);
    expect([rows.base, rows.learn, rows.result, rows.remove]).toEqual(Array(4).fill(false));
  });

  it("only drawn lines, no look and no model: they can be deleted", () => {
    for (const base of [true, false]) {
      expect(handRows(view({ state: state({ base, look: null }) })).remove).toBe(true);
    }
  });

  it("23 good lines: says how many are missing, Learn is off", () => {
    const rows = handRows(view({ state: state({ look: look({ good: 23 }) }) }));
    expect(rows.missing).toBe(
      "You need 27 more good lines. Go through the lines to look at, or copy some practice sentences.",
    );
    expect(rows.learnNote).toBe("Learning needs 50 good lines. You have 23.");
    expect(rows.learn).toBe(true);
    expect(rows.canLearn).toBe(false);
  });

  it("564 good lines: the counts, and Learn with the warning of the first time", () => {
    const rows = handRows(view({ state: state({ look: look({ ask: Array.from({ length: 194 }, (_, n) => line(n)) }) }) }));
    expect(rows.counts).toBe("564 good lines, 194 to look at, 240 left out");
    expect(rows.missing).toBe(null);
    expect(rows.canLearn).toBe(true);
    expect(rows.learnNote).toBe(HAND_TEXT.learn);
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
    expect(rows.learnNote).toBe(HAND_TEXT.learn);
  });

  it("a learning that the app did not start is named", () => {
    const rows = handRows(view({ state: state({ learning: true }) }));
    expect(rows.learnNote).toBe(HAND_TEXT.elsewhere);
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
      "You need 1 more good line. Go through the lines to look at, or copy some practice sentences.",
    );
    expect(HAND_TEXT.missing(2, false)).toBe("You need 2 more good lines. Copy some practice sentences.");
    expect(HAND_TEXT.drawn(1)).toBe(
      "1 line saved in this visit. The numbers on this page change after the next Look for Lines.",
    );
    expect(HAND_TEXT.drawn(2)).toMatch(/^2 lines saved in this visit\. /);
    expect(HAND_TEXT.rare("JQ4")).toBe("Sentences with letters that are still rare in your lines: J Q 4");
    expect(HAND_TEXT.copy).toBe(
      "Copy these into any note, one sentence per line. After the next sync and OCR, press Look for Lines again.",
    );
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
      ["../settings/hand.ts", "../settings/handState.svelte.ts", "../settings/**/{Hand*,DrawArea}.svelte"],
      { query: "?raw", import: "default", eager: true },
    );
    expect(Object.keys(sources).length).toBe(8);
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

  it("an answer that fails, and the read after it too: the lines and the typed text stay", async () => {
    answers.hand_answer = refuse("The disk is full.");
    answers.hand_status = refuse("The state could not be read.");
    hand.draft = "typed";
    await store.right();
    await settle();
    expect(hand.problems).toEqual({ ask: "The disk is full." });
    expect(hand.unread).toBe("The state could not be read.");
    expect(ids()).toHaveLength(3);
    expect(hand.draft).toBe("typed");
    answers.hand_status = state();
    await store.openHand(`account-${account}`);
    expect(hand.unread).toBe(null);
    expect(hand.draft).toBe("typed");
  });

  it("an answer says that it is being saved, also when it fails", async () => {
    for (const end of [() => Promise.resolve(null), refuse("The disk is full.")]) {
      const slow = later<null>();
      answers.hand_answer = () => slow.promise.then(end);
      const saving = store.right();
      expect(hand.saving).toBe(true);
      slow.end(null);
      await saving;
      expect(hand.saving).toBe(false);
    }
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

  it("a step that is refused does not run, also when the state cannot be read", async () => {
    await open(state(), { hand_learn: refuse("No.") });
    answers.hand_status = refuse("The state could not be read.");
    await store.start("learn");
    await settle();
    expect(hand.state).toEqual(state());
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

  it("a swap that fails: which model is in use is not known, so its numbers go", async () => {
    const both = state({ model: true, before: true });
    await open(both, { hand_swap: refuse("The state could not be read.") });
    hand.learned = { used: 60, readable: 1, words: 80 };
    await store.swap();
    expect(hand.learned).toBe(null);
  });

  it("a learning that this window did not start takes the numbers away", async () => {
    await open(state({ model: true }));
    hand.learned = { used: 60, readable: 1, words: 80 };
    answers.hand_status = state({ model: true, learning: true });
    await store.openHand(`account-${account}`);
    expect(hand.learned).toBe(null);
  });

  it("a learning that failed or was stopped keeps the numbers of the model in use", async () => {
    await open(state({ model: true }), { hand_stop: state({ model: true }) });
    const learned = { used: 60, readable: 1, words: 80 };
    hand.learned = learned;
    await store.start("learn");
    await store.stop();
    await store.start("learn");
    event("hand-failed", { job: "learn", done: false, text: "No." });
    await settle();
    expect(hand.learned).toEqual(learned);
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
  const nothing = state({ look: null, stored: false });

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

describe("the practice", () => {
  const sentences = ["ab", "cd", "ef"];
  const found = { sentences, rare: "JQ" };
  /** Draws enough for a sentence of two letters. */
  function drawSome() {
    store.penDown([[1, 2]]);
    store.penMove([1, 2, 3, 4, 5].map((n) => [n + 1.5, n]));
    store.penUp();
  }
  const ink: Stroke[] = [[[1, 2], ...[1, 2, 3, 4, 5].map((n): [number, number] => [n + 1.5, n])]];

  async function openPractice(now = state(), more: Record<string, unknown> = {}) {
    await open(now, { hand_practice: found, ...more });
    await store.practise();
    calls.length = 0;
  }

  it("shows 10 sentences, also when one is left out", async () => {
    const many = Array.from({ length: 30 }, (_, n) => String.fromCharCode(97 + n) + "x");
    await openPractice(state(), { hand_practice: (args: Args) => ({ sentences: many.slice(0, args?.count as number), rare: "" }) });
    expect(hand.sentences).toEqual(many.slice(0, 10));
    drawSome();
    await store.next();
    await store.practise();
    expect(hand.sentences).toEqual(many.slice(1, 11));
    // The one that is being written counts too.
    drawSome();
    await store.practise();
    expect(hand.sentences).toEqual(["bx", ...many.slice(2, 11)]);
  });

  it("sentences that were saved during a read do not come back with it", async () => {
    await openPractice();
    const slow = later<typeof found>();
    answers.hand_practice = () => slow.promise;
    const reading = store.practise();
    for (let n = 0; n < 2; n += 1) {
      drawSome();
      await store.next();
    }
    slow.end({ sentences: ["ab", "cd", "gh"], rare: "" });
    await reading;
    expect(hand.sentences).toEqual(["gh"]);
  });

  it("asks for sentences only when the person wants them", async () => {
    await open(state(), { hand_practice: found });
    expect(sent("hand_practice")).toEqual([]);
    await store.practise();
    expect(sent("hand_practice")).toEqual([{ count: 20 }]);
    expect(hand.sentences).toEqual(sentences);
    expect(store.sentence()).toBe("ab");
  });

  it("says why there are no sentences", async () => {
    await open(state(), { hand_practice: refuse("The notes cannot be read.") });
    await store.practise();
    await settle();
    expect(hand.problems).toEqual({ practice: "The notes cannot be read." });
    expect(hand.finding).toBe(false);
  });

  it("Next saves the strokes with exactly the sentence and shows another one", async () => {
    await openPractice();
    drawSome();
    expect(hand.strokes).toEqual(ink);
    await store.next();
    expect(sent("hand_draw")).toEqual([{ text: "ab", strokes: ink }]);
    expect(store.sentence()).toBe("cd");
    expect(hand.strokes).toEqual([]);
    expect(hand.drawn).toBe(1);
    // The numbers change with a new look, the state is not asked for.
    expect(sent("hand_status")).toEqual([]);
  });

  it("Next does nothing for a line that is not finished", async () => {
    await openPractice();
    store.penDown([[1, 2]]);
    store.penUp();
    await store.next();
    expect(calls).toEqual([]);
    expect(hand.strokes).toEqual([[[1, 2]]]);
  });

  it("a save that fails keeps the drawing and the sentence and says why", async () => {
    await openPractice(state(), { hand_draw: refuse("The disk is full.") });
    drawSome();
    await store.next();
    await settle();
    expect(hand.problems).toEqual({ draw: "The disk is full." });
    expect(hand.strokes).toEqual(ink);
    expect(store.sentence()).toBe("ab");
    expect(hand.drawn).toBe(0);
    answers.hand_draw = null;
    await store.next();
    expect(hand.problems).toEqual({});
    expect(hand.drawn).toBe(1);
  });

  it("while a line is saved the pen, Undo, Clear and a second Next do nothing", async () => {
    await openPractice();
    const slow = later<null>();
    answers.hand_draw = () => slow.promise;
    drawSome();
    const saving = store.next();
    drawSome();
    store.undoStroke();
    store.clearDrawing();
    await store.next();
    expect(hand.strokes).toEqual(ink);
    slow.end(null);
    await saving;
    expect(sent("hand_draw")).toHaveLength(1);
    expect(store.sentence()).toBe("cd");
  });

  it("after the last sentence it asks for more and does not show the same one again", async () => {
    await openPractice(state(), { hand_practice: { sentences: ["ab"], rare: "" } });
    answers.hand_practice = { sentences: ["ab", "gh"], rare: "" };
    drawSome();
    await store.next();
    await settle();
    expect(sent("hand_practice")).toHaveLength(1);
    expect(store.sentence()).toBe("gh");
  });

  it("a new look brings new sentences, but the one that is being written stays", async () => {
    await openPractice();
    answers.hand_practice = { sentences: ["gh", "ab"], rare: "" };
    drawSome();
    event("hand-done", { job: "look", status: state(), learned: null });
    await settle();
    expect(hand.sentences).toEqual(["ab", "gh"]);
    expect(hand.strokes).toEqual(ink);
    store.clearDrawing();
    event("hand-done", { job: "look", status: state(), learned: null });
    await settle();
    expect(store.sentence()).toBe("gh");
  });

  it("a new look reads no sentences that nobody asked for", async () => {
    await open(state(), { hand_practice: found });
    event("hand-done", { job: "look", status: state(), learned: null });
    await settle();
    expect(sent("hand_practice")).toEqual([]);
  });

  it("a saved line can be deleted at once, without a look and a model", async () => {
    await openPractice(state({ look: null, stored: false }));
    drawSome();
    await store.next();
    expect(handRows(view({ state: hand.state })).remove).toBe(true);
  });

  it("an old state of a step that ends after the save is read again", async () => {
    const old = state({ look: null, stored: false });
    await openPractice(old);
    await store.start("pull");
    drawSome();
    await store.next();
    answers.hand_status = state({ look: null });
    event("hand-done", { job: "pull", status: old, learned: null });
    await settle();
    expect(hand.state?.stored).toBe(true);
    expect(sent("hand_status")).toHaveLength(1);
  });

  it("a delete blocks the pen and takes the drawing and the sentences with it", async () => {
    await openPractice();
    drawSome();
    const gone = later<HandState>();
    answers.hand_delete = () => gone.promise;
    const deleting = store.remove();
    calls.length = 0;
    drawSome();
    store.undoStroke();
    store.clearDrawing();
    await store.next();
    await store.practise();
    expect(calls).toEqual([]);
    expect(hand.strokes).toEqual(ink);
    gone.end(state({ look: null, stored: false }));
    await deleting;
    expect(hand.strokes).toEqual([]);
    expect(hand.sentences).toBe(null);
    expect(hand.drawn).toBe(0);
  });

  it("another account gets nothing of the drawing, also when the save ends late", async () => {
    await openPractice();
    const slow = later<null>();
    answers.hand_draw = () => slow.promise;
    drawSome();
    const saving = store.next();
    await store.openHand("someone else");
    expect(hand.strokes).toEqual([]);
    expect(hand.sentences).toBe(null);
    slow.end(null);
    await saving;
    expect(hand.drawn).toBe(0);
    expect(hand.savingLine).toBe(false);
    // A new stroke does not go on with the old ones.
    store.penMove([[5, 5]]);
    expect(hand.strokes).toEqual([]);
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
    const shown = () => render(HandwritingPage, { props: { onAccount: () => {} } }).body.includes(HAND_TEXT.removeQuestion);
    expect(shown()).toBe(false);
    hand.asking = true;
    expect(shown()).toBe(true);
    await store.openHand("another");
    expect(shown()).toBe(false);
  });
});

describe("the page", () => {
  const body = () => render(HandwritingPage, { props: { onAccount: () => {} } }).body.replace(/<!--[\s\S]*?-->/g, "");

  it("shows why a file cannot be read, with the result and Delete", async () => {
    await open(state({ look: null, model: true, problem: "The file is damaged." }));
    const html = body();
    // For the eyes and for VoiceOver.
    expect(html.split("The file is damaged.")).toHaveLength(3);
    expect(html).toContain("Export...");
    expect(html).toContain("Delete...");
    for (const not of ["Look for Lines", "Practice", "Learn My Handwriting", "Retry"]) expect(html).not.toContain(not);
  });

  it("says at the export that the model is private and for non-commercial use", async () => {
    await open(state({ model: true }));
    const html = body();
    expect(html).toContain("It can imitate your handwriting, so keep it private.");
    expect(html).toContain("It is for non-commercial use.");
  });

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

  it("shows the practice between the lines and Learn, first without sentences", async () => {
    await open(state());
    const html = body();
    const places = ["Lines to look at", ">Practice<", ">Learn<"].map((title) => html.indexOf(title));
    expect(places).toEqual(places.toSorted((a, b) => a - b));
    expect(places[0]).toBeGreaterThan(0);
    expect(html).toContain("Show Sentences");
  });

  it("shows the sentences to copy, and a drawing that is not saved yet comes first", async () => {
    await open(state(), { hand_practice: { sentences: ["ab", "cd"], rare: "JQ" } });
    await store.practise();
    let html = body();
    expect(html).toContain(HAND_TEXT.copy);
    expect(html).toMatch(/<li[^>]*>ab<\/li>\s*<li[^>]*>cd<\/li>/);
    store.penDown([[1, 2]]);
    store.penUp();
    html = body();
    expect(html).not.toContain(HAND_TEXT.copy);
    expect(html).toContain('d="M1 2L1 2"');
    expect(html).toMatch(/<button[^>]*disabled[^>]*>Next<\/button>/);
    expect(html).toMatch(/<button(?![^>]*disabled)[^>]*>Undo<\/button>\s*<button(?![^>]*disabled)[^>]*>Clear<\/button>/);
  });

  it("Right is off for an empty text", async () => {
    await open(state());
    hand.draft = " ";
    expect(body()).toMatch(/<button[^>]*type="submit"[^>]*disabled[^>]*>Right<\/button>/);
  });

  it("while an answer is saved the field is read-only and the buttons are marked, not off", async () => {
    await open(state());
    const field = () => body().match(/<input[^>]*aria-label="Text of the line"[^>]*>/)![0];
    expect(field()).not.toContain("readonly");
    hand.saving = true;
    const html = body();
    expect(field()).toContain("readonly");
    hand.saving = false;
    for (const name of ["Skip", "Leave Out", "Right"]) {
      const button = html.match(new RegExp(`<button([^>]*)>${name}</button>`))![1];
      expect(button).toContain('aria-disabled="true"');
      // A button that is off loses the focus.
      expect(button.replace("aria-disabled", "")).not.toContain("disabled");
    }
  });

  it("a look that failed shows the reason and the counts of the last one", async () => {
    await open(state());
    hand.problems = { look: "The notes could not be read." };
    const html = body();
    expect(html).toContain("The notes could not be read.");
    expect(html).toContain(HAND_TEXT.counts(look()));
  });

  it("names the numbers after the model in use", async () => {
    await open(state({ model: true }));
    hand.learned = { used: 592, readable: 46, words: 80 };
    expect(body()).toMatch(/Model in use<\/span>[\s\S]*46 of 80 test words can be read/);
    hand.learned = null;
    expect(body()).not.toContain("Model in use");
  });

  it("without a login it leads to the Account page", async () => {
    answers = { hand_status: refuse("Log in first.") };
    await store.openHand("nobody");
    expect(body()).toContain("Open Account</button>");
  });

  it("every control is off while a delete runs", async () => {
    await open(state({ model: true, before: true }), { hand_practice: { sentences: ["ab"], rare: "" } });
    await store.right();
    await store.practise();
    store.penDown([[1, 2], [2, 3], [3, 4], [4, 5], [5, 6], [6, 7]]);
    store.penUp();
    hand.deleting = true;
    const controls = body().match(/<(button|input)\b[^>]*>/g) ?? [];
    hand.deleting = false;
    expect(controls.length).toBeGreaterThan(8);
    for (const control of controls) expect(control).toContain("disabled");
  });
});
