<script lang="ts">
  import { FLATCRAFT, openLink } from "../api";
  import { type HandRows, HAND_TEXT } from "../hand";
  import { exportModel, hand, swap, write } from "../handState.svelte";
  import Row from "../kit/Row.svelte";
  import HandInk from "./HandInk.svelte";

  // What the model can do: a line in the own hand, a field for another one, how the last
  // learning went, the export, FlatCraft that writes with it and the way back to the model before.
  let { rows }: { rows: HandRows } = $props();

  let text = $state("");
  const problems = $derived(hand.problems);

  function submit(event: SubmitEvent) {
    event.preventDefault();
    // Without a text of its own the sample is written again.
    void write(text.trim() || (hand.sample?.text ?? HAND_TEXT.firstSample));
  }

  function openFlatCraft() {
    openLink(FLATCRAFT).catch((error: unknown) => console.error("notedown: the link did not open", error));
  }
</script>

{#if hand.sample}
  <div class="sample">
    <HandInk strokes={hand.sample.strokes} label={HAND_TEXT.sampleInk(hand.sample.text)} letter={20} />
    {#if hand.sample.hardToRead}<p>{HAND_TEXT.hardToRead}</p>{/if}
  </div>
{/if}
<form class="row-form" onsubmit={submit}>
  <Row
    title="Try a line"
    note={problems.write ?? (hand.writing ? HAND_TEXT.writing : HAND_TEXT.try)}
    tone={problems.write ? "bad" : "secondary"}
  >
    <input
      type="text"
      aria-label="Text to write in your handwriting"
      placeholder={HAND_TEXT.tryField}
      maxlength="200"
      autocomplete="off"
      autocorrect="off"
      spellcheck="false"
      disabled={hand.deleting}
      bind:value={text}
    />
    <button type="submit" class="button" disabled={hand.deleting} aria-disabled={hand.writing || undefined}>Write</button>
  </Row>
</form>
{#if rows.readable}<Row title="Model in use" note={rows.readable} />{/if}
<Row
  title="Export"
  note={problems.export ?? (hand.exported ? HAND_TEXT.exported(hand.exported) : HAND_TEXT.export)}
  tone={problems.export ? "bad" : hand.exported ? "good" : "secondary"}
>
  <button
    type="button"
    class="button"
    disabled={hand.deleting}
    aria-disabled={hand.busy !== null || undefined}
    onclick={exportModel}>Export...</button
  >
</Row>
<Row title="Write with a plotter" note={HAND_TEXT.flatcraft}>
  <button type="button" class="button" disabled={hand.deleting} onclick={openFlatCraft}>Get FlatCraft</button>
</Row>
{#if rows.before}
  <Row title="Model before" note={problems.swap ?? HAND_TEXT.swap} tone={problems.swap ? "bad" : "secondary"}>
    <button
      type="button"
      class="button"
      disabled={!rows.canSwap}
      aria-disabled={hand.busy !== null || undefined}
      onclick={swap}>Use the One Before</button
    >
  </Row>
{/if}

<style>
  .sample {
    padding: 10px;
    border-bottom: 1px solid var(--separator);
  }

  .sample p {
    margin: 6px 0 0;
    font-size: 11px;
    color: var(--secondary);
  }

  .row-form {
    display: contents;
  }

  /* Gives way to the button in a narrow window. */
  .row-form input[type="text"] {
    flex: 0 1 240px;
    min-width: 0;
  }

  /* The rows after a form do not follow a row, so this is their separator. */
  .row-form + :global(.row) {
    border-top: 1px solid var(--separator);
  }
</style>
