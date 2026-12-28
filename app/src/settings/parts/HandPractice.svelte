<script lang="ts">
  import { tick } from "svelte";
  import { HAND_TEXT, unfinished } from "../hand";
  import { clearDrawing, hand, next, practise, sentence, undoStroke } from "../handState.svelte";
  import Row from "../kit/Row.svelte";
  import Segmented from "../kit/Segmented.svelte";
  import DrawArea from "./DrawArea.svelte";

  // Sentences with letters that are still rare: to copy on the Supernote, or to write here, one
  // at a time. They come from all notes, so they are only read when the person asks for them.
  let { rare }: { rare: string | null } = $props();

  // A drawing that is not saved yet is shown again.
  let way = $state<"supernote" | "pen">(hand.strokes.length > 0 ? "pen" : "supernote");
  const text = $derived(sentence());
  const problems = $derived(hand.problems);
  const blocked = $derived(hand.deleting || hand.savingLine);
  const empty = $derived(hand.strokes.length === 0);

  let area = $state<DrawArea>();

  /** Does `step`. Without strokes its button is off and would lose the focus. */
  async function keepFocus(step: () => unknown) {
    await step();
    await tick();
    if (empty) area?.focus();
  }
</script>

<Row
  title="Practice sentences"
  note={problems.practice ?? (hand.finding ? HAND_TEXT.finding : HAND_TEXT.rare(rare))}
  tone={problems.practice ? "bad" : "secondary"}
>
  {#if text === undefined}
    <button type="button" class="button" disabled={hand.deleting || hand.finding} onclick={practise}
      >Show Sentences</button
    >
  {/if}
</Row>
{#if hand.sentences}
  <div class="practice">
    <div>
      <Segmented
        label="Where you write"
        value={way}
        disabled={hand.deleting}
        options={[
          { value: "supernote", label: "On the Supernote" },
          { value: "pen", label: "Here with a pen" },
        ]}
        onchange={(value) => (way = value)}
      />
    </div>
    {#if way === "supernote"}
      <p>{HAND_TEXT.copy}</p>
      <ol>
        {#each hand.sentences as one (one)}<li>{one}</li>{/each}
      </ol>
    {:else}
      <p>{HAND_TEXT.draw}</p>
      <p class="sentence" aria-live="polite">{text ?? ""}</p>
      <DrawArea text={text ?? ""} strokes={hand.strokes} disabled={blocked || text === undefined} bind:this={area} />
      {#if problems.draw}
        <p class="bad">{problems.draw}</p>
      {:else if hand.drawn > 0}
        <p>{HAND_TEXT.drawn(hand.drawn)}</p>
      {/if}
      <div class="answers">
        <button type="button" class="button" disabled={blocked || empty} onclick={() => keepFocus(undoStroke)}
          >Undo</button
        >
        <button type="button" class="button" disabled={blocked || empty} onclick={() => keepFocus(clearDrawing)}
          >Clear</button
        >
        <span class="space"></span>
        <button
          type="button"
          class="button strong"
          disabled={blocked || text === undefined || unfinished(text, hand.strokes)}
          onclick={() => keepFocus(next)}>Next</button
        >
      </div>
    {/if}
  </div>
{/if}

<style>
  .practice {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 9px 10px 10px;
    border-top: 1px solid var(--separator);
  }

  p {
    margin: 0;
    font-size: 11px;
    color: var(--secondary);
    overflow-wrap: anywhere;
  }

  .bad {
    color: var(--bad-text);
  }

  ol {
    margin: 0;
    padding-left: 24px;
    line-height: 1.6;
    user-select: text;
    cursor: text;
  }

  ol li {
    list-style: decimal;
  }

  .sentence {
    min-height: 20px;
    font-size: 15px;
    color: var(--primary);
  }

  .answers {
    display: flex;
    gap: 8px;
  }

  .space {
    flex: 1;
  }
</style>
