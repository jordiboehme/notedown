<script lang="ts">
  import type { Stroke } from "../api";
  import { svgPath } from "../hand";

  // Handwriting as ink on paper, in light and dark mode. The pen has the same width at every
  // size. `label` says it to VoiceOver. `letter` is the smallest size of 1.0 of the strokes in
  // CSS pixels: ink that does not fit then scrolls to the side. Without it all of it is shown.
  let { strokes, label, letter = 0 }: { strokes: Stroke[]; label: string; letter?: number } = $props();

  /** Between the ink and the edge of the paper. */
  const EDGE = 10;

  const ink = $derived(svgPath(strokes));
  const width = $derived(Math.ceil(Number(ink.viewBox.split(" ")[2]) * letter) + 2 * EDGE);

  let paper = $state<HTMLDivElement>();
  let room = $state(0);
  const scrolls = $derived(letter > 0 && room > 0 && width > room);

  // New ink is read from its start.
  $effect(() => {
    void strokes;
    paper?.scrollTo({ left: 0 });
  });
</script>

<!-- The arrow keys scroll it, so it takes the focus then. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<div
  class={["paper", { scrolls }]}
  role={scrolls ? "group" : undefined}
  aria-label={scrolls ? "Handwriting" : undefined}
  tabindex={scrolls ? 0 : undefined}
  bind:this={paper}
  bind:clientWidth={room}
>
  <svg
    role="img"
    aria-label={label}
    viewBox={ink.viewBox}
    preserveAspectRatio="xMinYMid meet"
    style:min-width={letter > 0 ? `${width}px` : undefined}
    style:padding="8px {EDGE}px"
  >
    <path d={ink.d} />
  </svg>
</div>

<style>
  .paper {
    box-sizing: border-box;
    border: 1px solid var(--box-rim);
    border-radius: 6px;
    background: var(--color-paper);
    overflow-x: auto;
    overflow-y: hidden;
  }

  /* The ink, the border and the bar: the bar never lies on the ink. */
  .paper.scrolls {
    height: 86px;
  }

  .paper:focus-visible {
    outline: 3px solid color-mix(in srgb, var(--accent), transparent 50%);
  }

  /* As in the drawing area: without the bar nothing says that there is more. */
  .paper::-webkit-scrollbar {
    height: 14px;
  }

  .paper::-webkit-scrollbar-thumb {
    border: 3px solid transparent;
    border-radius: 7px;
    background: color-mix(in srgb, var(--color-ink), transparent 55%) content-box;
  }

  svg {
    display: block;
    box-sizing: border-box;
    width: 100%;
    height: 70px;
  }

  path {
    fill: none;
    stroke: var(--color-ink);
    stroke-width: 1.75px;
    stroke-linecap: round;
    stroke-linejoin: round;
    vector-effect: non-scaling-stroke;
  }
</style>
