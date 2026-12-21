<script lang="ts">
  import VideoEvidence from "./VideoEvidence.svelte";
  import type { Board } from "./Matches.svelte";
  import { request } from "./request";
  let { board }: { board: Board | null } = $props();
  type Entry = {
    video_ref: string;
    untrusted_title?: string | null;
    published_at?: string | null;
    duration?: string | null;
  };
  let catalog = $state<Entry[]>([]),
    cursor = $state<string | null>(null),
    selected = $state(""),
    busy = $state(false),
    error = $state("");
  async function load(next: string | null) {
    busy = true;
    error = "";
    try {
      const result = await request(
        "/api/youtube/history?section=catalog&limit=20" +
          (next ? "&cursor=" + encodeURIComponent(next) : ""),
      );
      if (result.state !== "available") throw Error();
      catalog = next ? [...catalog, ...result.rows] : result.rows;
      cursor = result.next_cursor;
      if (!next) selected = "";
      if (!catalog.length) error = "Brak filmów w dostępnym katalogu.";
    } catch {
      catalog = [];
      cursor = null;
      selected = "";
      error = "Historia niedostępna lub zmieniona. Wczytaj ponownie.";
    } finally {
      busy = false;
    }
  }
  const pair = $derived(board?.confirmed.find((p) => p.video_ref === selected));
  const post = $derived(
    pair && board?.posts.find((p) => p.reference === pair?.post_ref),
  );
</script>

<h3>Filmy z całej historii</h3>
<button disabled={busy} onclick={() => load(null)}
  >{catalog.length ? "Odśwież katalog" : "Wczytaj katalog"}</button
>
{#if error}<p role="alert">{error}</p>{/if}
{#if catalog.length}
  <label
    >Film YouTube
    <select bind:value={selected}>
      <option value="">Wybierz film ({catalog.length})</option>
      {#each catalog as v}
        <option value={v.video_ref}
          >{v.published_at?.slice(0, 10) ?? "Brak daty"} · {v.untrusted_title ??
            "Brak tytułu"} · {v.duration ?? "—"} · {v.video_ref.slice(
            0,
            7,
          )}</option
        >
      {/each}
    </select>
  </label>
  {#if cursor}<button disabled={busy} onclick={() => load(cursor)}
      >Wczytaj kolejne filmy</button
    >{/if}
  {#if selected}
    {#if post}<p>
        Potwierdzona publikacja na Instagramie · {post.untrusted_title ??
          "Brak tytułu"} · {post.published_at?.slice(0, 10) ?? "Brak daty"}
      </p>{/if}
    {#key selected}<VideoEvidence reference={selected} />{/key}
  {/if}
{/if}

<style>
  select {
    display: block;
    width: 100%;
    margin: 8px 0;
    padding: 10px;
    font: inherit;
    color: inherit;
    background: #fffefa;
    border: 1px solid var(--line);
    border-radius: 8px;
  }
  label {
    display: block;
    margin-top: 12px;
  }
</style>
