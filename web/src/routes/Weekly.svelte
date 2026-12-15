<script lang="ts">
  type Metric = { n: number; median: number | null; sparse: boolean };
  const measures = {
    saves: "Zapisania",
    shares: "Udostępnienia",
    follows: "Nowe obserwacje",
    watch_seconds: "Czas oglądania",
  };
  type Key = keyof typeof measures;
  type Summary = Record<Key, Metric> & { ids: string[] };
  type Group = {
    distribution: string;
    dimension: string;
    label: string | null;
    current: Summary;
    baseline: Summary;
  };
  type Trend = {
    median_daily_reach: number | null;
    reach_days: number;
    followers: number | null;
    measured_at: string | null;
  };
  type Post = {
    media_id: string;
    title: string;
    reach: number | null;
    observed_at: string;
    published_at: string;
    saves: number | null;
    shares: number | null;
    follows: number | null;
    watch_ms: number | null;
  };
  type Data = {
    week: string;
    baseline: string;
    latest: string;
    groups: Group[];
    evidence: Post[];
    unmatched: number;
    account: Trend[];
  };
  const dimensions = {
    format: "Format",
    audience: "Odbiorcy",
    language: "Język",
    subject: "Temat",
    caption: "Długość opisu",
    hook: "Otwarcie",
    length: "Długość filmu",
    schedule: "Godzina w UTC",
  };
  const types = {
    organic: "Organiczne",
    boosted: "Promowane",
    unknown: "Bez oznaczenia",
  };
  const labels: Record<string, Record<string, string>> = {
    format: {
      image: "Zdjęcia",
      reel: "Rolki",
      video: "Filmy",
      carousel: "Karuzele",
    },
    caption: {
      none: "Bez opisu",
      short: "1–100 znaków",
      medium: "101–300 znaków",
      long: "Ponad 300 znaków",
    },
    length: { short: "Do 15 s", medium: "16–30 s", long: "Ponad 30 s" },
  };
  let { sample, revision }: { sample: boolean; revision: object } = $props();
  let retry = $state(0);
  let week = $state(""),
    dimension = $state("format"),
    distribution = $state(""),
    metric = $state<Key>("saves");
  let data = $state<Data>(),
    error = $state(""),
    pending = $state(false);
  const number = new Intl.NumberFormat("pl-PL", { maximumFractionDigits: 2 });
  const fmt = (n: number | null) => (n === null ? "—" : number.format(n));
  const shift = (day: string, n: number) =>
    new Date(Date.parse(day) + n * 86400000).toISOString().slice(0, 10);
  const date = (day: string) =>
    new Date(day).toLocaleDateString("pl-PL", {
      timeZone: "UTC",
      day: "numeric",
      month: "short",
      year: "numeric",
    });
  const name = (group: Group) =>
    group.label === null
      ? "Brak danych"
      : (labels[group.dimension]?.[group.label] ?? group.label);
  const url = (day: string) =>
    "/api/audit?sample=" + sample + (day ? "&week=" + day : "");
  let typesPresent = $derived(
    Object.entries(types).filter(([id]) =>
      data?.groups.some((g) => g.distribution === id),
    ),
  );
  let active = $derived(
    typesPresent.some(([id]) => id === distribution)
      ? distribution
      : typesPresent[0]?.[0],
  );
  let groups = $derived(
    data?.groups.filter(
      (g) => g.dimension === dimension && g.distribution === active,
    ) ?? [],
  );
  let posts = $derived(new Map(data?.evidence.map((p) => [p.media_id, p])));
  function support(g: Group) {
    return Math.min(g.current[metric].n, g.baseline[metric].n);
  }
  let comparison = $derived(
    groups
      .filter(
        (g) =>
          g.label !== null &&
          !g.current[metric].sparse &&
          !g.baseline[metric].sparse,
      )
      .sort((a, b) => support(b) - support(a)),
  );
  function perPost(p: Post) {
    const value = metric === "watch_seconds" ? p.watch_ms : p[metric];
    if (!p.reach || value === null) return "—";
    return fmt((value * (metric === "watch_seconds" ? 0.001 : 1000)) / p.reach);
  }
  $effect(() => {
    void revision;
    void retry;
    const controller = new AbortController();
    pending = true;
    error = "";
    fetch(url(week), { signal: controller.signal })
      .then(async (res) => {
        if (!res.ok) throw Error("Nie udało się odczytać tygodnia.");
        const next: Data = await res.json();
        if (!controller.signal.aborted) data = next;
      })
      .catch(() => {
        if (!controller.signal.aborted) {
          error = "Nie udało się pobrać raportu. Wybierz inny tydzień.";
          data = undefined;
        }
      })
      .finally(() => {
        if (!controller.signal.aborted) pending = false;
      });
    return () => controller.abort();
  });
  function choose(value: string) {
    if (!value) {
      week = "";
      return;
    }
    const day = new Date(value).getUTCDay();
    week = shift(value, -((day + 6) % 7));
  }
</script>

<section class="audit" aria-label="Raport tygodniowy" aria-busy={pending}>
  {#if error}<p role="alert">
      {error}
      <button
        onclick={() => {
          week = "";
          retry++;
        }}>Spróbuj ponownie</button
      >
    </p>{/if}
  {#if pending && !data}<p role="status">Przygotowuję raport…</p>{/if}
  {#if data}
    {@const report = data}
    <div class="bar calendar">
      <div>
        <small>Tydzień publikacji · UTC</small>
        <h2>{date(report.week)} – {date(shift(report.week, 6))}</h2>
      </div>
      <div class="dates">
        <button
          disabled={pending || report.week < "1970-01-12"}
          aria-label="Poprzedni tydzień"
          onclick={() => (week = shift(report.week, -7))}>←</button
        >
        <input
          aria-label="Dzień w tygodniu publikacji"
          type="date"
          min="1970-01-05"
          max={shift(report.latest, 6)}
          value={report.week}
          onchange={(e) => choose(e.currentTarget.value)}
        />
        <button
          disabled={pending || report.week >= report.latest}
          aria-label="Następny tydzień"
          onclick={() => (week = shift(report.week, 7))}>→</button
        >
      </div>
    </div>
    <p>
      Porównanie z czterema poprzednimi tygodniami od {date(report.baseline)}.
      Każdy post ma jeden pomiar najbliższy siedmiu dniom od publikacji, z
      tolerancją 12 godzin w obie strony.
    </p>
    {#if report.unmatched}<p class="banner">
        Pominięte posty bez pomiaru w tym oknie · {report.unmatched}
      </p>{/if}
    {#if report.groups.length}
      <div class="controls">
        <label
          >Dystrybucja<select
            value={active}
            onchange={(e) => (distribution = e.currentTarget.value)}
          >
            {#each typesPresent as [key, title]}<option value={key}
                >{title}</option
              >{/each}
          </select></label
        >
        <label
          >Porównaj według<select bind:value={dimension}>
            {#each Object.entries(dimensions) as [key, title]}<option
                value={key}>{title}</option
              >{/each}
          </select></label
        >
        <label
          >Wskaźnik<select bind:value={metric}>
            {#each Object.entries(measures) as [key, title]}<option value={key}
                >{title}</option
              >{/each}
          </select></label
        >
      </div>
      <div class="insight">
        {#if !comparison.length}
          <h2>Za mało danych na wniosek</h2>
          <p>
            Potrzeba co najmniej trzech pełnych pomiarów w każdym z dwóch
            okresów dla tej samej kategorii. {sample
              ? "W przykładzie wybierz język i zapisania dla postów organicznych."
              : "Zmień wskaźnik lub grupowanie."}
          </p>
        {:else}
          {@const g = comparison[0]}
          <h2>
            {name(g)} · {fmt(g.current[metric].median)} wobec {fmt(
              g.baseline[metric].median,
            )}
          </h2>
          <p>
            {measures[metric]} · {metric === "watch_seconds"
              ? "sekundy na odbiorcę"
              : "na 1000 odbiorców"}. W tym tygodniu porównano {g.current[
              metric
            ].n} pomiarów z {g.baseline[metric].n} wcześniejszymi. Przetestuj zmianę
            jednej cechy przy podobnej tematyce i porze publikacji.
          </p>
        {/if}
      </div>
      {#if active === "unknown"}<p>
          Brak informacji o promocji. Ta grupa może zawierać płatne i organiczne
          publikacje.
        </p>{/if}
      <p>
        Mediana {metric === "watch_seconds"
          ? "sekund oglądania na odbiorcę"
          : "na 1000 odbiorców posta"}. Liczba pomiarów pod wynikiem pomija
        braki i zerowy zasięg. Rozwiń grupę, żeby sprawdzić publikacje.
      </p>
      <div class="grid headings">
        <span>Grupa</span><span>Tydzień</span><span>Poprzednie 4</span>
      </div>
      {#each groups as g (JSON.stringify( [active, dimension, g.label, report.week] ))}
        <details>
          <summary class="grid"
            ><span>▸ {name(g)}</span>
            {#each [g.current, g.baseline] as bucket}
              {@const m = bucket[metric]}
              <span
                >{fmt(m.median)}<small class:sparse={m.sparse}
                  >{m.n}/{bucket.ids.length}{m.sparse && m.n
                    ? " · mała próba"
                    : ""}</small
                ></span
              >
            {/each}
          </summary>
          {#each [g.current, g.baseline] as bucket, i}
            {#if bucket.ids.length}
              <small
                >{i === 0
                  ? "Badany tydzień"
                  : "Poprzednie cztery tygodnie"}</small
              >
              {#each bucket.ids as id}
                {@const p = posts.get(id)}
                {#if p}<div class="bar evidence">
                    <div>
                      {p.title}<span
                        >{date(p.published_at)} · Pomiar {date(p.observed_at)} · Zasięg
                        {fmt(p.reach)}</span
                      >
                    </div>
                    <strong>{perPost(p)}</strong>
                  </div>{/if}
              {/each}
            {/if}
          {/each}
        </details>
      {/each}
      <p class="foot">
        Temat, pora i skład odbiorców mogą wpływać na wynik. Samo porównanie nie
        ustala przyczyny. Brak etykiety możesz uzupełnić w imporcie.
      </p>
    {:else}
      <div class="insight">
        <h2>Brak porównywalnych publikacji</h2>
        <p>
          Wybierz tydzień z wcześniejszymi publikacjami albo włącz codzienny
          pomiar w ustawieniach Instagrama.
        </p>
      </div>
    {/if}
    <div class="trends">
      <h2>Konto w tygodniu publikacji</h2>
      <p>
        Osobne pomiary całego konta. Zasięg to mediana dziennych wyników, a
        liczba obserwujących pochodzi z ostatniego dostępnego pomiaru.
      </p>
      <div class="grid headings">
        <span></span><span>Tydzień</span><span>Poprzedni</span>
      </div>
      <div class="grid stat">
        <span>Zasięg dzienny</span>{#each report.account as a}<span
            >{fmt(a.median_daily_reach)}<small>{a.reach_days}/7 dni</small
            ></span
          >{/each}
      </div>
      <div class="grid stat">
        <span>Obserwujący</span>{#each report.account as a}<span
            >{fmt(a.followers)}<small
              >{a.measured_at ? date(a.measured_at) : ""}</small
            ></span
          >{/each}
      </div>
    </div>
    <a
      class="download"
      href={url(report.week)}
      download={"lightdesk-week-" + report.week + ".json"}
      >Pobierz raport i pomiary JSON ↓</a
    >
  {/if}
</section>

<style>
  .audit {
    padding: 26px;
    background: #fffefa;
    border: 1px solid var(--line);
    border-radius: 16px;
    margin-top: 22px;
  }
  .calendar,
  .dates {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    align-items: center;
  }
  h2 {
    margin-top: 5px;
    overflow-wrap: anywhere;
  }
  input,
  select {
    background: white;
    color: var(--green);
    font: inherit;
    border: 1px solid var(--line);
    padding: 10px;
    border-radius: 8px;
    max-width: 100%;
  }
  label {
    font-size: 13px;
    font-weight: 550;
    display: grid;
    gap: 5px;
    flex: 1;
    min-width: 170px;
  }
  select {
    font-size: 15px;
  }
  .controls {
    display: flex;
    flex-wrap: wrap;
    gap: 12px;
    margin: 20px 0;
  }
  .insight {
    background: var(--green);
    color: white;
    padding: 22px;
    border-radius: 10px;
  }
  .insight p {
    color: #e0eae4;
    margin-bottom: 0;
  }
  details {
    max-width: none;
    margin: 0;
    border-bottom: 1px solid var(--line);
  }
  summary,
  .stat {
    padding: 14px 0;
  }
  .headings {
    font-size: 13px;
    color: var(--sub);
    padding: 9px 0;
    border-bottom: 1px solid var(--line);
  }
  .grid {
    display: grid;
    grid-template-columns: 1.55fr 1fr 1fr;
    gap: 10px;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .grid span:first-child {
    text-align: left;
    overflow-wrap: anywhere;
  }
  details[open] summary span:first-child {
    color: #447561;
  }
  small,
  .evidence span {
    display: block;
    color: var(--sub);
    letter-spacing: normal;
    text-transform: none;
    font-weight: 400;
    font-size: 12px;
  }
  .sparse {
    color: #895420;
  }
  .evidence {
    padding: 9px 12px;
    margin: 6px 0 10px;
    background: #f4f4ed;
    border-radius: 8px;
    font-size: 14px;
    overflow-wrap: anywhere;
  }
  .trends {
    margin: 28px 0 15px;
  }
  .download {
    font-size: 14px;
  }
  @media (max-width: 600px) {
    .audit {
      padding: 16px;
    }
    .calendar h2 {
      font-size: 23px;
    }
    .dates {
      margin-top: 8px;
    }
    .grid {
      font-size: 13px;
      gap: 5px;
      grid-template-columns: 1.15fr 1fr 1fr;
    }
    .insight {
      padding: 16px;
    }
    .headings {
      font-size: 12px;
    }
    input {
      font-size: 14px;
    }
  }
</style>
