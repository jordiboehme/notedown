import { invoke } from "@tauri-apps/api/core";
import type { NoteSummary } from "../lib/library-types";

/** Shown in place of a list. The reason goes to the log only: it can be the message of a panic. */
const NOT_READ = "The notes could not be read.";

/** The lists New and All notes. A list that was read stays when a later read fails. */
export class NoteLists {
  newNotes = $state<NoteSummary[] | null>(null);
  allNotes = $state<NoteSummary[] | null>(null);
  /** For each list whose last load failed, the line for the user. */
  errors = $state<{ newNotes: string | null; allNotes: string | null }>({ newNotes: null, allNotes: null });

  load() {
    this.read("notes_new", "newNotes");
    this.read("notes_all", "allNotes");
  }

  /** Try Again in New or All notes: "Loading..." shows until the answer is there. */
  retry() {
    this.errors = { newNotes: null, allNotes: null };
    this.load();
  }

  private read(command: string, list: "newNotes" | "allNotes") {
    invoke<NoteSummary[]>(command).then(
      (notes) => {
        this[list] = notes;
        this.errors[list] = null;
      },
      (error) => {
        console.error(`notedown: ${command} failed`, error);
        this.errors[list] = NOT_READ;
      },
    );
  }
}
