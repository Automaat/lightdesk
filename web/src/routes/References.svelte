<script lang="ts">
  import { onMount } from "svelte";
  import { format } from "./experiments";
  const names = { photo: "Zdjęcie", speech: "Wypowiedź", scene: "Scena" };
  type Opening = keyof typeof names;
  type Metric = { n: number; median: number | null };
  type Summary = {
    posts: number;
    saves: Metric;
    shares: Metric;
    retention: Metric;
  };
  type Journal = {
    available: boolean;
    asOf: string;
    revision: string;
    references: {
      id: string;
      title: string;
      hook: string;
      opening: Opening;
      seconds: number[];
      results: Summary;
    }[];
    trends: { opening: Opening; current: Summary; previous: Summary }[];
  };
  let trips = $state<string[]>([]),
    trip = $state(""),
    data = $state<Journal>(),
    busy = $state(false),
    error = $state(""),
    limit = $state(8);
  onMount(() => {
    void fetch("/api/archive")
      .then(async (r) => {
        if (!r.ok) throw Error();
        trips = (await r.json()).trips;
        trip = trips[0] ?? "";
      })
      .catch(() => (error = "Nie udało się odczytać wyjazdów."));
  });
  async function load() {
    busy = true;
    data = undefined;
    error = "";
    limit = 8;
    try {
      const r = await fetch("/api/archive/" + trip + "/references", {
        method: "POST",
        headers: { "X-Lightdesk": "1" },
        body: "IMPORT",
      });
      if (!r.ok) throw Error(await r.text());
      data = await r.json();
    } catch (e) {
      error = e instanceof Error ? e.message : "Błąd połączenia.";
    } finally {
      busy = false;
    }
  }
  const stat = (m: Metric, unit = "") =>
    m.n ? format(m.median) + unit + " (n=" + m.n + ")" : "—";
</script>

{#snippet results(s: Summary)}
  <span
    >Retencja {stat(s.retention, "%")} · zapisy {stat(s.saves)} · udostępnienia {stat(
      s.shares,
    )}</span
  >
{/snippet}
<details class="journal">
  <summary>Inspiracje z Cinebase</summary>
  <p>
    Wczytaj własny dziennik wyjazdu na czas przeglądania. Dane z Cinebase są
    oddzielone od testów na Instagramie i nie wpływają na plan.
  </p>
  {#if trips.length}
    <div class="line">
      <select
        aria-label="Wyjazd"
        disabled={busy}
        bind:value={trip}
        onchange={() => {
          data = undefined;
          error = "";
        }}
        >{#each trips as id}<option value={id}>Wyjazd #{id}</option
          >{/each}</select
      >
      <button disabled={busy} onclick={load}>Wczytaj dziennik</button>
    </div>
  {:else if !error}<p>Połącz wyjazd w archiwum.</p>{/if}
  {#if busy}<p role="status">Odczytuję dziennik…</p>{/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if data}
    {#if !data.available}<p class="banner">
        Ten katalog nie zawiera dziennika publikacji. Otwórz wyjazd w Cinebase
        Studio z obsługą inspiracji.
      </p>
    {:else if !data.references.length}<p>Brak inspiracji w tym wyjeździe.</p>
    {:else}
      <p class="foot">
        Dziennik #{data.revision} · {data.asOf} UTC. Mediany obejmują opublikowane
        wpisy. Liczby zapisów i udostępnień nie uwzględniają zasięgu. Brak pomiaru
        oznaczamy kreską.
      </p>
      {#each data.trends as t}
        <div class="entry">
          <strong>{names[t.opening]} na początku</strong>
          <p>Ostatnie 30 dni · {@render results(t.current)}</p>
          <p>Poprzednie 30 dni · {@render results(t.previous)}</p>
        </div>
      {/each}
      {#each data.references.slice(0, limit) as r}
        <details class="entry">
          <summary>{r.title} · {names[r.opening]} · {r.seconds[0]} s</summary>
          <p>{r.hook}</p>
          <p>Kolejne ujęcia (s) · {r.seconds.join(" → ")}</p>
          <p>
            Wszystkie publikacje ({r.results.posts}) · {@render results(
              r.results,
            )}
          </p>
        </details>
      {/each}
      {#if limit < data.references.length}<button onclick={() => (limit += 8)}
          >Pokaż więcej inspiracji</button
        >{/if}
    {/if}
  {/if}
</details>

<style>
  .journal {
    margin: 18px 0;
    border-radius: 14px;
    background: #fffefa;
    padding: 8px 16px 14px;
    border: 1px solid var(--line);
  }
  .line {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
    margin: 12px 0;
  }
  select {
    max-width: 100%;
    padding: 10px;
    font: inherit;
    font-size: 16px;
    background: white;
    border-radius: 8px;
    border: 1px solid var(--line);
    color: inherit;
  }
  summary {
    font-weight: 550;
    min-height: 44px;
    padding: 12px 0;
    cursor: pointer;
  }
  .entry {
    border-top: 1px solid var(--line);
    margin-top: 12px;
    padding-top: 10px;
  }
  p {
    margin: 6px 0;
  }
</style>
