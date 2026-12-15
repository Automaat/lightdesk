<script lang="ts">
  import { onMount } from "svelte";
  import "./desk.css";

  type Post = {
    media_id: string;
    published_at: string;
    observed_at: string;
    title: string;
    format: string;
    reach: number | null;
    saves: number | null;
    shares: number | null;
  };
  type Group = {
    format: string;
    count: number;
    measured: number;
    rate: number | null;
  };
  type Report = {
    sample: boolean;
    meta_ready: boolean;
    posts: Post[];
    groups: Group[];
  };
  const names: Record<string, string> = {
    image: "Zdjęcia",
    carousel: "Karuzele",
    reel: "Rolki",
    video: "Filmy",
  };
  const singular: Record<string, string> = {
    image: "Zdjęcie",
    carousel: "Karuzela",
    reel: "Rolka",
    video: "Film",
  };
  const nf = new Intl.NumberFormat("pl-PL", { maximumFractionDigits: 1 });
  const format = (v: number | null) => (v === null ? "—" : nf.format(v));
  const day = (d: string) =>
    new Date(d).toLocaleDateString("pl-PL", {
      day: "numeric",
      month: "short",
      year: "numeric",
    });
  let report = $state<Report>(),
    busy = $state(false),
    error = $state(""),
    message = $state(""),
    filter = $state(""),
    input: HTMLInputElement;
  let items = $derived(report?.posts ?? []),
    groups = $derived(report?.groups ?? []);
  let measured = $derived(groups.filter((g) => g.measured >= 3));
  let best = $derived(measured[0]),
    second = $derived(measured[1]);
  let selected = $derived(items.filter((p) => !filter || p.format === filter));
  let latest = $derived(
    items.length
      ? new Date(
          Math.max(...items.map((p) => Date.parse(p.observed_at))),
        ).toISOString()
      : "",
  );
  let ages = $derived(
    items.map(
      (p) =>
        (Date.parse(p.observed_at) - Date.parse(p.published_at)) / 86400000,
    ),
  );
  function sum(key: "saves" | "shares") {
    const values = items.flatMap((p) => (p[key] === null ? [] : [p[key]]));
    return values.length ? values.reduce((a, b) => a + b, 0) : null;
  }
  async function request(path: string, body?: string) {
    busy = true;
    error = message = "";
    try {
      const res = await fetch(
        "/api/" + path,
        body === undefined
          ? {}
          : {
              method: "POST",
              headers: {
                "X-Lightdesk": "1",
                "Content-Type": "text/plain;charset=UTF-8",
              },
              body,
            },
      );
      if (!res.ok)
        throw Error(
          res.status === 413
            ? "Plik przekracza 4 MB."
            : (await res.text()) || "Nie udało się odczytać danych.",
        );
      const data: Report = await res.json();
      if (path === "report" && !data.posts.length && !report) {
        const demo = await fetch("/api/demo");
        if (!demo.ok) throw Error("Nie udało się pobrać przykładu.");
        report = await demo.json();
      } else report = data;
      filter = "";
      if (body !== undefined)
        message =
          path === "sync"
            ? "Synchronizacja zakończona."
            : "Import zakończony. Zapisano pomiary na tym komputerze.";
    } catch (e) {
      error = e instanceof Error ? e.message : "Błąd połączenia.";
    } finally {
      busy = false;
    }
  }
  async function upload() {
    const file = input.files?.[0];
    input.value = "";
    if (!file) return;
    if (file.size > 4194304) {
      error = "Plik przekracza 4 MB.";
      return;
    }
    try {
      await request("import", await file.text());
    } catch {
      error = "Nie można otworzyć pliku.";
    }
  }
  onMount(() => {
    void request("report");
  });
</script>

<header>
  <div class="wrap bar">
    <strong class="logo"
      ><svg width="32" height="32" viewBox="0 0 32 32" aria-hidden="true"
        ><circle cx="16" cy="16" r="16" fill="#204b3c" /><circle
          cx="16"
          cy="15"
          r="8"
          fill="#ebbb74"
        /><path stroke="#204b3c" stroke-width="2" d="M5 18h22m-22 4h22" /><path
          stroke="#ebbb74"
          d="M6 20h20m-16 4h12"
        /></svg
      >Lightdesk</strong
    >
    <span class="local"><i></i> Tylko lokalnie</span>
  </div>
</header>
<main class="wrap">
  <div class="bar hero">
    <div>
      <small>Instagram &nbsp; / &nbsp; Analityka</small>
      <h1>Twoje publikacje</h1>
    </div>
    <div class="buttons">
      {#if report?.meta_ready}<button
          disabled={busy}
          onclick={() => request("sync", "")}>Pobierz z Meta</button
        >{/if}
      <input
        hidden
        type="file"
        accept=".csv,.json"
        bind:this={input}
        onchange={upload}
      />
      <button class="primary" disabled={busy} onclick={() => input.click()}
        >↑ &nbsp; Importuj dane</button
      >
    </div>
  </div>
  {#if busy}<p role="status">Pobieram dane…</p>{/if}
  {#if error}<p class="error" role="alert">
      {error} <button onclick={() => request("report")}>Odśwież</button>
    </p>{/if}
  {#if message}<p role="status">{message}</p>{/if}
  {#if report}
    {#if report.sample}
      <div class="banner">
        <span
          ><strong>Tryb demonstracyjny.</strong> To przykładowe publikacje. Zaimportuj
          własne dane lub podłącz Meta.</span
        ><a href="/example.csv" download>Pobierz wzór CSV ↓</a>
      </div>
    {/if}
    {#if items.length}
      <section class="summary" aria-label="Podsumowanie">
        <div><small>Publikacje</small><b>{format(items.length)}</b></div>
        <div><small>Zapisania</small><b>{format(sum("saves"))}</b></div>
        <div><small>Udostępnienia</small><b>{format(sum("shares"))}</b></div>
        <div><small>Ostatni pomiar</small><b>{day(latest)}</b></div>
      </section>
      <div class="cards">
        <section class="chart">
          <h2>Jak wypadają formaty?</h2>
          <p>Mediana zapisów i udostępnień łącznie na 1000 odbiorców posta.</p>
          {#each groups as g}
            <button
              class="row"
              aria-pressed={filter === g.format}
              onclick={() => (filter = filter === g.format ? "" : g.format)}
            >
              <span>{names[g.format]} <em>{g.measured}/{g.count}</em></span>
              <span class="track"
                ><span
                  style:width={((g.rate ?? 0) /
                    Math.max(1, groups[0].rate ?? 0)) *
                    100 +
                    "%"}
                ></span></span
              >
              <strong>{format(g.rate)}</strong>
            </button>
          {/each}
          <p class="foot">
            Użyte pomiary / wszystkie posty. Wybierz format, by zawęzić listę.
          </p>
        </section>
        <section class="idea">
          <small>Propozycja na kolejny tydzień</small>
          {#if best && second && best.rate !== second.rate}
            <h2>{names[best.format]} do sprawdzenia</h2>
            <p>
              W tej próbie najlepszy wynik mają {names[
                best.format
              ].toLowerCase()} ({format(best.rate)}). Kolejne są {names[
                second.format
              ].toLowerCase()} ({format(second.rate)}).
            </p>
            <p>
              Wybierz jedną serię zdjęć. Przygotuj dwie publikacje w tych
              formatach i porównaj je po siedmiu dniach.
            </p>
          {:else}
            <h2>Zbierz porównywalne wyniki</h2>
            <p>
              Porównaj dwa formaty po siedmiu dniach od publikacji. Potrzebujesz
              przynajmniej trzech pełnych pomiarów każdego formatu i różnych
              median.
            </p>
          {/if}
          {#if Math.max(...ages) - Math.min(...ages) > 2}<p>
              Posty mierzono w różnym wieku. To wskazówka do testu, nie ocena
              skuteczności.
            </p>{/if}
        </section>
      </div>
      <section class="list">
        <div class="bar">
          <h2>
            {filter ? names[filter] : "Publikacje"} <em>{selected.length}</em>
          </h2>
          {#if filter}<button onclick={() => (filter = "")}
              >Pokaż wszystkie ×</button
            >{/if}
        </div>
        <div class="table">
          <table>
            <thead
              ><tr
                ><th>Publikacja</th><th>Format</th><th>Zasięg</th><th
                  >Zapisania</th
                ><th>Udostępnienia</th></tr
              ></thead
            >
            <tbody
              >{#each selected as post}
                <tr
                  ><td
                    >{post.title}<span
                      >{day(post.published_at)} · Pomiar {day(
                        post.observed_at,
                      )}</span
                    ></td
                  ><td>{singular[post.format]}</td><td>{format(post.reach)}</td
                  ><td>{format(post.saves)}</td><td>{format(post.shares)}</td
                  ></tr
                >
              {/each}</tbody
            >
          </table>
        </div>
        <p class="foot">
          Najnowszy pomiar każdej publikacji, maksymalnie 2000 postów. Kreska
          oznacza brak danych. Sumy obejmują dostępne wartości. Mediana pomija
          braki i zerowy zasięg.
        </p>
      </section>
    {:else}<h2>Brak publikacji</h2>
      <button onclick={() => request("demo")}>Pokaż przykład</button>{/if}
    <details>
      <summary>Jak dodać swoje dane?</summary>
      <p>
        <a href="/example.csv" download>Pobierz wzór</a> i zamień wszystkie wiersze
        na własne pomiary. Użyj numerycznych identyfikatorów konta i publikacji z
        Meta oraz dat ze strefą czasową. Puste pole metryki oznacza brak danych. Możesz
        również użyć tablicy JSON z tymi samymi polami.
      </p>
      <p>
        Pierwszy import przypisuje bazę do jednego konta. Ten sam identyfikator
        posta i czas pomiaru aktualizują wynik. Nowy czas dodaje pomiar do
        historii.
      </p>
      <p>
        Połączenie z Instagramem wymaga konfiguracji na komputerze. Aplikacja
        czyta statystyki, nie publikuje treści.
      </p>
    </details>
  {/if}
</main>
