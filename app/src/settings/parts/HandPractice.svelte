<script lang="ts">
  import { tick } from "svelte";
  import { HAND_TEXT } from "../hand";
  import { hand, practise } from "../handState.svelte";
  import Row from "../kit/Row.svelte";

  // Sentences with letters that are still rare, to copy on the Supernote. They come from all
  // notes, so they are only read when the person asks for them.
  let { rare }: { rare: string | null } = $props();

  const problem = $derived(hand.problems.practice);

  let hint = $state<HTMLParagraphElement>();

  /** Show Sentences goes away when they are there: the focus goes to the hint above them. */
  async function find() {
    if (hand.finding) return;
    await practise();
    await tick();
    if (document.activeElement === document.body) hint?.focus();
  }
</script>

<Row
  title="Practice sentences"
  note={problem ?? (hand.finding ? HAND_TEXT.finding : HAND_TEXT.rare(rare))}
  tone={problem ? "bad" : "secondary"}
>
  {#if hand.sentences === null}
    <button type="button" class="button" disabled={hand.deleting} aria-disabled={hand.finding || undefined} onclick={find}
      >Show Sentences</button
    >
  {/if}
</Row>
{#if hand.sentences}
  <div class="practice">
    <p tabindex="-1" bind:this={hint}>{HAND_TEXT.copy}</p>
    <ol>
      {#each hand.sentences as one (one)}<li>{one}</li>{/each}
    </ol>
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
    text-wrap: pretty;
  }

  /* It only holds the place for the keyboard and VoiceOver, it is no control. */
  p:focus {
    outline: none;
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
</style>
