<script lang="ts">
  import { onMount } from "svelte";
  import { localDay, monday } from "./content";
  import { request as localRequest } from "./request";
  import "./desk.css";
  import Operations from "./Operations.svelte";
  import Editions from "./Editions.svelte";
  import Portfolio from "./Portfolio.svelte";
  import Inbox from "./Inbox.svelte";
  import Experiments from "./Experiments.svelte";
  import Youtube from "./Youtube.svelte";
  import Growth from "./Growth.svelte";
  import Analysis from "./Analysis.svelte";
  import Weekly from "./Weekly.svelte";
  import Archive from "./Archive.svelte";
  import Content from "./Content.svelte";
  import Planner from "./Planner.svelte";
  import Interest from "./Interest.svelte";
  import Partners from "./Partners.svelte";
  const sections = {
    campaigns: "Kampanie i wyniki",
    editions: "Wydruki i licencje",
    interest: "Listy zainteresowania",
    partners: "Współprace",
  };
  let portfolio = $state<keyof typeof sections>("campaigns");
  let sourceTag = $state("");
  function campaigns(tag = "") {
    sourceTag = tag;
    portfolio = "campaigns";
  }
  let planWeek = $state("");
  let prepared = $state("");
  let preparing = false;
  async function prepareWeek() {
    const week = monday(localDay(new Date()));
    if (preparing || prepared === week) return;
    preparing = true;
    try {
      await localRequest("/api/plan/prepare", {});
      prepared = week;
    } catch {
      // Retry transient failures on the next visible tick.
    } finally {
      preparing = false;
    }
  }
  let inspect = $state<{ trip: string; asset: string }>();
  const headings = {
    youtube: ["YouTube / Analityka", "Kanał i filmy"],
    overview: ["Instagram / Analityka", "Twoje publikacje"],
    weekly: ["Instagram / Analityka", "Raport tygodniowy"],
    tests: ["Instagram / Analityka", "Eksperymenty"],
    archive: ["Cinebase / Materiały", "Archiwum"],
    content: ["Instagram / Redakcja", "Kalendarz treści"],
    plan: ["Cinebase / Redakcja", "Plan tygodnia"],
    inbox: ["Instagram / Kontakt", "Skrzynka"],
    portfolio: ["Portfolio / Sprzedaż", "Kampanie i wyniki"],
  };
  let view = $state<keyof typeof headings>("overview");
  let urgent = $state<number>();
  let generation = 0;
  async function checkInbox() {
    const token = ++generation;
    try {
      const response = await fetch("/api/inbox?summary=true");
      if (!response.ok) throw Error();
      const summary = await response.json();
      if (token === generation) urgent = summary.urgent;
    } catch {
      if (token === generation) urgent = undefined;
    }
  }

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
    boosted: boolean | null;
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
  type Account = {
    can_login: boolean;
    manual: boolean;
    stored: boolean;
    connected: boolean;
    scheduled: boolean;
    has_data: boolean;
    older: boolean;
    last_success: string | null;
    next_run: string | null;
    retry_at: string | null;
    expires: string | null;
    followers: number | null;
    reach: number | null;
    period_end: string | null;
    problem: string | null;
  };
  let account = $state<Account>();
  let expanded = $state(false);
  const stamp = (time: string) =>
    new Date(time).toLocaleString("pl-PL", {
      dateStyle: "medium",
      timeStyle: "short",
    });
  const problems: Record<string, string> = {
    quota: "Meta ograniczyła liczbę zapytań.",
    access: "Sprawdź połączenie z Instagramem i uprawnienia.",
    temporary: "Ostatnia próba nie powiodła się.",
    invalid: "Meta zwróciła nieoczekiwane dane.",
  };
  async function refreshAccount() {
    const res = await fetch("/api/instagram");
    if (!res.ok) throw Error("Nie udało się odczytać ustawień konta.");
    account = await res.json();
    if (account?.problem) expanded = true;
  }
  async function configure(action: string, body = "") {
    if (
      action === "erase" &&
      !confirm(
        "Usunąć całą lokalną historię, dane portfolio, współprac i sprzedaży, skrzynkę, kalendarz i szkice, plany, eksperymenty, teksty, podglądy, miniatury, powiązania, pomiary i połączenia z Instagramem i YouTube? Tej operacji nie można cofnąć.",
      )
    )
      return;
    if (
      action === "disconnect" &&
      !confirm(
        "Odłączyć konto i zatrzymać synchronizację? Historia zostanie na Macu. Dostęp aplikacji możesz cofnąć na Instagramie.",
      )
    )
      return;
    busy = true;
    message = error = "";
    try {
      const response = await fetch(
        action === "erase" ? "/api/erase" : "/api/instagram/" + action,
        { method: "POST", headers: { "X-Lightdesk": "1" }, body },
      );
      if (!response.ok) throw Error(await response.text());
      if (action === "start") {
        window.location.assign(await response.json());
        return;
      }
      if (action === "erase") {
        view = "overview";
        void checkInbox();
      }
      const updated = await response.json();
      account = updated;
      await request("report");
      if (updated.youtube_revoked === false) {
        error =
          "Dane lokalne usunięto. Cofnij dostęp także w ustawieniach konta Google.";
      }
      if (!error)
        message =
          action === "erase"
            ? "Usunięto lokalną historię."
            : action === "disconnect"
              ? "Odłączono konto."
              : "Zapisano ustawienia.";
    } catch (e) {
      error = e instanceof Error ? e.message : "Błąd połączenia.";
    } finally {
      busy = false;
    }
  }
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
    input = $state<HTMLInputElement>();
  let items = $derived(report?.posts ?? []);
  let latest = $derived(
    items.length
      ? new Date(
          Math.max(...items.map((p) => Date.parse(p.observed_at))),
        ).toISOString()
      : "",
  );
  function sum(key: "saves" | "shares") {
    const values = items.flatMap((p) => (p[key] === null ? [] : [p[key]]));
    return values.length ? values.reduce((a, b) => a + b, 0) : null;
  }
  async function request(path: string, body?: string, background = false) {
    busy = true;
    if (!background) error = message = "";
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
      await refreshAccount();
      if (!res.ok)
        throw Error(
          res.status === 413
            ? "Plik przekracza 4 MB."
            : (await res.text()) || "Nie udało się odczytać danych.",
        );
      const data: Report = await res.json();
      if (
        path === "report" &&
        !data.posts.length &&
        !account?.has_data &&
        !account?.connected
      ) {
        const demo = await fetch("/api/demo");
        if (!demo.ok) throw Error("Nie udało się pobrać przykładu.");
        report = await demo.json();
      } else report = data;
      if (body !== undefined)
        message =
          path === "sync" || path === "backfill"
            ? "Synchronizacja zakończona."
            : "Import zakończony. Zapisano pomiary na tym komputerze.";
    } catch (e) {
      error = e instanceof Error ? e.message : "Błąd połączenia.";
    } finally {
      busy = false;
    }
  }
  async function upload() {
    if (!input) return;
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
    const result = new URLSearchParams(location.search).get("instagram");
    if (result) history.replaceState(null, "", "/");
    void request("report").then(() => {
      if (result) expanded = true;
      if (result === "connected" && account?.connected)
        message = "Połączono. Pobierz dane lub włącz codzienne pomiary.";
      if (result === "account")
        error = "Wybrano inne konto niż w lokalnej historii.";
      if (result === "failed")
        error =
          "Nie udało się połączyć. Sprawdź uprawnienia i ponów logowanie.";
    });
    void checkInbox();
    void prepareWeek();
    const timer = setInterval(() => {
      if (!document.hidden) void prepareWeek();
      if (!document.hidden) void checkInbox();
      if (!busy && !document.hidden && account?.scheduled)
        void request("report", undefined, true);
    }, 60000);
    return () => clearInterval(timer);
  });
</script>

<Operations
  recovered={() => {
    if (!busy && !report) void request("report");
  }}
>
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
</Operations>
<main class="wrap">
  <div class="bar hero">
    <div>
      <small>{headings[view][0]}</small>
      <h1>
        {view === "portfolio" ? sections[portfolio] : headings[view][1]}
      </h1>
    </div>
    {#if view !== "youtube" && view !== "content" && view !== "plan" && view !== "inbox" && view !== "portfolio"}<div
        class="buttons"
      >
        {#if account?.connected}<button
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
        <button class="primary" disabled={busy} onclick={() => input?.click()}
          >↑ &nbsp; Importuj dane</button
        >
      </div>
    {/if}
  </div>
  {#if busy}<p role="status">Pobieram dane…</p>{/if}
  {#if error}<p class="error" role="alert">
      {error} <button onclick={() => request("report")}>Odśwież</button>
    </p>{/if}
  {#if message}<p role="status">{message}</p>{/if}
  {#if report}
    {#if account && view !== "youtube"}
      <details class="connection" bind:open={expanded}>
        <summary
          >Instagram · {account.connected
            ? "Połączono"
            : "Ustawienia konta"}{account.scheduled
            ? " · Codziennie"
            : ""}{account.last_success
            ? " · Ostatnio " + stamp(account.last_success)
            : ""}</summary
        >
        {#if account.connected}
          <p>
            Odczyt do 30 najnowszych publikacji i zasięgu z 28 dni. Po włączeniu
            harmonogramu pierwszy pomiar nastąpi w ciągu minuty, następne co
            dobę.
          </p>
          {#if account.followers !== null || account.period_end}
            <p>
              <strong>{format(account.followers)}</strong> obserwujących
              {#if account.period_end}
                · Zasięg dzienny <strong>{format(account.reach)}</strong>
                (koniec okresu {stamp(account.period_end)}){/if}
            </p>{/if}
          {#if account.next_run}<p>
              Następny pomiar {stamp(account.next_run)}
            </p>{/if}
          {#if account.expires}<p>
              Ważność dostępu do {stamp(account.expires)}. Odnowienie przy
              pobieraniu w ostatnim tygodniu ważności.
            </p>{/if}
        {:else if !account.can_login && !account.manual}
          <p>
            Aby połączyć konto profesjonalne, <a
              href="https://github.com/Automaat/lightdesk#instagram-login"
              target="_blank"
              rel="noreferrer">skonfiguruj aplikację Meta na Macu</a
            >. Możesz też użyć pliku CSV lub JSON.
          </p>
        {/if}
        {#if account.problem}<p class="error">
            {problems[account.problem]}
            {account.retry_at
              ? "Kolejna próba możliwa od " + stamp(account.retry_at)
              : ""}
          </p>{/if}
        <div class="buttons">
          {#if account.can_login}<button
              disabled={busy}
              onclick={() => configure("start")}
              >{account.connected
                ? "Połącz ponownie"
                : "Połącz z Instagramem"}</button
            >{/if}
          {#if !account.connected && !account.stored && account.manual}<button
              disabled={busy}
              onclick={() => configure("manual")}
              >Przywróć dostęp z pliku</button
            >{/if}
          {#if account.connected}
            <button
              disabled={busy}
              onclick={() =>
                configure("schedule", account?.scheduled ? "off" : "on")}
              >{account.scheduled
                ? "Wstrzymaj harmonogram"
                : "Pobieraj codziennie"}</button
            >
            {#if account.older}<button
                disabled={busy}
                onclick={() => request("backfill", "")}
                >Pobierz starsze posty</button
              >{/if}
          {/if}
          {#if account.connected || account.stored}<button
              disabled={busy}
              onclick={() => configure("disconnect")}>Odłącz konto</button
            >{/if}
          {#if account.has_data}
            <a href="/api/export" download>Pobierz historię JSON ↓</a>
            <button
              class="danger"
              disabled={busy}
              onclick={() => configure("erase", "ERASE")}
              >Usuń lokalną historię</button
            >
          {/if}
        </div>
      </details>
    {/if}
    {#if report.sample && !["youtube", "archive", "content", "plan", "inbox", "portfolio"].includes(view)}
      <div class="banner">
        <span
          ><strong>Tryb demonstracyjny.</strong> To przykładowe publikacje. Zaimportuj
          własne dane lub podłącz Meta.</span
        ><a href="/example.csv" download>Pobierz wzór CSV ↓</a>
      </div>
    {/if}
    <nav class="tabs" aria-label="Widok analityki">
      <button
        aria-pressed={view === "overview"}
        onclick={() => (view = "overview")}>Przegląd</button
      >
      <button
        aria-pressed={view === "youtube"}
        onclick={() => (view = "youtube")}>YouTube</button
      >
      <button
        aria-pressed={view === "content"}
        onclick={() => (view = "content")}>Redakcja</button
      >
      <button aria-pressed={view === "weekly"} onclick={() => (view = "weekly")}
        >Raport tygodniowy</button
      >
      <button aria-pressed={view === "tests"} onclick={() => (view = "tests")}
        >Eksperymenty</button
      >
      <button
        aria-pressed={view === "archive"}
        onclick={() => {
          inspect = undefined;
          view = "archive";
        }}>Archiwum</button
      >
      <button aria-pressed={view === "plan"} onclick={() => (view = "plan")}
        >Plan z archiwum</button
      >
      <button aria-pressed={view === "inbox"} onclick={() => (view = "inbox")}
        >Skrzynka{#if urgent}
          <span class="urgent" aria-live="polite">Pilne · {urgent}</span
          >{/if}</button
      >
      <button
        aria-pressed={view === "portfolio"}
        onclick={() => {
          sourceTag = "";
          view = "portfolio";
        }}>Portfolio</button
      >
    </nav>
    {#if view === "youtube"}
      <Youtube />
    {:else if view === "portfolio"}
      <nav class="portfolio-sections" aria-label="Sekcje portfolio">
        {#each Object.keys(sections) as key}
          {@const section = key as keyof typeof sections}
          <button
            aria-pressed={portfolio === section}
            onclick={() => {
              sourceTag = "";
              portfolio = section;
            }}>{sections[section]}</button
          >
        {/each}
      </nav>
      {#if portfolio === "partners"}
        <Partners />
      {:else if portfolio === "interest"}
        <Interest {campaigns} />
      {:else if portfolio === "editions"}
        <Editions
          campaigns={() => campaigns()}
          archive={() => {
            inspect = undefined;
            view = "archive";
          }}
        />
      {:else}
        <Portfolio {sourceTag} posts={report.sample ? [] : items} />
      {/if}
    {:else if view === "inbox"}
      <Inbox
        {urgent}
        oncount={(count) => {
          generation++;
          urgent = count;
        }}
      />
    {:else if view === "archive"}
      <Archive posts={report.sample ? [] : items} {inspect} />
    {:else if view === "content"}
      {#key account?.connected}<Content
          connected={!!account?.connected}
          openPlan={(date) => {
            planWeek = date;
            view = "plan";
          }}
          {prepared}
        />{/key}
    {:else if view === "plan"}
      <Planner
        bind:week={planWeek}
        review={(item) => {
          inspect = item;
          view = "archive";
        }}
      />
    {:else if view === "tests"}
      {#key report.sample}<Experiments
          posts={items}
          sample={report.sample}
        />{/key}
    {:else if view === "weekly"}
      {#key report.sample}
        <Weekly sample={report.sample} revision={report} />
      {/key}
    {:else if items.length}
      <section class="summary" aria-label="Podsumowanie">
        <div><small>Publikacje ogółem</small><b>{format(items.length)}</b></div>
        <div><small>Zapisania</small><b>{format(sum("saves"))}</b></div>
        <div><small>Udostępnienia</small><b>{format(sum("shares"))}</b></div>
        <div><small>Ostatni pomiar</small><b>{day(latest)}</b></div>
      </section>
      {#if !report.sample}
        {#key report}<Growth
            tests={() => (view = "tests")}
            portfolio={() => {
              campaigns();
              view = "portfolio";
            }}
          />{/key}
      {/if}
      {#key report.sample}
        <Analysis
          posts={items}
          sample={report.sample}
          weekly={() => (view = "weekly")}
        />
      {/key}
    {:else}<Growth
        tests={() => (view = "tests")}
        portfolio={() => {
          campaigns();
          view = "portfolio";
        }}
      />
      <h2>Brak publikacji</h2>
      <button onclick={() => request("demo")}>Pokaż przykład</button>{/if}
    <details>
      <summary>Jak dodać statystyki?</summary>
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
