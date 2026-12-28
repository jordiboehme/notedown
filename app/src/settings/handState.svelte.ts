import { listen } from "@tauri-apps/api/event";
import {
  failure,
  HAND_DONE_EVENT,
  HAND_FAILED_EVENT,
  HAND_PROGRESS_EVENT,
  handAnswer,
  handDelete,
  handExport,
  type HandFailed,
  type HandJob,
  type HandLearned,
  type HandLine,
  handLearn,
  type HandLook,
  handLook,
  handPractice,
  handPull,
  type HandState,
  handStatus,
  handStop,
  handSwap,
  handWrite,
  type HandWritten,
} from "./api";
import { answered, type Counted, HAND_TEXT, takenBack } from "./hand";

// What the Handwriting page knows, and its commands. It lives as long as the settings window,
// so a page change loses nothing. The lines and samples are private: they are only
// here, in the memory of the window, and are forgotten with a delete and for another account.
//
// The state is read when the page opens, after a failed step, after an error, and when a step
// ends while an answer is saved, never on a timer. The answers are counted here.

/** Where an error shows: at its step or its control. */
export type HandPlace = HandJob | "ask" | "practice" | "write" | "export" | "swap" | "delete";

interface Undo {
  line: HandLine;
  index: number;
  as: Counted;
}

/** All of it belongs to one account: a new field needs its line in `reset`. */
class Hand {
  state = $state.raw<HandState | null>(null);
  /** Why the last read of the state failed. The state from before it stays. */
  unread = $state<string | null>(null);
  /** The error of each place, the newest at the end. It stays until its place is used again. */
  problems = $state.raw<Partial<Record<HandPlace, string>>>({});
  /** The line that is shown: its index in the lines to look at, and its text in the field. */
  at = $state(0);
  draft = $state("");
  /** An answer is being saved. */
  saving = $state(false);
  /** The answers since the last look, the last one at the end. */
  undo = $state.raw<Undo[]>([]);
  /** The sentences to copy, once the person asked for them. */
  sentences = $state.raw<string[] | null>(null);
  finding = $state(false);
  /** The numbers of the model in use. Only known until the app quits, and null when another
   * model can be in use. */
  learned = $state.raw<HandLearned | null>(null);
  learnEnd = $state<"failed" | "stopped" | null>(null);
  sample = $state.raw<(HandWritten & { text: string }) | null>(null);
  writing = $state(false);
  /** Where the model was exported to. */
  exported = $state<string | null>(null);
  /** The command that a button waits for. */
  busy = $state<"stop" | "swap" | "export" | null>(null);
  /** The question before a delete is open. It is about this account only. */
  asking = $state(false);
  deleting = $state(false);
}

export const hand = new Hand();

/** The account and data folder that `hand` belongs to. */
let place: string | null = null;
/** Counts the accounts and deletes: an answer from before one is dropped. */
let epoch = 0;
/** The last read of the state, and whether it still runs. An older one is dropped. */
let lastRead = 0;
let reading = false;
/** Counts the answers that were sent, also the failed ones: they can be saved all the same. */
let answers = 0;
/** `answers` at the start of the step that runs. */
let answersAtStart = 0;
/** A state came while an answer was being saved: it is read again after the answer. */
let readAfterSave = false;
let writes = 0;
let seed = 0;
/** The sentences that are shown at a time. */
const SENTENCES = 10;
/** Counts the reads of the sentences. An older one is dropped. */
let finds = 0;

function reset(): void {
  hand.state = null;
  hand.unread = null;
  hand.problems = {};
  hand.at = 0;
  hand.draft = "";
  hand.undo = [];
  hand.sentences = null;
  hand.finding = false;
  hand.learned = null;
  hand.learnEnd = null;
  hand.sample = null;
  hand.writing = false;
  hand.exported = null;
  hand.busy = null;
  hand.asking = false;
  hand.deleting = false;
  epoch += 1;
  writes += 1;
  finds += 1;
  hand.saving = false;
  readAfterSave = false;
}

/** Shows an error at its place, or none any more. */
function setProblem(at: HandPlace, text: string | null): void {
  const { [at]: _, ...others } = hand.problems;
  hand.problems = text === null ? others : { ...others, [at]: text };
}

const lines = () => hand.state?.look?.ask ?? [];

/** Shows the line at `index`, or the first one after the last. */
function show(index: number): void {
  hand.at = index < lines().length ? index : 0;
  hand.draft = lines()[hand.at]?.text ?? "";
}

/** A state from the program. The line that is shown stays, with what was typed. */
function take(state: HandState): void {
  lastRead += 1;
  reading = false;
  const id = lines()[hand.at]?.id;
  hand.state = state;
  hand.unread = null;
  // A learning that this window did not start: it can change the model.
  if (!state.model || (state.learning && state.running?.job !== "learn")) hand.learned = null;
  const index = lines().findIndex((line) => line.id === id);
  if (index < 0) show(0);
  else hand.at = index;
}

/** Takes the state that a command or a step read at its end. `before` is `answers` at its start:
 * a later answer can be missing in the state, so it is read again. */
function takeEnd(state: HandState, before: number): void {
  take(state);
  if (hand.saving) readAfterSave = true;
  else if (answers !== before) void read();
}

async function read(): Promise<void> {
  const mine = (lastRead += 1);
  reading = true;
  try {
    const state = await handStatus();
    if (mine === lastRead) take(state);
  } catch (error) {
    if (mine !== lastRead) return;
    reading = false;
    hand.unread = failure(error);
  }
}

function setLook(change: (look: HandLook) => HandLook): void {
  if (hand.state?.look) hand.state = { ...hand.state, look: change(hand.state.look) };
}

/** Runs a command of the control `at`. An error shows there, and the state is read again after
 * `failed`: when that fails too, the last state stays. */
async function run(at: HandPlace, command: () => Promise<void>, failed?: () => void): Promise<void> {
  const mine = epoch;
  setProblem(at, null);
  try {
    await command();
  } catch (error) {
    if (mine !== epoch) return;
    setProblem(at, failure(error));
    failed?.();
    await read();
  }
}

let listening: Promise<unknown> | null = null;

/** Follows the steps for the life of the window. */
function follow(): Promise<unknown> {
  return Promise.all([
    listen<{ job: HandJob; value: number }>(HAND_PROGRESS_EVENT, ({ payload }) => {
      // A late one, after a stop, must not show the step as running.
      if (hand.state?.running?.job === payload.job) hand.state = { ...hand.state, running: payload };
    }),
    listen<{ job: HandJob; status: HandState; learned: HandLearned | null }>(HAND_DONE_EVENT, ({ payload }) => {
      // With the base model the steps that missed it can start again.
      if (payload.job === "pull") hand.problems = {};
      else setProblem(payload.job, null);
      if (payload.job === "look") newLook();
      takeEnd(payload.status, answersAtStart);
      if (payload.job === "learn") newModel(payload.learned);
    }),
    listen<HandFailed>(HAND_FAILED_EVENT, ({ payload }) => {
      const { job, done, text } = payload;
      setProblem(job, text);
      if (hand.state) hand.state = { ...hand.state, running: null };
      if (job === "look" && done) newLook();
      if (job === "learn" && !done) hand.learnEnd = "failed";
      if (job === "learn" && done) hand.learned = null;
      void read().then(() => {
        if (job === "learn" && done) newModel(null);
      });
    }),
  ]);
}

/** The lines were judged again: the answers are in it, and other letters can be rare now. */
function newLook(): void {
  hand.undo = [];
  if (hand.sentences !== null) void practise();
}

/** Another model is in use: the sample is written again with it. */
function newModel(learned: HandLearned | null): void {
  const text = hand.sample?.text ?? HAND_TEXT.firstSample;
  hand.learned = learned;
  hand.learnEnd = null;
  hand.sample = null;
  hand.exported = null;
  // A write with the model before is dropped.
  writes += 1;
  hand.writing = false;
  if (hand.state?.model) void write(text);
}

/** The page opens, or the account changes; `now` names the account and its data folder. */
export async function openHand(now: string): Promise<void> {
  hand.asking = false;
  if (now !== place) {
    place = now;
    reset();
  }
  const mine = epoch;
  try {
    // Before the read: the end of a step must not get lost between the two.
    await (listening ??= follow());
  } catch (error) {
    listening = null;
    if (mine === epoch) hand.unread = failure(error);
    return;
  }
  if (mine !== epoch) return;
  await read();
  if (mine === epoch && hand.state?.model && hand.sample === null) void write(HAND_TEXT.firstSample);
}

const COMMANDS = { pull: handPull, look: handLook, learn: handLearn };

export async function start(job: HandJob): Promise<void> {
  if (hand.state === null || hand.state.running !== null || hand.deleting) return;
  hand.state = { ...hand.state, running: { job, value: 0 } };
  answersAtStart = answers;
  if (job === "learn") hand.learnEnd = null;
  // A read from before the start does not know the step: it is made again.
  const again = reading;
  lastRead += 1;
  reading = false;
  await run(job, COMMANDS[job], () => {
    if (hand.state) hand.state = { ...hand.state, running: null };
  });
  if (again && hand.problems[job] === undefined) await read();
}

export async function stop(): Promise<void> {
  const job = hand.state?.running?.job;
  if (job === undefined || hand.busy !== null || hand.deleting) return;
  const mine = epoch;
  const before = answers;
  hand.busy = "stop";
  await run(job, async () => {
    const state = await handStop();
    if (mine !== epoch) return;
    // Else the learning ended by itself meanwhile, and its event came.
    if (job === "learn" && hand.state?.running) hand.learnEnd = "stopped";
    takeEnd(state, before);
  });
  if (mine === epoch) hand.busy = null;
}

/** Saves an answer, one at a time, and then counts it with `count`. */
async function save(answer: Parameters<typeof handAnswer>[0], count: () => void): Promise<void> {
  if (hand.saving || hand.deleting) return;
  hand.saving = true;
  const mine = epoch;
  const before = hand.undo;
  await run("ask", async () => {
    let again = false;
    try {
      await handAnswer(answer);
    } finally {
      if (mine === epoch) {
        again = readAfterSave;
        readAfterSave = false;
        hand.saving = false;
        answers += 1;
      }
    }
    if (mine !== epoch) return;
    // After a new look only the program knows whether the answer is in the counts.
    again ||= reading || hand.undo !== before;
    if (hand.undo === before) count();
    if (again) await read();
  });
}

function answer(as: Counted, text?: string): Promise<void> {
  const index = hand.at;
  const line = lines()[index];
  if (line === undefined) return Promise.resolve();
  return save(text === undefined ? { id: line.id, leaveOut: true } : { id: line.id, text }, () => {
    hand.undo = [...hand.undo, { line, index, as }];
    setLook((look) => answered(look, line.id, as));
    show(index);
  });
}

/** The text in the field is right. */
export async function right(): Promise<void> {
  const text = hand.draft.trim();
  if (text !== "") await answer("good", text);
}

export const leaveOut = () => answer("leftOut");

/** The next line without an answer; after the last one the first. */
export function skip(): void {
  if (!hand.saving && !hand.deleting) show(hand.at + 1);
}

/** Takes the last answer back and shows its line again, with the text that was read. */
export async function undo(): Promise<void> {
  const last = hand.undo.at(-1);
  if (last === undefined) return;
  await save({ id: last.line.id }, () => {
    hand.undo = hand.undo.slice(0, -1);
    setLook((look) => takenBack(look, last.line, last.index, last.as));
    show(lines().findIndex((line) => line.id === last.line.id));
  });
}

/** Reads the sentences to copy. */
export async function practise(): Promise<void> {
  if (hand.deleting) return;
  const mine = (finds += 1);
  hand.finding = true;
  setProblem("practice", null);
  try {
    const found = await handPractice(SENTENCES);
    if (mine === finds) hand.sentences = found.sentences;
  } catch (error) {
    if (mine !== finds) return;
    setProblem("practice", failure(error));
    void read();
  } finally {
    if (mine === finds) hand.finding = false;
  }
}

/** Writes `text` in the own hand, each time in another way. */
export async function write(text: string): Promise<void> {
  if (text.trim() === "" || hand.writing || hand.deleting) return;
  const mine = (writes += 1);
  seed += 1;
  hand.writing = true;
  setProblem("write", null);
  try {
    const written = await handWrite(text, seed);
    if (mine === writes) hand.sample = { ...written, text };
  } catch (error) {
    if (mine !== writes) return;
    setProblem("write", failure(error));
    void read();
  } finally {
    if (mine === writes) hand.writing = false;
  }
}

/** Uses the model before again. */
export async function swap(): Promise<void> {
  if (hand.busy !== null || hand.deleting) return;
  const mine = epoch;
  const before = answers;
  hand.busy = "swap";
  await run(
    "swap",
    async () => {
      const state = await handSwap();
      if (mine !== epoch) return;
      takeEnd(state, before);
      newModel(null);
    },
    // The models can be swapped all the same.
    () => (hand.learned = null),
  );
  if (mine === epoch) hand.busy = null;
}

export async function exportModel(): Promise<void> {
  if (hand.busy !== null || hand.deleting) return;
  const mine = epoch;
  hand.busy = "export";
  hand.exported = null;
  await run("export", async () => {
    const path = await handExport();
    if (mine === epoch) hand.exported = path;
  });
  if (mine === epoch) hand.busy = null;
}

/** Deletes everything of the account. The question comes before it. */
export async function remove(): Promise<void> {
  if (hand.deleting) return;
  const mine = epoch;
  hand.asking = false;
  hand.deleting = true;
  await run("delete", async () => {
    const state = await handDelete();
    if (mine !== epoch) return;
    reset();
    take(state);
  });
  if (mine === epoch) hand.deleting = false;
}
