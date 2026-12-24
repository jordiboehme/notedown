<script lang="ts">
  import { untrack } from "svelte";
  import type { RecycleItem } from "../lib/library-types";
  import type { Restore } from "../lib/library.svelte";
  import SortHeads from "./SortHeads.svelte";
  import VirtualRows from "./VirtualRows.svelte";
  import { binNeedsNext, binView, type Bin, type RecycleRow } from "./recycle";
  import { loadsRest, nextSort, sortBin, type BinSort } from "./sort";
  import type { Range } from "./view";

  // The recycle bin: Empty in its toolbar (asked in the window first), and a row per item with
  // Restore. A restore into a taken place asks for another name in its row. The first page shows
  // at once; the next page is asked for when the rows near its end come into view. The rows are
  // sorted by a column once every page came; a sort that is not the order of the pages (newest
  // first) asks for every page.
  let {
    bin,
    rows,
    sort,
    onSort,
    restores,
    question,
    emptying,
    onMore,
    onRestore,
    onAnswer,
    onCancel,
    onDraft,
    onFocused,
    onAskEmpty,
    onDropEmpty,
    onEmpty,
  }: {
    bin: Bin;
    rows: RecycleRow[];
    sort: BinSort;
    onSort: (sort: BinSort) => void;
    restores: Record<string, Restore>;
    /** The question before Empty while it is asked; null when not. */
    question: string | null;
    /** An Empty runs. */
    emptying: boolean;
    onMore: () => void;
    onRestore: (item: RecycleItem) => void;
    onAnswer: (key: string, typed: string | null) => void;
    onCancel: (key: string) => void;
    onDraft: (key: string, draft: string) => void;
    onFocused: (key: string) => void;
    onAskEmpty: () => void;
    onDropEmpty: () => void;
    onEmpty: () => void;
  } = $props();

  const ROW = 28;
  const view = $derived(binView(bin));
  /** A head was clicked: the bin loads all its pages, so the sort covers every row. */
  let clicked = $state(false);
  const shown = $derived(bin.next === null ? sortBin(rows, sort) : rows);

  function seen(range: Range) {
    if (binNeedsNext(bin, range.end, rows.length)) onMore();
  }

  function sortBy(by: BinSort["by"]) {
    clicked = true;
    onSort(nextSort(sort, by));
  }

  // A page without rows shows no rows to come near: the next page is asked for at once. So is
  // every page while the sort is not the order of the pages.
  $effect(() => {
    if (!bin.loaded) return;
    const all = rows.length === 0 || loadsRest("bin", sort, clicked);
    if (all && binNeedsNext(bin, rows.length, rows.length)) untrack(onMore);
  });

  /**
   * The new name is typed in place, the name before the extension selected. Only on the first
   * ask: a row that scrolls back into view does not take the focus again.
   */
  function start(at: string) {
    return (field: HTMLInputElement) => {
      if (restores[at]?.focused) return;
      field.focus();
      const dot = field.value.lastIndexOf(".");
      field.setSelectionRange(0, dot > 0 ? dot : field.value.length);
      onFocused(at);
    };
  }

  function key(event: KeyboardEvent & { currentTarget: HTMLInputElement }, at: string) {
    if (event.key === "Enter") onAnswer(at, event.currentTarget.value);
    else if (event.key === "Escape") onAnswer(at, null);
    else return;
    event.preventDefault();
    event.stopPropagation();
  }

</script>

<h1 class="title">Recycle bin</h1>

<div class="actions" role="toolbar" aria-label="Recycle bin actions">
  {#if question !== null}
    <span class="question" role="alert">{question}</span>
    <button type="button" class="button danger" onclick={onEmpty}>Empty</button>
    <button type="button" class="button" onclick={onDropEmpty}>Cancel</button>
  {:else}
    <button type="button" class="button" disabled={!view.canEmpty || emptying} onclick={onAskEmpty}>Empty Recycle Bin</button>
  {/if}
</div>

<div class="heads" role="group" aria-label="Sort">
  <SortHeads
    columns={[
      { by: "name", title: "Name" },
      { by: "folder", title: "Was in" },
      { by: "deleted", title: "Deleted" },
      { by: "size", title: "Size", end: true },
    ]}
    {sort}
    onSort={sortBy}
  />
  <span></span>
</div>

<div class="body">
  {#if bin.error}
    <p class="note problem" role="status">{bin.error}</p>
  {/if}

  {#if view.loading || (rows.length === 0 && bin.next !== null && !bin.error)}
    <p class="note">Loading...</p>
  {:else if view.empty}
    <p class="note">The recycle bin is empty.</p>
  {:else if rows.length > 0}
    <VirtualRows items={shown} rowHeight={ROW} key={(row: RecycleRow) => row.key} label="Deleted files and folders" onRange={seen}>
      {#snippet row(row: RecycleRow)}
        {const restore = $derived(restores[row.key])}
        <div class={["row", { asking: restore?.state === "asking" }]}>
          <span class="name">
            <svg class="icon" viewBox="0 0 16 16" aria-hidden="true">
              {#if row.kind === "folder"}
                <path class="folder" d="M1.5 4.5v8.5h13V5.5H7.5L6 3.5H2z" />
              {:else}
                <path class="file" d="M3.5 1.5h6l3 3v10h-9z M9.5 1.5v3h3" />
              {/if}
            </svg>
            {#if restore?.state === "asking"}
              <input
                class="field"
                type="text"
                value={restore.draft}
                aria-label="Restore as"
                spellcheck="false"
                autocomplete="off"
                {@attach start(row.key)}
                oninput={(event) => onDraft(row.key, event.currentTarget.value)}
                onkeydown={(event) => key(event, row.key)}
              />
            {:else}
              <span class="text">{row.name}</span>
            {/if}
          </span>
          {#if restore?.state === "asking"}
            <span class="clash" role="status">{restore.text ?? ""}</span>
            <span class="buttons">
              <button type="button" class="button" onclick={() => onAnswer(row.key, restore.draft)}>Restore</button>
              <button type="button" class="button" onclick={() => onCancel(row.key)}>Cancel</button>
            </span>
          {:else}
            <span class="dim text">{row.folder}</span>
            <span class="dim text">{row.deleted}</span>
            <span class="dim size">{row.size}</span>
            <span class="buttons">
              <button type="button" class="button" disabled={restore !== undefined} onclick={() => onRestore(row.item)}>
                {restore ? "Restoring..." : "Restore"}
              </button>
            </span>
          {/if}
        </div>
      {/snippet}
    </VirtualRows>
    {#if bin.busy && bin.next}
      <p class="note more">Loading more...</p>
    {/if}
  {/if}
</div>

<style>
  .title {
    margin: 0;
    padding: 8px 14px;
    font-size: 13px;
    font-weight: 600;
    border-bottom: 1px solid var(--separator);
  }

  .actions {
    flex: none;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 5px 14px;
    border-bottom: 1px solid var(--separator);
  }

  .question {
    margin-right: 4px;
  }

  .button:disabled {
    color: var(--tertiary);
  }

  .danger {
    color: var(--bad);
  }

  .body {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-height: 0;
  }

  .heads,
  .row {
    display: grid;
    grid-template-columns: minmax(0, 1.4fr) minmax(0, 1fr) 110px 80px 130px;
    align-items: center;
    gap: 8px;
    padding: 0 14px;
  }

  .heads {
    flex: none;
    border-bottom: 1px solid var(--separator);
  }

  .row {
    height: 100%;
    box-sizing: border-box;
    border-bottom: 1px solid var(--separator);
  }

  /* Paper and ink, as the selection of the other lists. */
  .row.asking {
    background: color-mix(in srgb, var(--brand), transparent 86%);
  }

  .name {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }

  .text {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .dim {
    color: var(--secondary);
  }

  .size {
    text-align: right;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }

  .clash {
    grid-column: span 3;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--secondary);
  }

  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: 4px;
  }

  .icon {
    flex: none;
    width: 16px;
    height: 16px;
    fill: none;
    stroke: var(--secondary);
    stroke-width: 1;
  }

  .icon .folder {
    fill: color-mix(in srgb, var(--brand), transparent 85%);
    stroke: var(--brand);
  }

  .field {
    flex: 1;
    min-width: 0;
    font: inherit;
    color: var(--primary);
    padding: 0 3px;
    border: 1px solid var(--accent);
    border-radius: 3px;
    background: var(--box);
    user-select: text;
    outline: none;
  }

  .note {
    margin: 0;
    padding: 10px 14px;
    color: var(--secondary);
  }

  .note.problem {
    color: var(--bad);
  }

  .note.more {
    flex: none;
    padding: 4px 14px;
    font-size: 11px;
  }
</style>
