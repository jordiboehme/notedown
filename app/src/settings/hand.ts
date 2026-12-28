import type { HandLearned, HandLine, HandLook, HandState, Stroke } from "./api";

// The texts of the Handwriting page, what it shows in each state, the ink as an SVG path, the
// strokes of a pen and the counts after an answer. handState.svelte.ts keeps the state and runs the commands.

/** The good lines that a learning needs (notedown-hand, ENOUGH). */
const ENOUGH = 50;

const count = (n: number, one: string, more: string) => `${n} ${n === 1 ? one : more}`;

export const HAND_TEXT = {
  reading: "Looking at your handwriting...",
  /** After the reason why a new read failed. */
  old: "This page shows what was read before.",
  size: "15 MB",
  terms:
    "The base model comes from Ductus and learned from the IAM handwriting database. It is for non-commercial use, and so is the model that learns your hand.",
  look: "Notedown looks for written lines in your notes and checks which ones are good to learn from. This happens on your Mac.",
  counts: (look: HandLook) =>
    `${count(look.good, "good line", "good lines")}, ${look.ask.length} to look at, ${look.leftOut} left out`,
  missing: (lines: number, unsure: boolean) =>
    `You need ${count(lines, "more good line", "more good lines")}. ${
      unsure ? "Go through the lines to look at, or copy some practice sentences." : "Copy some practice sentences."
    }`,
  /** Why lines of some notes are not there; null when nothing is missing. */
  notUsed: ({ unreadable, landscape, waiting }: HandLook): string | null => {
    const parts: string[] = [];
    if (unreadable > 0) parts.push(`${count(unreadable, "note", "notes")} could not be read.`);
    if (landscape > 0) {
      parts.push(`${count(landscape, "landscape page was", "landscape pages were")} left out.`);
    }
    if (waiting > 0) {
      parts.push(`${count(waiting, "page waits for its", "pages wait for their")} text. Look again later.`);
    }
    return parts.length > 0 ? parts.join(" ") : null;
  },
  ask: "Correct the text if it is wrong, then press Right. Leave out what is not normal writing.",
  allSeen: "You looked at all lines.",
  /** `rare`: null before the first look. */
  rare: (rare: string | null) =>
    rare === ""
      ? "Your lines hold enough of every letter. You can still add more."
      : `Sentences with letters that are still rare in your lines${rare === null ? "." : `: ${[...rare].join(" ")}`}`,
  finding: "Looking for sentences...",
  copy: "Copy these into any note, one sentence per line. After the next sync and OCR, press Look for Lines again.",
  draw: "Write exactly this sentence in one line, with a tablet, a pen or the trackpad. Next saves it when all of it is there.",
  area: "Drawing area",
  strokes: (n: number) => (n === 0 ? "Nothing is written yet" : `Your writing: ${count(n, "stroke", "strokes")}`),
  drawn: (lines: number) =>
    `${count(lines, "line", "lines")} saved in this visit. The numbers on this page change after the next Look for Lines.`,
  ink: (text: string) => `Your handwriting. The text that was read: ${text}`,
  sampleInk: (text: string) => `In your handwriting: ${text}`,
  warning:
    "The new model can imitate your handwriting. Only let it learn a hand whose owner agrees, and keep the file private.",
  learn: "This takes about 10 minutes. You can use your Mac meanwhile.",
  /** Why Learn is off. */
  few: (good: number) => `Learning needs ${ENOUGH} good lines. You have ${good}.`,
  elsewhere: "A learning runs that this window did not start. Open this page again when it is done.",
  stopped: "The learning was stopped.",
  kept: "The handwriting model from before is still in place.",
  readable: ({ readable, words }: HandLearned) => `${readable} of ${words} test words can be read`,
  firstSample: "Notedown can write like me.",
  writing: "Writing...",
  hardToRead: "This one is hard to read. Write it again for another try.",
  try: "Each time it looks a little different.",
  tryField: "Your own text",
  export: "Saves the model as a file. It can imitate your handwriting, so keep it private. It is for non-commercial use.",
  exported: (path: string) => `Saved to ${path}`,
  swap: "Two learnings can differ. The model in use is kept, so you can change back.",
  remove: "Removes all that Notedown learned from your handwriting.",
  removeQuestion:
    "Delete your handwriting? Notedown deletes your answers, the lines you drew and the handwriting models of this account. Your notes stay.",
  removing: "Deleting...",
};

/** What the rows depend on. */
export interface HandView {
  /** null until it is read, and when it cannot be read. */
  state: HandState | null;
  /** Why the state could not be read. */
  unread: string | null;
  loggedIn: boolean;
  learned: HandLearned | null;
  /** How the last learning ended when it gave no model. */
  learnEnd: "failed" | "stopped" | null;
  deleting: boolean;
}

/** What the page shows and which buttons work. */
export interface HandRows {
  /** Instead of all sections while the state is not known; above them when a new read failed or
   * a file cannot be read.
   * `logIn`: the Account page is the next step. */
  notice: { text: string; tone: "secondary" | "bad"; retry: boolean; logIn: boolean } | null;
  /** The sections. */
  base: boolean;
  lines: boolean;
  ask: boolean;
  practice: boolean;
  learn: boolean;
  result: boolean;
  remove: boolean;
  counts: string | null;
  missing: string | null;
  notUsed: string | null;
  running: HandState["running"];
  /** Why Learn is off, how the last learning ended, or how long one takes. */
  learnNote: string;
  /** Nothing was learned yet: the warning shows. */
  firstTime: boolean;
  /** A learning gave no model, and the one before is still in use. */
  kept: boolean;
  readable: string | null;
  before: boolean;
  /** Download and Look for Lines work. */
  canStart: boolean;
  canLearn: boolean;
  canSwap: boolean;
}

export function handRows({ state, unread, loggedIn, learned, learnEnd, deleting }: HandView): HandRows {
  const look = state?.look ?? null;
  const base = state?.base ?? false;
  const model = state?.model ?? false;
  const running = state?.running ?? null;
  const canStart = state !== null && running === null && !deleting;
  const missing = look === null ? 0 : ENOUGH - look.good;
  let notice: HandRows["notice"] = null;
  if (state === null) {
    const failed = unread !== null && loggedIn;
    notice = {
      text: unread ?? HAND_TEXT.reading,
      tone: failed ? "bad" : "secondary",
      retry: failed,
      logIn: unread !== null && !loggedIn,
    };
  } else if (unread !== null) {
    notice = { text: `${unread} ${HAND_TEXT.old}`, tone: "bad", retry: true, logIn: false };
  } else if (state.problem !== null) {
    notice = { text: state.problem, tone: "bad", retry: false, logIn: false };
  }
  // The steps need the file that cannot be read. One that runs keeps its Stop.
  const works = base && (state?.problem ?? null) === null;
  let learnNote = HAND_TEXT.learn;
  if (state?.learning && running?.job !== "learn") learnNote = HAND_TEXT.elsewhere;
  else if (look !== null && missing > 0) learnNote = HAND_TEXT.few(look.good);
  else if (learnEnd === "stopped") learnNote = HAND_TEXT.stopped;
  return {
    notice,
    base: state !== null && !base,
    lines: works || (base && running?.job === "look"),
    ask: works && look !== null && look.ask.length > 0,
    practice: works,
    learn: (works && look !== null) || (base && running?.job === "learn"),
    result: model,
    remove: state?.stored ?? false,
    counts: look && HAND_TEXT.counts(look),
    missing: look && missing > 0 ? HAND_TEXT.missing(missing, look.ask.length > 0) : null,
    notUsed: look && HAND_TEXT.notUsed(look),
    running,
    learnNote,
    firstTime: !model,
    kept: model && learnEnd !== null,
    readable: model && learned ? HAND_TEXT.readable(learned) : null,
    before: model && (state?.before ?? false),
    canStart,
    canLearn: canStart && look !== null && missing <= 0 && !state?.learning,
    canSwap: state !== null && !deleting && !state.learning && running?.job !== "learn",
  };
}

const short = (n: number) => String(Math.round(n * 1000) / 1000);

/** The strokes as one SVG path, and a view box around them with some room for the pen. */
export function svgPath(strokes: Stroke[]): { d: string; viewBox: string } {
  let [left, top, right, bottom] = [Infinity, Infinity, -Infinity, -Infinity];
  let d = "";
  for (const stroke of strokes) {
    // A line to its own start: the round pen makes a dot of it.
    const points = stroke.length === 1 ? [stroke[0], stroke[0]] : stroke;
    points.forEach(([x, y], i) => {
      d += `${i === 0 ? "M" : "L"}${short(x)} ${short(y)}`;
      left = Math.min(left, x);
      top = Math.min(top, y);
      right = Math.max(right, x);
      bottom = Math.max(bottom, y);
    });
  }
  if (d === "") return { d, viewBox: "0 0 1 1" };
  const [width, height] = [right - left, bottom - top];
  // Very small ink is shown like a dot: its own size would be rounded to nothing.
  const pad = Math.max(width, height) < 0.1 ? 1 : Math.max(height * 0.1, width * 0.01);
  return { d, viewBox: [left - pad, top - pad, width + 2 * pad, height + 2 * pad].map(short).join(" ") };
}

/** The strokes of a pen, in the order they were written. */
export function createDrawing() {
  let done: Stroke[] = [];
  /** The stroke while the pen is down. */
  let open: Stroke | null = null;

  function move(x: number, y: number): void {
    if (open === null || !Number.isFinite(x) || !Number.isFinite(y)) return;
    const last = open.at(-1);
    if (last === undefined || last[0] !== x || last[1] !== y) open.push([x, y]);
  }

  /** The pen is up, or its pointer is lost. */
  function up(): void {
    if (open !== null && open.length > 0) done = [...done, open];
    open = null;
  }

  return {
    down(x: number, y: number): void {
      up();
      open = [];
      move(x, y);
    },
    move,
    up,
    /** Removes the last stroke. */
    undo(): void {
      up();
      done = done.slice(0, -1);
    },
    clear(): void {
      done = [];
      open = null;
    },
    /** A finished stroke is the same array each time; the open one is a copy. */
    strokes: (): Stroke[] => (open !== null && open.length > 0 ? [...done, [...open]] : done),
  };
}

type Place = { clientX: number; clientY: number };
type Corner = { left: number; top: number };

/** The points of a pointer event from the corner of the area, also those that came since the
 * event before, where the web view tells them. */
export function penPoints(
  event: Place & { getCoalescedEvents?: () => Place[] },
  corner: Corner,
): Stroke {
  const all = event.getCoalescedEvents?.() ?? [];
  return (all.length > 0 ? all : [event]).map(({ clientX, clientY }) => [clientX - corner.left, clientY - corner.top]);
}

/** What the pen needs to know of a pointer event. */
type Press = Parameters<typeof penPoints>[0] & {
  pointerId: number;
  pointerType?: string;
  button: number;
  buttons: number;
  ctrlKey: boolean;
};

/** Turns pointer events into strokes. One pointer writes at a time, with its main button. The
 * release can get lost, for example to a menu: then the next event of the pointer ends the stroke. */
export function createPen(ink: { down(points: Stroke): void; move(points: Stroke): void; up(): void }) {
  /** The pointer that writes. */
  let id: number | null = null;
  let type: string | undefined;

  function finish(): void {
    if (id !== null) ink.up();
    id = null;
  }

  return {
    /** Whether a stroke starts. */
    down(event: Press, corner: Corner): boolean {
      if (id !== null && event.pointerId !== id) {
        // There is one pen and one mouse: with a new id its release was lost. Fingers are many.
        if (event.pointerType !== type || (type !== "pen" && type !== "mouse")) return false;
        finish();
      }
      const main = event.button === 0;
      // Another button can go down in the middle of a stroke.
      if (main || (event.buttons & 1) === 0) finish();
      // A Ctrl-click is a right click.
      if (!main || event.ctrlKey) return false;
      id = event.pointerId;
      type = event.pointerType;
      ink.down(penPoints(event, corner));
      return true;
    },
    /** False when the release of the pointer that writes was lost. */
    move(event: Press, corner: Corner): boolean {
      if (event.pointerId !== id) return true;
      if ((event.buttons & 1) === 0) {
        finish();
        return false;
      }
      ink.move(penPoints(event, corner));
      return true;
    },
    /** The pointer is up, cancelled or lost. */
    end(event: { pointerId: number }): void {
      if (event.pointerId === id) finish();
    },
  };
}

/** Too few points for the text: fewer than 3 for each letter. */
export function unfinished(text: string, strokes: Stroke[]): boolean {
  const letters = [...text.replace(/\s/g, "")].length;
  return strokes.reduce((sum, stroke) => sum + stroke.length, 0) < 3 * letters;
}

/** Where an answer counts: a right text makes a good line. */
export type Counted = "good" | "leftOut";

/** The look after an answer for a line, counted as `notedown hand status` does it. */
export function answered(look: HandLook, id: string, as: Counted): HandLook {
  const ask = look.ask.filter((line) => line.id !== id);
  return ask.length === look.ask.length ? look : { ...look, ask, [as]: look[as] + 1 };
}

/** The look after the answer for `line` was taken back; the line is at `index` again. */
export function takenBack(look: HandLook, line: HandLine, index: number, as: Counted): HandLook {
  if (look.ask.some((other) => other.id === line.id)) return look;
  return { ...look, ask: look.ask.toSpliced(index, 0, line), [as]: look[as] - 1 };
}
