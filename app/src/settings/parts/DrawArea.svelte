<script lang="ts">
  import type { Stroke } from "../api";
  import { createPen, HAND_TEXT, svgPath } from "../hand";
  import { penDown, penMove, penUp } from "../handState.svelte";

  // Where a sentence is written with a pen or the trackpad: one line of paper that is as wide as
  // the sentence needs. It never gets smaller, it scrolls to the side: so all lines have the
  // same scale, at every size of the window.
  let { text, strokes, disabled }: { text: string; strokes: Stroke[]; disabled: boolean } = $props();

  /** Room for one letter, in CSS pixels, also in a large hand. */
  const LETTER = 40;

  let area = $state<HTMLDivElement>();
  let paper = $state<SVGSVGElement>();
  const pen = createPen({ down: penDown, move: penMove, up: penUp });

  // A new line starts at the left.
  $effect(() => {
    if (strokes.length === 0) area?.scrollTo({ left: 0 });
  });
  // Without the area no event ends the stroke.
  $effect(() => penUp);

  export function focus() {
    area?.focus({ preventScroll: true });
  }

  const corner = () => paper!.getBoundingClientRect();

  function down(event: PointerEvent) {
    // The pen can leave the area in the middle of a letter.
    if (disabled || !pen.down(event, corner())) return;
    try {
      paper!.setPointerCapture(event.pointerId);
    } catch {
      // The pointer is gone already, and its release never comes here.
      pen.end(event);
    }
  }

  function move(event: PointerEvent) {
    // Else the next click on a button would still go to the paper.
    if (!pen.move(event, corner()) && paper!.hasPointerCapture(event.pointerId)) {
      paper!.releasePointerCapture(event.pointerId);
    }
  }
</script>

<!-- The arrow keys scroll it, so it takes the focus. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<div class="area" role="group" aria-label={HAND_TEXT.area} tabindex="0" bind:this={area}>
  <svg
    role="img"
    aria-label={HAND_TEXT.strokes(strokes.length)}
    class={{ disabled }}
    style:width={`${[...text].length * LETTER}px`}
    bind:this={paper}
    onpointerdown={down}
    onpointermove={move}
    onpointerup={pen.end}
    onpointercancel={pen.end}
    onlostpointercapture={pen.end}
    oncontextmenu={(event) => event.preventDefault()}
  >
    <line x1="0" y1="110" x2="100%" y2="110" />
    {#each strokes as stroke, i (i)}<path d={svgPath([stroke]).d} />{/each}
  </svg>
</div>

<style>
  /* The paper, 14px for the bar and the border: the bar never lies on the paper, and the page
     does not jump when it comes. */
  .area {
    box-sizing: border-box;
    height: 176px;
    border: 1px solid var(--box-rim);
    border-radius: 6px;
    background: var(--color-paper);
    overflow-x: auto;
    overflow-y: hidden;
  }

  .area:focus-visible {
    outline: 3px solid color-mix(in srgb, var(--accent), transparent 50%);
  }

  /* Always there: a pen can only scroll with the bar. */
  .area::-webkit-scrollbar {
    height: 14px;
  }

  .area::-webkit-scrollbar-thumb {
    border: 3px solid transparent;
    border-radius: 7px;
    background: color-mix(in srgb, var(--color-ink), transparent 55%) content-box;
  }

  svg {
    display: block;
    min-width: 100%;
    height: 160px;
    cursor: crosshair;
    touch-action: none;
  }

  svg.disabled {
    cursor: default;
  }

  line {
    stroke: var(--color-ink);
    stroke-opacity: 0.3;
  }

  path {
    fill: none;
    stroke: var(--color-ink);
    stroke-width: 2px;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
</style>
