<script lang="ts">
  import type { Stroke } from "../api";
  import { svgPath } from "../hand";

  // Handwriting as ink on paper, in light and dark mode. The pen has the same width at every
  // size. `label` says it to VoiceOver.
  let { strokes, label }: { strokes: Stroke[]; label: string } = $props();

  const ink = $derived(svgPath(strokes));
</script>

<svg role="img" aria-label={label} viewBox={ink.viewBox} preserveAspectRatio="xMinYMid meet">
  <path d={ink.d} />
</svg>

<style>
  svg {
    display: block;
    box-sizing: border-box;
    width: 100%;
    height: 72px;
    padding: 8px 10px;
    border: 1px solid var(--box-rim);
    border-radius: 6px;
    background: var(--color-paper);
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
