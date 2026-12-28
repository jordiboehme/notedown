<script lang="ts">
  import { tick, untrack } from "svelte";
  import type { HandJob } from "../api";
  import { config } from "../config.svelte";
  import { handRows, HAND_TEXT } from "../hand";
  import { hand, openHand, remove, start, stop } from "../handState.svelte";
  import Banner from "../kit/Banner.svelte";
  import Form from "../kit/Form.svelte";
  import Row from "../kit/Row.svelte";
  import Section from "../kit/Section.svelte";
  import StatusDot from "../kit/StatusDot.svelte";
  import HandLines from "../parts/HandLines.svelte";
  import HandPractice from "../parts/HandPractice.svelte";
  import HandResult from "../parts/HandResult.svelte";

  // Settings > Handwriting: the base model, the lines of the notes, the lines to look at, the
  // practice, the learning and its result, each once the step before it is done.
  let { onAccount }: { onAccount: () => void } = $props();

  const account = $derived(config.current?.account ?? null);
  const place = $derived(config.current && JSON.stringify([config.current.dataDir, account]));

  // The handwriting belongs to the account: it is read when the page opens and when the
  // account changes.
  $effect(() => {
    if (place === null) return;
    const now = place;
    untrack(() => void openHand(now));
  });

  const rows = $derived(
    handRows({
      state: hand.state,
      unread: hand.unread ?? (hand.state === null ? config.problem : null),
      loggedIn: account !== null,
      learned: hand.learned,
      learnEnd: hand.learnEnd,
      deleting: hand.deleting,
    }),
  );
  const problems = $derived(hand.problems);
  /** The counts of a new look. After an answer HandLines says the place of the next line. */
  const counts = $derived(hand.undo.length === 0 ? rows.counts : null);
  /** What VoiceOver says when a step ends or fails. */
  const said = $derived.by(() => {
    if (hand.deleting) return HAND_TEXT.removing;
    const problem = Object.values(problems).at(-1);
    if (problem !== undefined) return problem;
    if (hand.learnEnd === "stopped") return HAND_TEXT.stopped;
    if (hand.unread !== null || hand.state?.problem) return rows.notice?.text ?? "";
    return rows.readable ?? counts ?? "";
  });

  /** The button of each step: the one that starts it, or Stop. */
  const steps: Partial<Record<HandJob, HTMLButtonElement | null>> = $state({});
  const job = $derived(hand.state?.running?.job);

  // The pressed button goes away when a step starts or ends: the focus goes to the button in its
  // place, or to the next step after the download.
  $effect.pre(() => {
    void job;
    untrack(() => {
      const held = document.activeElement;
      const step = (["pull", "look", "learn"] as const).find((one) => held !== null && steps[one] === held);
      if (step !== undefined) void tick().then(() => held?.isConnected || focusStep(step));
    });
  });

  function focusStep(first: HandJob) {
    const next = [steps[first], steps.look, steps.pull].find((button) => button && !button.disabled);
    next?.focus();
  }

  /** Its button goes away when the state is read. */
  async function retry(now: string) {
    await openHand(now);
    await tick();
    if (document.activeElement === document.body) focusStep("look");
  }

  let deleteButton = $state<HTMLButtonElement>();
  let cancelButton = $state<HTMLButtonElement>();

  async function ask() {
    hand.asking = true;
    await tick();
    cancelButton?.focus();
  }

  async function cancel() {
    hand.asking = false;
    await tick();
    deleteButton?.focus();
  }

  /** After the delete its button is gone: the focus goes to the first step. */
  async function removeAll() {
    await remove();
    await tick();
    if (document.activeElement !== document.body) return;
    if (deleteButton) deleteButton.focus();
    else focusStep("look");
  }
</script>

{#snippet progress(job: HandJob, label: string)}
  {const value = $derived(hand.state?.running?.job === job ? hand.state.running.value : 0)}
  <progress max="1" {value} aria-label={label}></progress>
  <span class="value percent">{Math.floor(value * 100)} %</span>
  <button
    type="button"
    class="button"
    disabled={hand.deleting}
    aria-disabled={hand.busy !== null || undefined}
    bind:this={steps[job]}
    onclick={stop}>Stop</button
  >
{/snippet}

<p class="said" aria-live="polite">{said}</p>
<Form>
  {#if rows.notice}
    <Section title="Handwriting">
      <Row title="Status" note={rows.notice.text} tone={rows.notice.tone}>
        {#if rows.notice.logIn}
          <button type="button" class="button" onclick={onAccount}>Open Account</button>
        {:else if rows.notice.retry && place !== null}
          <button type="button" class="button" onclick={() => retry(place)}>Retry</button>
        {/if}
      </Row>
    </Section>
  {/if}

  {#if rows.base}
    <!-- Look and Learn need it too: their error shows here when it is gone. -->
    {const failed = $derived(problems.pull ?? problems.look ?? problems.learn)}
    <Section title="Base model">
      <Row title="Model" note={HAND_TEXT.terms}><span class="value">{HAND_TEXT.size}</span></Row>
      <Row title="Status" note={failed} tone="bad">
        {#if rows.running?.job === "pull"}
          {@render progress("pull", "Download")}
        {:else}
          <StatusDot level="bad" text="Not downloaded" />
          <button
            type="button"
            class="button"
            disabled={!rows.canStart}
            bind:this={steps.pull}
            onclick={() => start("pull")}>Download</button
          >
        {/if}
      </Row>
    </Section>
  {/if}

  {#if rows.lines}
    {const failed = $derived(problems.look)}
    <Section title="Your lines" footer={rows.notUsed ?? undefined}>
      <!-- The counts of the last look stay beside the error. -->
      {const alone = $derived(rows.counts === null ? failed : undefined)}
      <Row title="Lines" note={alone ?? rows.counts ?? HAND_TEXT.look} tone={alone ? "bad" : "secondary"}>
        {#if rows.running?.job === "look"}
          {@render progress("look", "Look for lines")}
        {:else}
          <button
            type="button"
            class="button"
            disabled={!rows.canStart}
            bind:this={steps.look}
            onclick={() => start("look")}>Look for Lines</button
          >
        {/if}
      </Row>
      {#if failed && !alone}<Row title="Last look" note={failed} tone="bad" />{/if}
      {#if rows.missing}<Row title="More lines" note={rows.missing} />{/if}
    </Section>
  {/if}

  {#if rows.ask || (rows.lines && hand.undo.length > 0)}
    <Section title="Lines to look at"><HandLines /></Section>
  {/if}

  {#if rows.practice}
    <Section title="Practice"><HandPractice rare={hand.state?.look?.rare ?? null} /></Section>
  {/if}

  {#if rows.learn}
    <Section title="Learn">
      {#if rows.firstTime}<Banner message={HAND_TEXT.warning} />{/if}
      <Row
        title="Your handwriting"
        note={problems.learn ?? rows.learnNote}
        tone={problems.learn ? "bad" : "secondary"}
      >
        {#if rows.running?.job === "learn"}
          {@render progress("learn", "Learn your handwriting")}
        {:else}
          <button
            type="button"
            class="button strong"
            disabled={!rows.canLearn}
            bind:this={steps.learn}
            onclick={() => start("learn")}>Learn My Handwriting</button
          >
        {/if}
      </Row>
      {#if rows.kept}<Row title="Model" note={HAND_TEXT.kept} />{/if}
    </Section>
  {/if}

  {#if rows.result}
    <Section title="Result"><HandResult {rows} /></Section>
  {/if}

  {#if rows.remove}
    {const failed = $derived(problems.delete)}
    <Section>
      <Row
        title="Delete"
        note={failed ?? (hand.deleting ? HAND_TEXT.removing : HAND_TEXT.remove)}
        tone={failed ? "bad" : "secondary"}
      >
        <button
          type="button"
          class="button danger"
          disabled={hand.deleting || hand.asking}
          bind:this={deleteButton}
          onclick={ask}>Delete...</button
        >
      </Row>
      {#if hand.asking}
        <div
          class="confirm"
          role="alertdialog"
          tabindex="-1"
          aria-labelledby="delete-hand-question"
          onkeydown={(event) => event.key === "Escape" && void cancel()}
        >
          <p id="delete-hand-question">{HAND_TEXT.removeQuestion}</p>
          <div class="answers">
            <button type="button" class="button" bind:this={cancelButton} onclick={cancel}>Cancel</button>
            <button type="button" class="button strong" onclick={removeAll}>Delete</button>
          </div>
        </div>
      {/if}
    </Section>
  {/if}
</Form>

<style>
  /* A button that waits for its command keeps the focus, so it is not off, only marked. Not at
     once: most commands end sooner, and the buttons would flicker. */
  :global(.settings .button[aria-disabled="true"]) {
    opacity: 0.5;
    box-shadow: none;
    transition:
      opacity 0s 0.15s,
      box-shadow 0s 0.15s;
  }

  .percent {
    min-width: 40px;
    font-variant-numeric: tabular-nums;
  }

  /* Only for VoiceOver. */
  .said {
    position: absolute;
    width: 1px;
    height: 1px;
    margin: 0;
    overflow: hidden;
    clip-path: inset(50%);
  }

  .confirm {
    padding: 10px;
    border-top: 1px solid var(--separator);
  }

  .confirm p {
    margin: 0 0 8px;
  }

  .answers {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
</style>
