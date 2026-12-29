import { describe, expect, it, vi } from "vitest";
import { render } from "svelte/server";
import NotesList from "../library/NotesList.svelte";
import type { NoteSummary } from "../lib/library-types";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(() => Promise.resolve(null)) }));

const note: NoteSummary = {
  key: "A",
  path: "NOTE/Note/a.note",
  title: "a",
  pages: 1,
  pagesWithText: 1,
  changedMs: 0,
};

function html(notes: NoteSummary[] | null, onMarkAllSeen?: () => void, error: string | null = null) {
  return render(NotesList, {
    props: {
      title: "New notes",
      notes,
      empty: "No new notes.",
      sort: { by: "date", ascending: false },
      onSort: () => {},
      onOpen: () => {},
      onMarkAllSeen,
      error,
      onRetry: () => {},
    },
  }).body;
}

const button = (body: string) => body.match(/<button[^>]*class="mark[ "][^>]*>/)?.[0];

describe("a list that could not be read", () => {
  it("shows why and Try Again in place of Loading", () => {
    const body = html(null, undefined, "The notes could not be read.");
    expect(body).toContain("The notes could not be read.");
    expect(body).toContain("Try Again");
    expect(body).not.toContain("Loading...");
  });

  it("keeps the rows that were read before", () => {
    const body = html([note], undefined, "The notes could not be read.");
    // The rows need a page to be drawn; what stands in their place is not there.
    expect(body).not.toContain("could not be read");
    expect(body).not.toContain("Try Again");
    expect(body).not.toContain("Loading...");
  });

  it("loads without an error", () => {
    expect(html(null)).toContain("Loading...");
    expect(html(null)).not.toContain("Try Again");
  });
});

describe("the Mark All as Seen button", () => {
  it("is there only when the list is given the handler", () => {
    expect(button(html([note], () => {}))).toBeDefined();
    expect(html([note], () => {})).toContain("Mark All as Seen");
    expect(button(html([note]))).toBeUndefined();
    expect(html([note])).not.toContain("Mark All as Seen");
  });

  it("is disabled while there are no new notes or the list is loading", () => {
    expect(button(html([note], () => {}))).not.toContain("disabled");
    expect(button(html([], () => {}))).toContain("disabled");
    expect(button(html(null, () => {}))).toContain("disabled");
  });
});
