<script lang="ts">
  import { tick } from "svelte";
  import { HAND_TEXT } from "../hand";
  import { hand, leaveOut, right, skip, undo } from "../handState.svelte";
  import HandInk from "./HandInk.svelte";

  // The lines to look at, one at a time: the ink, the text that was read from it in a field,
  // and the answers. Return is Right. The field stays the same for the next line, so the focus
  // stays in it.
  const lines = $derived(hand.state?.look?.ask ?? []);
  const line = $derived(lines[hand.at]);
  const error = $derived(hand.problems.ask);

  let undoButton = $state<HTMLButtonElement>();
  let field = $state<HTMLInputElement>();

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    await right();
    await keepFocus();
  }

  async function leave() {
    await leaveOut();
    await keepFocus();
  }

  /** After the last line its controls are gone: the focus goes to Undo. */
  async function keepFocus() {
    await tick();
    if (line === undefined) undoButton?.focus();
  }

  async function back() {
    await undo();
    await tick();
    // Undo is off without an answer before, and a button that is off loses the focus.
    if (hand.undo.length === 0) field?.focus();
  }
</script>

<form class="ask" onsubmit={submit}>
  <p class="head">
    <span>{line ? `${line.note}, page ${line.page}` : HAND_TEXT.allSeen}</span>
    <span class="place" aria-live="polite">{line ? `${hand.at + 1} of ${lines.length}` : ""}</span>
  </p>
  {#if line}
    <HandInk strokes={line.strokes} label={HAND_TEXT.ink(line.text)} />
    <input
      type="text"
      aria-label="Text of the line"
      autocomplete="off"
      autocapitalize="off"
      autocorrect="off"
      spellcheck="false"
      disabled={hand.deleting}
      readonly={hand.saving}
      bind:this={field}
      bind:value={hand.draft}
    />
  {/if}
  <p class={["note", { bad: error }]}>{error ?? (line ? HAND_TEXT.ask : "")}</p>
  <div class="answers">
    <button
      type="button"
      class="button"
      disabled={hand.deleting || hand.undo.length === 0}
      aria-disabled={hand.saving || undefined}
      bind:this={undoButton}
      onclick={back}>Undo</button
    >
    {#if line}
      <span class="space"></span>
      <button
        type="button"
        class="button"
        disabled={hand.deleting || lines.length < 2}
        aria-disabled={hand.saving || undefined}
        onclick={skip}>Skip</button
      >
      <button type="button" class="button" disabled={hand.deleting} aria-disabled={hand.saving || undefined} onclick={leave}
        >Leave Out</button
      >
      <button
        type="submit"
        class="button strong"
        disabled={hand.deleting || hand.draft.trim() === ""}
        aria-disabled={hand.saving || undefined}>Right</button
      >
    {/if}
  </div>
</form>

<style>
  .ask {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 9px 10px 10px;
  }

  p {
    margin: 0;
    font-size: 11px;
    color: var(--secondary);
    overflow-wrap: anywhere;
    text-wrap: pretty;
  }

  .head {
    display: flex;
    justify-content: space-between;
    gap: 16px;
  }

  .place {
    flex: none;
    font-variant-numeric: tabular-nums;
  }

  .note.bad {
    color: var(--bad-text);
  }

  .note:empty {
    display: none;
  }

  .ask input[type="text"] {
    box-sizing: border-box;
    width: 100%;
    padding: 4px 8px;
  }

  /* Together with the buttons, which are marked while an answer is saved. */
  .ask input:read-only:enabled {
    color: var(--secondary);
    transition: color 0s 0.15s;
  }

  .answers {
    display: flex;
    gap: 8px;
  }

  .space {
    flex: 1;
  }
</style>
