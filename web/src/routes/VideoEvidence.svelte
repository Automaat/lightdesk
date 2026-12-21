<script lang="ts">
  import { request } from "./request";
  import { onMount } from "svelte";
  let { reference }: { reference: string } = $props();
  type Row = {
    state: string;
    requested_start?: string | null;
    requested_end?: string | null;
    fetched_at?: string | null;
    untrusted_title?: string | null;
    published_at?: string | null;
    duration?: string | null;
    views?: number | null;
    engagedViews?: number | null;
    averageViewDuration?: number | null;
    averageViewPercentage?: number | null;
    likes?: number | null;
    shares?: number | null;
    comments?: number | null;
    elapsedVideoTimeRatio?: number | null;
    audienceWatchRatio?: number | null;
  };
  const labels: Record<string, string> = {
    pending: "Oczekuje na pobranie",
    missing: "Brak pomiaru",
    failed: "Błąd odświeżenia",
    available: "Dostępne",
  };
  async function rows(section: string): Promise<Row[]> {
    const params = new URLSearchParams({
      section,
      video_ref: reference,
      limit: "20",
    });
    const values: Row[] = [];
    for (;;) {
      const page = await request("/api/youtube/history?" + params);
      if (page.state !== "available") throw Error();
      values.push(...page.rows);
      if (!page.next_cursor) return values;
      params.set("cursor", page.next_cursor);
    }
  }
  let result = $state<Promise<Row[][]>>();
  function load() {
    result = Promise.all([rows("catalog"), rows("videos"), rows("retention")]);
  }
  onMount(load);
  const number = (v?: number | null) =>
    v == null
      ? "—"
      : v.toLocaleString("pl-PL", { maximumSignificantDigits: 15 });
</script>

{#snippet period(row: Row | undefined)}
  <small
    >{row ? labels[row.state] : "Brak dostępnych danych"} · żądany okres (czas pacyficzny)
    {row?.requested_start ?? "—"} – {row?.requested_end ?? "—"} · pobrano {row?.fetched_at
      ? new Date(row.fetched_at).toLocaleString("pl-PL")
      : "—"}</small
  >
{/snippet}
{#if result}
  {#await result}
    <p role="status">Odczytuję dane YouTube…</p>
  {:then [catalog, stats, curve]}
    {@const video = catalog[0]}
    {@const m = stats[0]}
    <h3>
      YouTube · {video?.untrusted_title ?? "Brak tytułu"} · {reference.slice(
        0,
        7,
      )}
    </h3>
    <p>
      Publikacja · {video?.published_at?.slice(0, 10) ?? "—"} · Długość (ISO 8601)
      · {video?.duration ?? "—"} · Katalog · {video
        ? labels[video.state]
        : "Brak danych"}
      {video?.fetched_at
        ? new Date(video.fetched_at).toLocaleString("pl-PL")
        : ""}
    </p>
    {@render period(m)}
    <dl>
      <dt>Wyświetlenia</dt>
      <dd>{number(m?.views)}</dd>
      <dt>Zaangażowane wyświetlenia</dt>
      <dd>{number(m?.engagedViews)}</dd>
      <dt>Średni czas oglądania (s)</dt>
      <dd>{number(m?.averageViewDuration)}</dd>
      <dt>Średnia obejrzana część (%)</dt>
      <dd>{number(m?.averageViewPercentage)}</dd>
      <dt>Polubienia</dt>
      <dd>{number(m?.likes)}</dd>
      <dt>Komentarze</dt>
      <dd>{number(m?.comments)}</dd>
      <dt>Udostępnienia</dt>
      <dd>{number(m?.shares)}</dd>
    </dl>
    <p>
      Wyświetlenia Shorts obejmują rozpoczęcia i powtórki. Zaangażowane
      wyświetlenia pomijają szybkie przewinięcia. YouTube może pominąć część
      dni. Kreska oznacza brak danych, zero jest pomiarem. Wyniki platform
      pozostają osobne.
    </p>
    <h4>Krzywa utrzymania uwagi</h4>
    {@render period(curve[0])}
    {#if curve[0]?.elapsedVideoTimeRatio != null}
      <p>
        Pozycja to część długości filmu od 0 do 1. Wskaźnik oglądania fragmentu
        może przekroczyć 1 przy powtórkach.
      </p>
      <div class="points">
        <table>
          <thead><tr><th>Pozycja</th><th>Wskaźnik oglądania</th></tr></thead>
          <tbody
            >{#each curve as point}<tr
                ><td>{number(point.elapsedVideoTimeRatio)}</td><td
                  >{number(point.audienceWatchRatio)}</td
                ></tr
              >{/each}</tbody
          >
        </table>
      </div>
    {/if}
  {:catch}
    <p role="alert">
      Dane niedostępne lub zmienione. <button onclick={load}
        >Spróbuj ponownie</button
      >
    </p>
  {/await}
{/if}

<style>
  dl {
    display: grid;
    grid-template-columns: 1fr auto;
    gap: 6px;
    max-width: 32rem;
  }
  dd {
    font-variant-numeric: tabular-nums;
    font-weight: 600;
  }
  .points {
    overflow: auto;
    max-height: 16rem;
  }
  table {
    width: 100%;
    font-variant-numeric: tabular-nums;
  }
  th,
  td {
    text-align: right;
    padding: 6px;
    border-bottom: 1px solid var(--line);
  }
  h3 {
    overflow-wrap: anywhere;
  }
</style>
