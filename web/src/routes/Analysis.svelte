<script lang="ts">
  import VideoEvidence from "./VideoEvidence.svelte";
  type Post = {
    media_id: string;
    published_at: string;
    observed_at: string;
    title: string;
    format: string;
    reach: number | null;
    saves: number | null;
    shares: number | null;
    follows: number | null;
  };
  type Row = Post & {
    hook: string | null;
    duration_s: number | null;
    skip_pct: number | null;
    avg_watch_ms: number | null;
    confirmed_video_ref: string | null;
    topic: string | null;
    local: string | null;
    group: string | null;
    value: number | null;
  };
  type Stats = {
    count: number;
    n: number;
    positive: number;
    median: number | null;
    trimmed: number | null;
    sum: number | null;
    top_three: number | null;
  };
  type Data = {
    year: number | null;
    years: number[];
    summary: Stats;
    coverage: {
      first_publication: string;
      last_publication: string;
      topic: number;
      hook: number;
      duration_s: number;
      skip_pct: number;
      avg_watch_ms: number;
    };
    groups: [string | null, Stats][];
    rows: Row[];
    unknown_promotion: number;
    promoted: number;
  };
  let {
    posts,
    sample,
    weekly,
  }: { posts: Post[]; sample: boolean; weekly: () => void } = $props();
  const formats: Record<string, string> = {
    reel: "Rolki",
    carousel: "Karuzele",
    image: "Zdjęcia",
    video: "Filmy",
  };
  const measures = {
    reach: "Zasięg",
    views: "Wyświetlenia",
    likes: "Polubienia",
    comments: "Komentarze",
    skip: "Pominięcia w 3 s (%)",
    average: "Średni czas oglądania (s)",
    saves: "Zapisania",
    shares: "Udostępnienia",
    follows: "Nowe obserwacje",
    rate: "Zapisy i udostępnienia / 1000",
    watch: "Sekundy oglądania / konto",
  };
  const number = new Intl.NumberFormat("pl-PL", { maximumFractionDigits: 2 });
  const fmt = (n: number | null) => (n === null ? "—" : number.format(n));
  const date = (s: string) =>
    new Date(s).toLocaleDateString("pl-PL", {
      timeZone: "UTC",
      dateStyle: "medium",
    });
  const instant = (s: string) =>
    new Date(s).toLocaleString("pl-PL", {
      timeZone: "UTC",
      dateStyle: "medium",
      timeStyle: "short",
    }) + " UTC";
  let year = $state(""),
    format = $state(""),
    dimension = $state("format"),
    metric = $state<keyof typeof measures>("reach");
  let active = $state<string | null | undefined>(),
    data = $state<Data>(),
    loaded = $state(""),
    error = $state(""),
    retry = $state(0),
    busy = $state(false);
  let editing = $state<Row>(),
    topic = $state(""),
    saving = $state(false),
    saveError = $state("");
  let query = $derived.by(() => {
    const params = new URLSearchParams({
      sample: String(sample),
      dimension,
      metric,
    });
    if (year) params.set("year", year);
    if (format) params.set("format", format);
    return params.toString();
  });
  const label = (key: string | null) =>
    key === null ? "Bez danych" : dimension === "format" ? formats[key] : key;
  let selected = $state<string>();
  let groups = $derived(
    [...(data?.groups ?? [])].sort((a, b) =>
      dimension === "month"
        ? 0
        : metric === "skip"
          ? (a[1].median ?? 101) - (b[1].median ?? 101)
          : (b[1].median ?? -1) - (a[1].median ?? -1),
    ),
  );
  let max = $derived(Math.max(1, ...groups.map((g) => g[1].median ?? 0)));
  let group = $derived(groups.find((g) => g[0] === active));
  let rows = $derived(
    data?.rows.filter((r) => !group || group[0] === r.group) ?? [],
  );
  let stats = $derived(group?.[1] ?? data?.summary);
  $effect(() => {
    void query;
    active = undefined;
    selected = undefined;
    editing = undefined;
  });
  $effect(() => {
    void posts;
    void retry;
    const controller = new AbortController();
    busy = true;
    error = "";
    const key = query;
    fetch("/api/analysis?" + key, { signal: controller.signal })
      .then(async (res) => {
        if (!res.ok) throw Error(await res.text());
        const result: Data = await res.json();
        if (!controller.signal.aborted) {
          data = result;
          loaded = key;
        }
      })
      .catch(() => {
        if (!controller.signal.aborted) {
          data = undefined;
          error = "Nie udało się odczytać analizy.";
        }
      })
      .finally(() => {
        if (!controller.signal.aborted) busy = false;
      });
    return () => controller.abort();
  });
  async function save(r: Row) {
    saving = true;
    saveError = "";
    try {
      const res = await fetch("/api/topics", {
        method: "POST",
        headers: { "X-Lightdesk": "1", "Content-Type": "application/json" },
        body: JSON.stringify([
          {
            media_id: r.media_id,
            expected: r.local ?? "",
            topic: topic.trim(),
          },
        ]),
      });
      if (!res.ok) throw Error(await res.text());
      editing = undefined;
      active = undefined;
      retry++;
    } catch (e) {
      saveError = e instanceof Error ? e.message : "Błąd zapisu.";
    } finally {
      saving = false;
    }
  }
</script>

<section aria-label="Analiza historii" aria-busy={busy}>
  <div class="filters">
    <label
      >Rok publikacji<select bind:value={year}>
        <option value=""
          >Najnowszy{data?.years.length
            ? " · " + data.years.at(-1)
            : ""}</option
        >
        <option value="0">Cała historia</option>
        {#each [...(data?.years ?? [])].reverse() as y}<option value={String(y)}
            >{y}</option
          >{/each}
      </select></label
    >
    <label
      >Format<select bind:value={format}>
        <option value="">Wszystkie</option>
        {#each Object.entries(formats) as [id, title]}<option value={id}
            >{title}</option
          >{/each}
      </select></label
    >
    <label
      >Porównaj<select bind:value={dimension}>
        <option value="format">Formaty</option><option value="topic"
          >Tematy</option
        ><option value="hook">Otwarcia</option><option value="duration"
          >Długości filmów</option
        ><option value="month">Miesiące</option><option value="caption"
          >Długości opisów</option
        >
      </select></label
    >
    <label
      >Wskaźnik<select bind:value={metric}
        >{#each Object.entries(measures) as [id, name]}<option value={id}
            >{name}</option
          >{/each}</select
      ></label
    >
  </div>
  {#if error}<p class="error" role="alert">
      {error} <button onclick={() => retry++}>Odśwież</button>
    </p>
  {:else if data && stats && loaded === query}
    {#if !data.rows.length}<p>
        Brak publikacji dla tego roku i formatu. Zmień zakres powyżej.
      </p>
    {:else}
      {@const c = data.coverage}
      <p class="foot">
        Instagram · publikacje od {date(c.first_publication)} do {date(
          c.last_publication,
        )} (UTC). Dane dla {data.rows.length} publikacji · temat {c.topic},
        otwarcie {c.hook}, długość {c.duration_s}, średni czas oglądania {c.avg_watch_ms},
        pominięcia {c.skip_pct}. Zero to wynik, kreska oznacza brak danych.
        Wnioski z samego tytułu to hipotezy. Porównania nie dowodzą przyczyny.
      </p>
      <div class="cards">
        <section>
          <small
            >{data.year ?? "Cała historia"} · {data.rows.length} publ.</small
          >
          <h2>{measures[metric]} · mediana</h2>
          <div class="bars">
            {#each groups as [key, g]}
              <button
                class="row"
                aria-pressed={group?.[0] === key}
                onclick={() => (active = active === key ? undefined : key)}
              >
                <span
                  >{label(key)}
                  <em>{g.n}/{g.count}</em></span
                >
                <span class="track"
                  ><span style:width={(100 * (g.median ?? 0)) / max + "%"}
                  ></span></span
                >
                <strong>{fmt(g.median)}</strong>
              </button>
            {/each}
          </div>
          <p class="foot">
            Pomiary / publikacje. Kliknij grupę, by sprawdzić jej wyniki. Kreska
            oznacza brak pomiaru.
          </p>
        </section>
        <section class="idea" aria-live="polite">
          <small
            >{group ? label(group[0]) : "Wybrany zakres"} · {stats.n} pom.</small
          >
          {#if stats.n === 0}
            <h2>Brak pomiarów</h2>
            <p>
              Instagram nie zwrócił tego wskaźnika. Wybierz inny lub zmień
              zakres.
            </p>
          {:else}
            <h2>{fmt(stats.median)} · mediana</h2>
            {#if stats.top_three !== null && stats.sum}
              <p>
                Trzy najlepsze publikacje odpowiadają za <strong
                  >{fmt((stats.top_three / stats.sum) * 100)}%</strong
                >
                wyniku ({fmt(stats.top_three)} z {fmt(stats.sum)}). Pozostałe
                zebrały {fmt(stats.sum - stats.top_three)}.
              </p>
            {:else if stats.sum !== null}
              <p>
                Łącznie {fmt(stats.sum)}. Wynik powyżej zera w {stats.positive} z
                {stats.n} pomiarów.
              </p>
            {/if}
            {#if stats.trimmed !== null}
              <p>
                Po pominięciu trzech najlepszych wyników mediana wynosi <strong
                  >{fmt(stats.trimmed)}</strong
                >
                ({stats.n - 3} pom.).
              </p>
            {:else}<p>
                Za mało danych, by pominąć trzy najlepsze wyniki. Potrzeba
                minimum 6 pomiarów.
              </p>{/if}
            {#if stats.n < 3}<p>
                Próba poniżej 3 pomiarów. Potraktuj wynik jako wskazówkę.
              </p>{/if}
          {/if}
        </section>
      </div>
      <p class="foot">
        Najnowsze pomiary z różnych etapów życia postów. Promowane w wybranym
        roku i formacie · {data.promoted}. Bez informacji o promocji · {data.unknown_promotion}.
        {#if metric === "skip"}Odsetek początkowych odtworzeń pominiętych w
          ciągu pierwszych 3 sekund. Mniej oznacza lepszy wynik.{:else if metric === "average"}Czas
          oglądania podzielony przez liczbę początkowych odtworzeń. Porównuj
          rolki o podobnej długości.{:else if metric === "watch"}Łączny czas
          oglądania na konto w zasięgu obejmuje powtórki.{:else if metric === "rate"}Łącznie
          na 1000 kont w zasięgu publikacji.{/if}
        <button class="link" onclick={weekly}>Porównaj po 7 dniach →</button>
      </p>
      <section class="list">
        <div class="bar">
          <h2>
            {group ? label(group[0]) : "Ranking publikacji"}
            <em>{rows.length}</em>
          </h2>
          {#if group}<button onclick={() => (active = undefined)}
              >Wszystkie grupy ×</button
            >{/if}
        </div>
        <p class="foot">
          Sortowanie według wskaźnika „{measures[metric]}”. Tematy są lokalne i
          można je poprawiać.
        </p>
        <div class="table">
          <table>
            <thead
              ><tr
                ><th>Publikacja</th><th>Wynik</th><th>Zasięg</th><th>Zapisy</th
                ><th>Udostępnienia</th><th>Obserwacje</th></tr
              ></thead
            >
            <tbody>
              {#each rows as row (row.media_id)}
                {@const p = row}
                <tr
                  ><td
                    >{p.title}
                    {#if !row.topic && !p.hook}<span
                        >Temat i otwarcie nieznane · tytuł to tylko wskazówka do
                        hipotezy.</span
                      >{/if}
                    <span
                      >{formats[p.format]} · {instant(p.published_at)} · Pomiar {instant(
                        p.observed_at,
                      )}</span
                    >
                    <span
                      >Otwarcie · {p.hook ?? "—"} · Długość · {p.duration_s ===
                      null
                        ? "—"
                        : p.duration_s + " s"}</span
                    >
                    <span
                      >Śr. czas oglądania · {p.avg_watch_ms === null
                        ? "—"
                        : fmt(p.avg_watch_ms / 1000) + " s"} · Pominięcia w 3 s ·
                      {p.skip_pct === null ? "—" : fmt(p.skip_pct) + "%"}</span
                    >
                    {#if p.confirmed_video_ref}<button
                        class="link"
                        aria-expanded={selected === p.media_id}
                        onclick={() =>
                          (selected =
                            selected === p.media_id ? undefined : p.media_id)}
                        >YouTube · potwierdzony Short</button
                      >{/if}
                    {#if sample}<span>{row.topic ?? "Bez tematu"}</span>
                    {:else if editing?.media_id === row.media_id}
                      <form
                        onsubmit={(e) => {
                          e.preventDefault();
                          if (editing) void save(editing);
                        }}
                      >
                        <input
                          aria-label="Temat publikacji"
                          maxlength="80"
                          bind:value={topic}
                          placeholder="Puste przywraca temat z importu"
                        />
                        <button disabled={saving} type="submit">Zapisz</button
                        ><button
                          type="button"
                          disabled={saving}
                          onclick={() => (editing = undefined)}>Anuluj</button
                        >
                        {#if saveError}<span role="alert">{saveError}</span
                          >{/if}
                      </form>
                    {:else}<button
                        class="link"
                        disabled={saving}
                        onclick={() => {
                          editing = row;
                          topic = row.topic ?? "";
                          saveError = "";
                        }}>{row.topic ?? "Dodaj temat"} ✎</button
                      >{/if}
                  </td><td><strong>{fmt(row.value)}</strong></td><td
                    >{fmt(p.reach)}</td
                  ><td>{fmt(p.saves)}</td><td>{fmt(p.shares)}</td><td
                    >{fmt(p.follows)}</td
                  ></tr
                >
                {#if selected === p.media_id && p.confirmed_video_ref}
                  <tr
                    ><td colspan="6"
                      ><section aria-label="Powiązany Short">
                        {#key p.confirmed_video_ref}<VideoEvidence
                            reference={p.confirmed_video_ref}
                          />{/key}
                      </section></td
                    ></tr
                  >
                {/if}
              {/each}
            </tbody>
          </table>
        </div>
      </section>
    {/if}
  {:else}<p role="status">Obliczam wyniki…</p>{/if}
</section>

<style>
  .filters {
    display: grid;
    grid-template-columns: repeat(3, 1fr) 1.4fr;
    gap: 12px;
    margin: 12px 0 20px;
  }
  label {
    font-size: 13px;
    font-weight: 600;
    min-width: 0;
  }
  select,
  input {
    display: block;
    width: 100%;
    margin-top: 5px;
    border: 1px solid var(--line);
    background: #fffefa;
    font: inherit;
    color: inherit;
    padding: 10px;
    border-radius: 8px;
  }
  .row {
    grid-template-columns: minmax(90px, 1.5fr) 1fr minmax(52px, auto);
    overflow-wrap: anywhere;
  }
  .bars {
    max-height: 320px;
    overflow: auto;
  }
  h2 {
    margin: 10px 0;
    overflow-wrap: anywhere;
  }
  .link {
    border: 0;
    font-size: 13px;
    text-decoration: underline;
    text-underline-offset: 3px;
    padding: 4px 0;
    text-align: left;
    overflow-wrap: anywhere;
  }
  form {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-top: 8px;
  }
  form button {
    padding: 5px 9px;
  }
  @media (max-width: 740px) {
    .filters {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
  }
</style>
