import { beforeEach, describe, expect, it, vi } from "vitest";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const { NoteLists } = await import("../library/notes.svelte");

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));
const ERROR = "The notes could not be read.";

describe("the lists New and All notes", () => {
  beforeEach(() => {
    invoke.mockReset();
    vi.spyOn(console, "error").mockImplementation(() => {});
  });

  it("say in plain words that they could not be read", async () => {
    const why = new Error("task 12 panicked with message \"a text\"");
    invoke.mockRejectedValue(why);
    const lists = new NoteLists();
    lists.load();
    await flush();
    expect(lists.errors).toEqual({ newNotes: ERROR, allNotes: ERROR });
    expect(lists.newNotes).toBeNull();
    expect(console.error).toHaveBeenCalledWith("notedown: notes_new failed", why);
  });

  it("Try Again loads both lists again, without the error meanwhile", async () => {
    invoke.mockRejectedValue("no");
    const lists = new NoteLists();
    lists.load();
    await flush();
    invoke.mockReset();
    invoke.mockResolvedValue([]);
    lists.retry();
    expect(lists.errors).toEqual({ newNotes: null, allNotes: null });
    expect(lists.newNotes).toBeNull();
    expect(invoke.mock.calls).toEqual([["notes_new"], ["notes_all"]]);
    await flush();
    expect(lists.newNotes).toEqual([]);
    expect(lists.allNotes).toEqual([]);
  });

  it("keep what they have when a later read fails", async () => {
    invoke.mockResolvedValue([]);
    const lists = new NoteLists();
    lists.load();
    await flush();
    invoke.mockRejectedValue("no");
    lists.load();
    await flush();
    expect(lists.newNotes).toEqual([]);
    expect(lists.errors.newNotes).toBe(ERROR);
  });
});
