<script lang="ts">
  import { onMount } from "svelte";
  import { request } from "./request";
  let {
    posts,
  }: { posts: { media_id: string; title: string; published_at: string }[] } =
    $props();
  type Period = { start: string; end: string };
  type Metrics = {
    views: number;
    engagedViews: number;
    estimatedMinutesWatched: number;
    averageViewDuration: number;
    averageViewPercentage: number;
    subscribersGained: number;
    subscribersLost: number;
  };
  type Reports = {
    requested: Period;
    channel: Metrics | null;
    videos: (Metrics & {
      video: string;
      creatorContentType: string;
      untrusted_title: string | null;
      published_at: string | null;
    })[];
    traffic: {
      insightTrafficSourceType: string;
      views: number;
      estimatedMinutesWatched: number;
    }[];
    retention: {
      video: string;
      points: { elapsedVideoTimeRatio: number; audienceWatchRatio: number }[];
    } | null;
    missing: string[];
    failed: string[];
  };
  type Status = {
    history: {
      channel_start: string | null;
      uploads: number;
      expected: number | null;
      pages: number;
      more: boolean;
      last_scan: string | null;
      page_failures: number;
      page_due: string;
      next_run: string;
      problem: string | null;
      sections: Record<
        string,
        {
          jobs: number;
          fetched: number;
          empty: number;
          failed: number;
          due: string;
          rows: number | null;
          missing_dates: number | null;
          requested_start: string | null;
          requested_end: string | null;
          first_returned: string | null;
          last_returned: string | null;
          errors: string[] | null;
        }
      >;
    } | null;
    configured: boolean;
    connected: boolean;
    connected_at: string | null;
    agents: boolean;
    untrusted_title: string | null;
    links: Record<string, string>;
    recent: Period;
    data: {
      state: string;
      problem: string | null;
      stale: boolean;
      fetched_at: string | null;
      next_run: string | null;
      reports: Reports | null;
    };
  };
  const states: Record<string, string> = {
    disconnected: "Brak połączenia",
    pending: "Czekam na zgodę Google",
    busy: "Trwa synchronizacja",
    missing: "Brak pomiarów",
    partial: "Niepełne dane",
    ready: "Pobrano dane",
    error: "Błąd połączenia",
    stale: "Nieaktualne dane",
  };
  const groups: Record<string, string> = {
    channel: "kanał",
    videos: "filmy",
    classification: "typy filmów",
    traffic: "źródła ruchu",
    metadata: "opisy filmów",
    retention: "utrzymanie uwagi",
    catalog: "katalog",
    days: "dni",
    months: "miesiące",
    devices: "urządzenia",
    countries: "kraje",
    operating_systems: "systemy operacyjne",
    subscribed_status: "status subskrypcji",
  };
  const videoTypes: Record<string, string> = {
    SHORTS: "Short",
    VIDEO_ON_DEMAND: "Film na żądanie",
    LIVE_STREAM: "Transmisja na żywo",
    STORY: "Relacja",
    UNSPECIFIED: "Nieznany",
  };
  const date = (v: string) => new Date(v).toLocaleString("pl-PL");
  const n = (v: number) =>
    v.toLocaleString("pl-PL", { maximumFractionDigits: 4 });
  let info = $state<Status>(),
    error = $state(""),
    message = $state(""),
    busy = $state(false),
    consentUrl = $state(""),
    accept = $state(false),
    agents = $state(false),
    start = $state(""),
    end = $state(""),
    video = $state(""),
    media = $state("");
  const reports = $derived(info?.data.reports);
  const history = $derived(info?.history);
  const coverage = $derived(Object.entries(history?.sections ?? {}));
  const problems: Record<string, string> = {
    transport: "połączenie lub czas oczekiwania",
    http: "błąd HTTP",
    quota: "limit API",
    invalid: "nieprawidłowa odpowiedź",
  };
  const shorts = $derived(
    reports?.videos.filter(
      (v) => v.creatorContentType === "SHORTS" && v.untrusted_title,
    ) ?? [],
  );
  async function load(path = "", body?: object) {
    if (busy) return;
    busy = true;
    error = "";
    if (path) message = "";
    try {
      if (path) {
        const result = await request("/api/youtube/" + path, body);
        if (path === "start") {
          consentUrl = result;
          window.open(result, "_blank", "noopener,noreferrer");
          accept = false;
        } else if (path === "disconnect") {
          info = undefined;
          agents = false;
          message = result.revoked
            ? "Usunięto dane lokalne."
            : "Usunięto dane lokalne. Cofnij dostęp również w ustawieniach Google.";
        } else
          message =
            path === "sync"
              ? "Zakończono pobieranie."
              : "Zapisano ustawienia lokalne.";
        video = media = "";
      }
    } catch (e) {
      error = e instanceof Error ? e.message : "Błąd połączenia.";
    }
    try {
      const next: Status = await request("/api/youtube");
      info = next;
      if (next.data.state !== "pending") consentUrl = "";
      if (!start) {
        start = next.recent.start;
        end = next.recent.end;
      }
    } catch {
      info = undefined;
      error = "Nie udało się odczytać danych. Spróbuj ponownie.";
    } finally {
      busy = false;
    }
  }
  onMount(() => {
    void load();
    const timer = setInterval(() => {
      if (
        (info && ["pending", "busy"].includes(info.data.state)) ||
        (info?.connected &&
          ((!info.data.fetched_at && !info.data.problem) ||
            !history ||
            history.more ||
            coverage.some(([, s]) => s.fetched + s.failed < s.jobs)))
      )
        void load();
    }, 5000);
    return () => clearInterval(timer);
  });
</script>

<section>
  <div class="bar">
    <h2>{info?.untrusted_title ?? "YouTube Studio"}</h2>
    <button disabled={busy} onclick={() => load()}>Odśwież stan</button>
  </div>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if message}<p role="status">{message}</p>{/if}
  {#if info}
    <p role="status">
      <strong>{busy ? "Pobieram…" : states[info.data.state]}</strong>
      {#if info.data.fetched_at}
        · Ostatni pomiar {date(info.data.fetched_at)}{/if}
      {#if info.data.next_run}
        · Następna próba {date(info.data.next_run)}{/if}
    </p>
    {#if info.data.problem}<p class="banner">
        {info.data.problem === "expired_revoke_failed"
          ? "Po 28 dniach bez weryfikacji usunięto dane lokalne. Cofnij dostęp także w ustawieniach Google."
          : info.data.problem === "expired"
            ? "Po 28 dniach bez weryfikacji cofnięto dostęp i usunięto dane lokalne. Połącz ponownie."
            : info.data.problem === "revoked"
              ? "Dostęp wygasł lub zmienił się kanał. Połącz ponownie."
              : info.data.problem === "login"
                ? "Logowanie nie powiodło się. Spróbuj ponownie."
                : "Sprawdź połączenie, limity i włączenie obu API. Widoczny raport pochodzi z ostatniego udanego pobrania."}
      </p>{/if}
    {#if info.data.stale}<p class="banner">
        Raport ma ponad 48 godzin. Pobierz aktualne dane przed planowaniem.
      </p>{/if}
    <details open={!info.connected}>
      <summary>Zasady użytkowania i prywatności · YouTube</summary>
      <p>
        Lightdesk korzysta z usług YouTube API. Łącząc konto, akceptujesz <a
          href="https://www.youtube.com/t/terms">warunki YouTube</a
        >. Zobacz
        <a href="https://policies.google.com/privacy"
          >politykę prywatności Google</a
        >.
      </p>
      <p>
        Odczytujemy kanał, opisy filmów i statystyki do planowania publikacji.
        Codziennie pobieramy ostatnie 28 dni z dwudniowym opóźnieniem. Raport i
        ręczne powiązania przechowujemy lokalnie do 28 dni bez odświeżenia. W
        tle pobieramy też katalog przesłanych filmów, w tym prywatnych i
        niepublicznych, ich tytuły, tagi i dostępną historię wyników od
        założenia kanału. Historia ma ten sam termin usuwania. Token odświeżania
        jest szyfrowany. Bez publikowania, reklam i śledzących plików cookie.
      </p>
      <p>
        Dostęp masz Ty i wyłącznie zatwierdzeni przez Ciebie agenci lokalni,
        jeśli włączysz odczyt. Nie przesyłaj wyników do innych usług ani do
        trenowania modeli. Chroń dostęp do komputera i kopie pobrane przez
        klientów.
      </p>
      <p>
        Odłączenie cofa zgodę i usuwa dane z Lightdesk. Filmy i statystyki w
        YouTube pozostają bez zmian. Możesz też <a
          href="https://security.google.com/settings/security/permissions"
          >cofnąć dostęp w Google</a
        >. Kontakt z
        <a href="https://github.com/Automaat/lightdesk/issues"
          >opiekunem Lightdesk</a
        > bez podawania danych konta.
      </p>
    </details>
    {#if !info.configured}<p class="banner">
        Sprawdź prywatny plik youtube-client.json klienta Desktop i uruchom
        Lightdesk ponownie. <a
          href="https://github.com/Automaat/lightdesk#youtube-studio"
          >Instrukcja</a
        >
      </p>{/if}
    {#if info.connected || info.data.state === "pending"}
      <div class="line">
        <button
          disabled={busy}
          onclick={() => {
            if (
              confirm(
                "Odłączyć YouTube, cofnąć zgodę i usunąć historię, raport oraz powiązania lokalne?",
              )
            )
              void load("disconnect", {});
          }}>Odłącz i usuń dane</button
        >
        {#if info.connected}
          <button
            disabled={busy}
            onclick={() =>
              load("agents", {
                enabled: !info?.agents,
                connected_at: info?.connected_at,
              })}
            >{info.agents
              ? "Wyłącz odczyt YouTube dla agentów"
              : "Zezwól zaufanym agentom na odczyt YouTube"}</button
          >
        {/if}
      </div>
      {#if info.connected}
        <h3>Historia kanału</h3>
        {#if history}
          <p role="status">
            <strong
              >{history.more || !history.last_scan
                ? "Pobieranie katalogu"
                : "Katalog filmów"}</strong
            >
            · Filmy: {history.uploads}{history.expected === null
              ? ""
              : " z " + history.expected}
            · Strony: {history.pages}
            {#if history.channel_start}
              · Od {history.channel_start}{/if}
            {#if history.last_scan}
              · Ostatni pełny odczyt: {date(history.last_scan)}{/if}
          </p>
          {#if history.problem}
            <p class="banner">
              {history.problem === "quota"
                ? "Osiągnięto limit API."
                : "Nie udało się odświeżyć historii."} Kolejna próba: {date(
                history.next_run,
              )}.
            </p>
          {/if}
          {#if history.page_failures}
            <p class="banner">
              Niepełny katalog. Błąd strony lub niezgodna liczba filmów.
              Ponowienie od {date(history.page_due)}.
            </p>
          {/if}
          {#each coverage as [key, s]}
            {#if s.failed}
              <p class="banner">
                Błędy ({groups[key]}): {s.failed} · {s.errors
                  ?.map((code) => problems[code] ?? "błąd API")
                  .join(", ")}. Następne zadanie od {date(s.due)}.
              </p>
            {/if}
          {/each}
          <details class="coverage">
            <summary
              >Zakres danych · zadania z odpowiedzią: {coverage.reduce(
                (n, [, s]) => n + s.fetched,
                0,
              )} z {coverage.reduce((n, [, s]) => n + s.jobs, 0)}</summary
            >
            <div class="scroll">
              <table>
                <thead
                  ><tr
                    ><th>Raport</th><th>Pobrano</th><th>Wiersze</th><th
                      >Bez danych</th
                    ><th>Żądany okres</th><th>Zwrócone daty</th><th>Brak dat</th
                    ></tr
                  ></thead
                >
                <tbody>
                  {#each coverage as [key, s]}
                    <tr
                      ><td>{groups[key]}</td><td>{s.fetched} / {s.jobs}</td><td
                        >{s.rows ?? "—"}</td
                      ><td>{s.empty}</td>
                      <td
                        >{s.requested_start
                          ? s.requested_start + " – " + s.requested_end
                          : "—"}</td
                      >
                      <td
                        >{s.first_returned
                          ? s.first_returned + " – " + s.last_returned
                          : "—"}</td
                      >
                      <td
                        >{["days", "months"].includes(key)
                          ? (s.missing_dates ?? "—")
                          : "—"}</td
                      ></tr
                    >
                  {/each}
                </tbody>
              </table>
            </div>
            <p>
              Daty wyników dotyczą tylko dni i miesięcy. Ostatni dostępny dzień
              zależy od metryk. YouTube pomija część danych. Puste odpowiedzi i
              luki nie oznaczają zera. Agent otrzymuje do 20 wierszy i 12 KiB na
              stronę.
            </p>
          </details>
        {:else}
          <p>Oczekiwanie na pierwszy odczyt historii.</p>
        {/if}
        <p>
          Historia uzupełnia się w tle partiami do 50 filmów. Utrzymanie uwagi
          pobieramy osobno dla każdego filmu. Dostęp agentów obejmuje również
          historię.
        </p>
        <h3>Bieżący raport</h3>
        <div class="line">
          <label>Od <input type="date" bind:value={start} /></label><label
            >Do <input type="date" bind:value={end} /></label
          >
          <button
            class="primary"
            disabled={busy || !start || !end || !info.configured}
            onclick={() => load("sync", { start, end })}>Pobierz raport</button
          >
          <button
            onclick={() => {
              if (info) {
                start = info.recent.start;
                end = info.recent.end;
              }
            }}>Ostatnie 28 dni</button
          >
        </div>
        <p>
          Do 90 zakończonych dni w czasie pacyficznym. Codzienna synchronizacja
          zastępuje raport ręczny.
        </p>
      {:else}<p>
          Zakończ logowanie w nowej karcie w ciągu 5 minut.
          {#if consentUrl}<a
              href={consentUrl}
              target="_blank"
              rel="noopener noreferrer">Otwórz ponownie zgodę Google</a
            >{/if}
        </p>{/if}
    {:else if info.configured}
      <label
        ><input type="checkbox" bind:checked={accept} /> Akceptuję zasady prywatności
        i warunki YouTube oraz codzienny odczyt.</label
      >
      <label
        ><input type="checkbox" bind:checked={agents} /> Zezwalam moim zaufanym agentom
        lokalnym na odczyt historii, raportów YouTube i powiązań przez MCP i HTTP.</label
      >
      <div>
        <button
          class="primary"
          disabled={busy || !accept}
          onclick={() => load("start", { accept, agents })}
          >Połącz YouTube na tym komputerze</button
        >
      </div>
    {/if}
  {/if}
</section>
{#if reports}
  <section>
    <small
      >YouTube Analytics · {reports.requested.start} – {reports.requested.end} · PT</small
    >
    <h2>Wyniki kanału</h2>
    <p>
      Zakres zapytania. Dane mogą kończyć się wcześniej, zależnie od dostępności
      pomiarów. Brak danych nie oznacza zera.
    </p>
    {#if reports.missing.length}<p>
        Bez pomiarów · {reports.missing.map((k) => groups[k]).join(", ")}
      </p>{/if}
    {#if reports.failed.length}<p class="banner">
        Nie udało się pobrać · {reports.failed.map((k) => groups[k]).join(", ")}
      </p>{/if}
    {#if reports.channel}
      {@const c = reports.channel}
      <div class="summary">
        <div><small>Wyświetlenia</small><b>{n(c.views)}</b></div>
        <div>
          <small>Oglądanie (min)</small><b>{n(c.estimatedMinutesWatched)}</b>
        </div>
        <div>
          <small>Nowe subskrypcje</small><b>{n(c.subscribersGained)}</b>
        </div>
        <div><small>Rezygnacje</small><b>{n(c.subscribersLost)}</b></div>
      </div>
      <p>
        Zaangażowane wyświetlenia {n(c.engagedViews)} · Średni czas {n(
          c.averageViewDuration,
        )} s · Średni obejrzany odsetek {n(c.averageViewPercentage)}%
      </p>
    {/if}
    {#if reports.videos.length}
      <h2>Filmy i Shorts</h2>
      <p>
        Do 20 wyników według wyświetleń. Klasyfikacja pochodzi z YouTube.
        Subskrypcje przy filmie dotyczą strony odtwarzania. W Shorts
        wyświetlenia uwzględniają ponowne rozpoczęcia.
      </p>
      <div class="scroll">
        <table>
          <thead
            ><tr
              ><th>Film</th><th>Typ</th><th>Odsłony</th><th>Zaangażowane</th><th
                >Minuty</th
              ><th>Śr. s</th><th>Śr. %</th><th>Nowe</th><th>Rezygnacje</th></tr
            ></thead
          ><tbody>
            {#each reports.videos as v}
              <tr
                ><td
                  ><a href={"https://www.youtube.com/watch?v=" + v.video}
                    >{v.untrusted_title ?? v.video}</a
                  ><br />{v.published_at?.slice(0, 10)}</td
                ><td>{videoTypes[v.creatorContentType] ?? "Nieznany"}</td><td
                  >{n(v.views)}</td
                ><td>{n(v.engagedViews)}</td><td
                  >{n(v.estimatedMinutesWatched)}</td
                ><td>{n(v.averageViewDuration)}</td><td
                  >{n(v.averageViewPercentage)}</td
                ><td>{n(v.subscribersGained)}</td><td>{n(v.subscribersLost)}</td
                ></tr
              >
            {/each}</tbody
          >
        </table>
      </div>
    {/if}
    {#if reports.traffic.length}
      <h2>Źródła ruchu w kanale</h2>
      <div class="scroll">
        <table>
          <thead
            ><tr><th>Źródło YouTube</th><th>Wyświetlenia</th><th>Minuty</th></tr
            ></thead
          ><tbody>
            {#each reports.traffic as t}<tr
                ><td>{t.insightTrafficSourceType}</td><td>{n(t.views)}</td><td
                  >{n(t.estimatedMinutesWatched)}</td
                ></tr
              >{/each}</tbody
          >
        </table>
      </div>
    {/if}
    {#if reports.retention}
      <details>
        <summary
          >Utrzymanie uwagi · {reports.videos.find(
            (v) => v.video === reports?.retention?.video,
          )?.untrusted_title ?? reports.retention.video}</summary
        >
        <p>
          Ułamek długości filmu i stosunek odtworzeń fragmentu do wyświetleń.
          Powtórki mogą dać wynik powyżej 1.
        </p>
        <div class="scroll">
          <table>
            <thead><tr><th>Pozycja</th><th>Współczynnik</th></tr></thead><tbody
              >{#each reports.retention.points as p}<tr
                  ><td>{n(p.elapsedVideoTimeRatio)}</td><td
                    >{n(p.audienceWatchRatio)}</td
                  ></tr
                >{/each}</tbody
            >
          </table>
        </div>
      </details>
    {/if}
  </section>
  {#if info}
    <section>
      <h2>Powiązania w Lightdesk</h2>
      <p>
        Ręczne wpisy lokalne, spoza YouTube. Nie sumuj ani nie porównuj
        wskaźników różnych platform.
      </p>
      {#each Object.entries(info.links) as [id, post]}
        <div class="bar">
          <span
            >{reports.videos.find((v) => v.video === id)?.untrusted_title ?? id} ↔
            Instagram {post}</span
          ><button
            disabled={busy}
            onclick={() =>
              load("link", {
                video: id,
                media_id: null,
                expected: post,
                fetched: info?.data.fetched_at,
              })}>Usuń powiązanie</button
          >
        </div>
      {/each}
      {#if shorts.length && posts.length}
        <div class="line">
          <label
            >Short <select bind:value={video}
              ><option value="">Wybierz film</option>{#each shorts as v}<option
                  value={v.video}>{v.untrusted_title} · {v.video}</option
                >{/each}</select
            ></label
          >
          <label
            >Instagram <select bind:value={media}
              ><option value="">Wybierz publikację</option
              >{#each posts as p}<option value={p.media_id}
                  >{p.published_at.slice(0, 10)} · {p.title} · {p.media_id}</option
                >{/each}</select
            ></label
          >
          <button
            disabled={busy || !video || !media}
            onclick={() =>
              load("link", {
                video,
                media_id: media,
                expected: info?.links[video] ?? null,
                fetched: info?.data.fetched_at,
              })}>Powiąż lokalnie</button
          >
        </div>
      {:else}<p>
          Potrzebujesz filmu oznaczonego przez YouTube jako Short oraz własnej
          publikacji z Instagrama.
        </p>{/if}
    </section>
  {/if}
{/if}

<style>
  section {
    border: 1px solid var(--line);
    border-radius: 14px;
    background: #fffefa;
    padding: clamp(16px, 3vw, 30px);
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 16px;
    margin: 20px 0;
    overflow-wrap: anywhere;
  }
  .line,
  .bar {
    display: flex;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
  }
  label,
  select {
    max-width: 100%;
  }
  select,
  input[type="date"] {
    background: white;
    border: 1px solid var(--line);
    border-radius: 6px;
    padding: 8px;
    font: inherit;
    color: inherit;
  }
  select {
    display: block;
    width: min(320px, 100%);
  }
  summary {
    font-weight: 600;
    cursor: pointer;
  }
  details p {
    margin: 10px 0;
  }
  .coverage {
    min-width: 0;
    max-width: none;
  }
  .scroll {
    overflow: auto;
    max-height: 360px;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-variant-numeric: tabular-nums;
  }
  th,
  td {
    text-align: right;
    padding: 10px;
    border-bottom: 1px solid var(--line);
    white-space: nowrap;
  }
  th:first-child,
  td:first-child {
    text-align: left;
  }
  th {
    position: sticky;
    top: 0;
    background: #f7f6f1;
  }
  .summary {
    margin: 12px 0;
  }
</style>
