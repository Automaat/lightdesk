<script lang="ts">
  import { request } from "./request";
  import { onMount, tick } from "svelte";
  const kinds = { gallery: "Galeria", product: "Produkt", contact: "Kontakt" };
  const events = {
    enquiry: "Zapytanie",
    signup: "Zapis na newsletter",
    order: "Zamówienie",
  };
  type Stats = {
    enquiries: number;
    qualified: number;
    signups: number;
    orders: number;
    revenue_gr: number;
    cost_gr: number;
  };
  type Campaign = {
    created: string;
    slug: string;
    tag: string;
    destination: string;
    version: string;
    share: string;
    affiliate: boolean;
    interest: object | null;
    post: string | null;
    minutes: number | null;
    cost_gr: number;
    last_28d: null | {
      views: number;
      email_clicks: number;
      enquiries: number;
      qualified: number;
      orders: number;
    };
    results: Stats;
    hourly_gr: number | null;
  };
  type Result = {
    campaigns: Campaign[];
    refreshed: string | null;
    traffic_failed: boolean;
    campaigns_partial: boolean | null;
    destinations: {
      key: string;
      url: string;
      kind: keyof typeof kinds;
      matches: number;
      has_offers: boolean;
    }[];
    total: Stats;
    unknown: Stats;
    events: {
      event_id: string;
      version: string;
      day: string;
      kind: keyof typeof events;
      campaign: string | null;
      qualified: boolean | null;
      revenue_gr: number | null;
      cost_gr: number | null;
    }[];
    more: boolean;
  };
  type Batch = {
    added: number;
    unchanged: number;
    unknown: number;
    results: Stats;
  };
  let intake = $state<HTMLDetailsElement>();
  let {
    posts,
    sourceTag,
  }: { sourceTag: string; posts: { media_id: string; title: string }[] } =
    $props();
  let data = $state<Result>(),
    busy = $state(false),
    page = $state(0),
    error = $state(""),
    notice = $state("");
  let key = $state(""),
    kind = $state("gallery"),
    url = $state(""),
    slug = $state(""),
    destination = $state(""),
    post = $state("");
  type Work = { minutes?: number; cost?: number };
  let work = $state<Work>({ cost: 0 }),
    revision = $state<Work>({}),
    edit = $state<Campaign>();
  let eventKind = $state<keyof typeof events>("enquiry"),
    qualified = $state(false),
    tag = $state(""),
    day = $state(new Date().toISOString().slice(0, 10));
  let revenue = $state<number | undefined>(),
    expense = $state<number | undefined>(0);
  let preview = $state<Batch>(),
    consent = $state(false),
    batch = $state<object[]>([]);
  let file = $state<HTMLInputElement>();
  const money = new Intl.NumberFormat("pl-PL", {
    style: "currency",
    currency: "PLN",
  });
  const pln = (gr: number | null) =>
    gr === null ? "—" : money.format(gr / 100);
  const gr = (v: number | undefined) =>
    v === undefined ? null : Math.round(v * 100);
  const count = (s: Stats) => s.orders + s.enquiries + s.signups;
  function reset() {
    preview = undefined;
    consent = false;
    batch = [];
    if (file) file.value = "";
  }
  const send = (body: object) => request("/api/portfolio", body);
  async function load(
    next = 0,
    body?: { action: string; [key: string]: unknown },
  ) {
    if (busy) return;
    busy = true;
    error = notice = "";
    try {
      if (body) {
        const result = await send(body);
        notice =
          body.action === "import"
            ? "Dodano " +
              result.added +
              " · Bez zmian " +
              result.unchanged +
              " · Nieznane źródło " +
              result.unknown
            : "Zapisano zmiany.";
        if (body.action === "destination") {
          destination = key;
          key = url = "";
        }
        if (body.action === "campaign") {
          slug = post = "";
          work = { cost: 0 };
        }
        if (body.action === "import") {
          revenue = undefined;
          expense = 0;
          qualified = false;
        }
      }
      reset();
      edit = undefined;
      const res = await fetch("/api/portfolio?page=" + next);
      if (!res.ok) throw Error(await res.text());
      const value: Result = await res.json();
      data = value;
      page = next;
      if (!value.destinations.some((d) => d.key === destination))
        destination = value.destinations[0]?.key ?? "";
      if (!value.campaigns.some((c) => c.tag === tag)) tag = "";
    } catch (e) {
      error = e instanceof Error ? e.message : "Błąd połączenia.";
    } finally {
      busy = false;
    }
  }
  onMount(() => {
    if (sourceTag) tag = sourceTag;
    void load().then(async () => {
      if (sourceTag && tag === sourceTag && intake) {
        intake.open = true;
        await tick();
        intake.scrollIntoView({ block: "start" });
      }
    });
  });
  async function addEnquiry(c: Campaign) {
    if (!intake || busy || preview) return;
    tag = c.tag;
    day = new Date().toISOString().slice(0, 10);
    eventKind = "enquiry";
    qualified = false;
    intake.open = true;
    await tick();
    intake.scrollIntoView({ block: "start" });
  }
  async function copy(value: string) {
    try {
      await navigator.clipboard.writeText(value);
      notice = "Skopiowano link kampanii.";
    } catch {
      notice = "Zaznacz i skopiuj link ręcznie.";
    }
  }
  function remove(body: { action: string; [key: string]: unknown }) {
    if (
      confirm(
        "Usunąć ten wpis z Lightdesk? Zewnętrzna strona pozostanie bez zmian.",
      )
    )
      void load(0, body);
  }
  async function inspect(upload?: File) {
    if (busy) return;
    busy = true;
    error = notice = "";
    reset();
    try {
      if (upload) {
        if (upload.size > 1024 * 1024) throw Error("Plik przekracza 1 MB.");
        const rows = JSON.parse(await upload.text());
        const allowed = [
          "event_id",
          "day",
          "kind",
          "utm_content",
          "qualified",
          "revenue_gr",
          "cost_gr",
        ];
        if (
          !Array.isArray(rows) ||
          rows.some(
            (row) =>
              !row ||
              typeof row !== "object" ||
              Object.keys(row).some((k) => !allowed.includes(k)),
          )
        )
          throw Error("Wybierz anonimowy plik zdarzeń bez dodatkowych pól.");
        batch = rows;
      } else {
        batch = [
          {
            event_id: crypto.randomUUID().replaceAll("-", ""),
            day,
            kind: eventKind,
            utm_content: tag || null,
            ...(eventKind === "enquiry" ? { qualified } : {}),
            ...(eventKind === "order"
              ? { revenue_gr: gr(revenue), cost_gr: gr(expense) }
              : {}),
          },
        ];
      }
      preview = await send({ action: "preview", events: batch });
    } catch (e) {
      reset();
      error =
        e instanceof SyntaxError
          ? "Nieprawidłowy plik JSON."
          : e instanceof Error
            ? e.message
            : "Błąd odczytu.";
    } finally {
      busy = false;
    }
  }
</script>

{#snippet metrics(s: Stats)}
  <div class="metrics">
    <div>Zapytania<b>{s.enquiries}</b></div>
    <div>Zakwalifikowane<b>{s.qualified}</b></div>
    <div>Newsletter<b>{s.signups}</b></div>
    <div>Zamówienia<b>{s.orders}</b></div>
    <div>Przychód<b>{pln(s.revenue_gr)}</b></div>
    <div>Koszty<b>{pln(s.cost_gr)}</b></div>
  </div>
{/snippet}
{#snippet effort(values: Work)}
  <label
    >Praca twórcza (min)<input
      type="number"
      min="1"
      max="1000000"
      placeholder="Brak danych"
      bind:value={values.minutes}
    /></label
  >
  <label
    >Koszt kampanii (PLN)<input
      type="number"
      min="0"
      max="10000000"
      step="0.01"
      required
      bind:value={values.cost}
    /></label
  >
{/snippet}

<section aria-label="Portfolio i sprzedaż">
  <div class="line top">
    <strong>Wszystkie źródła · PLN</strong><button
      disabled={busy}
      onclick={() => load(page)}>Odśwież</button
    >
  </div>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <p role="status">{busy ? "Aktualizuję…" : notice}</p>
  {#if data}
    {@render metrics(data.total)}
    <p class="foot">
      Koszty obejmują kampanie i realizację zamówień. Liczymy zdarzenia, nie
      unikalnych klientów.
    </p>
    <details class="unknown">
      <summary
        >Nieznane źródło · {count(data.unknown)} · {pln(
          data.unknown.revenue_gr,
        )}</summary
      >
      <p>
        Brak tagu, nierozpoznany tag lub zdarzenie sprzed dnia utworzenia
        kampanii. Te wyniki wchodzą tylko do sumy ogólnej.
      </p>
      {@render metrics(data.unknown)}
    </details>
    <details open={!data.destinations.length}>
      <summary>Adresy w portfolio · {data.destinations.length}</summary>
      <p>
        Wklej publiczny adres galerii, produktu lub kontaktu bez parametrów.
        Użyj tego samego ID co w powiązaniach portfolio w Archiwum.
      </p>
      {#each data.destinations as d}
        <div class="line top row">
          <div>
            <strong>{d.key} · {kinds[d.kind]}</strong>
            <p>{d.url}</p>
            <div class="foot">Potwierdzone kadry · {d.matches}</div>
          </div>
          {#if !d.has_offers && !data.campaigns.some((c) => c.destination === d.key)}
            <button
              disabled={busy}
              onclick={() =>
                remove({ action: "unlink", key: d.key, url: d.url })}
              >Usuń adres</button
            >
          {/if}
        </div>
      {/each}
      <form
        onsubmit={(e) => {
          e.preventDefault();
          void load(0, { action: "destination", key, kind, url });
        }}
      >
        <fieldset disabled={busy}>
          <div class="grid">
            <label
              >ID portfolio<input
                required
                maxlength="80"
                pattern="[a-zA-Z0-9_\-]+"
                placeholder="galeria-01"
                bind:value={key}
              /></label
            >
            <label
              >Rodzaj<select bind:value={kind}
                >{#each Object.entries(kinds) as [id, name]}<option value={id}
                    >{name}</option
                  >{/each}</select
              ></label
            >
          </div>
          <label
            >Publiczny adres HTTPS<input
              type="url"
              required
              maxlength="512"
              placeholder="https://example.org/pl/trips/glacier"
              bind:value={url}
            /></label
          >
          <button class="primary">Dodaj adres</button>
        </fieldset>
      </form>
    </details>
    {#if data.destinations.length}
      <details open={!data.campaigns.length}>
        <summary>Nowa kampania na Instagramie</summary>
        <p>
          Wybierz adres i publiczną nazwę kampanii. Link zawiera tagi UTM. ID
          posta pozostaje na Macu.
        </p>
        <form
          onsubmit={(e) => {
            e.preventDefault();
            void load(0, {
              action: "campaign",
              slug,
              destination,
              post: post || null,
              minutes: work.minutes ?? null,
              cost_gr: gr(work.cost),
            });
          }}
        >
          <fieldset disabled={busy}>
            <div class="grid">
              <label
                >Adres<select bind:value={destination}
                  >{#each data.destinations as d}<option value={d.key}
                      >{d.key} · {kinds[d.kind]}</option
                    >{/each}</select
                ></label
              >
              <label
                >Nazwa w linku<input
                  required
                  maxlength="80"
                  pattern="[a-z][a-z0-9_\-]*"
                  placeholder="zimowa-seria"
                  bind:value={slug}
                /></label
              >
              <label
                >Powiązany post<select bind:value={post}
                  ><option value="">Bez przypisania</option
                  >{#each posts as p}<option value={p.media_id}
                      >#{p.media_id} · {p.title}</option
                    >{/each}</select
                ></label
              >
              {@render effort(work)}
            </div>
            <button class="primary">Utwórz link</button>
          </fieldset>
        </form>
      </details>
    {/if}
    <details bind:this={intake}>
      <summary>Dodaj wynik lub importuj JSON</summary>
      <p>
        Dodawaj wyłącznie potwierdzone zdarzenia bez danych klientów. Jeśli nie
        znasz źródła, zostaw je puste. Dla powtarzalnego importu użyj pliku ze
        stałymi ID.
      </p>
      {#if !preview}
        <form
          onsubmit={(e) => {
            e.preventDefault();
            void inspect();
          }}
        >
          <fieldset disabled={busy}>
            <div class="grid">
              <label
                >Zdarzenie<select bind:value={eventKind}
                  >{#each Object.entries(events) as [id, name]}<option
                      value={id}>{name}</option
                    >{/each}</select
                ></label
              >
              <label
                >Dzień UTC<input
                  required
                  type="date"
                  min="2000-01-01"
                  max={new Date().toISOString().slice(0, 10)}
                  bind:value={day}
                /></label
              >
              <label
                >Źródło<select bind:value={tag}
                  ><option value="">Nieznane</option
                  >{#each data.campaigns as c}<option value={c.tag}
                      >{c.slug} · IG-{c.tag.slice(0, 10)}</option
                    >{/each}</select
                ></label
              >
              {#if eventKind === "order"}
                <label
                  >Przychód (PLN)<input
                    required
                    type="number"
                    min="0"
                    max="10000000"
                    step="0.01"
                    bind:value={revenue}
                  /></label
                >
                <label
                  >Koszt realizacji (PLN)<input
                    required
                    type="number"
                    min="0"
                    max="10000000"
                    step="0.01"
                    bind:value={expense}
                  /></label
                >
              {/if}
            </div>
            {#if eventKind === "enquiry"}<label class="check"
                ><input type="checkbox" bind:checked={qualified} />Zapytanie
                zakwalifikowane do dalszej rozmowy</label
              >{/if}
            <button>Sprawdź wpis</button>
            <label
              >Anonimowy plik JSON<input
                type="file"
                accept=".json,application/json"
                bind:this={file}
                onchange={() => {
                  const f = file?.files?.[0];
                  if (f) void inspect(f);
                }}
              /></label
            >
            <a
              href="https://github.com/Automaat/lightdesk#portfolio-attribution"
              target="_blank"
              rel="noreferrer">Format danych i przykłady</a
            >
          </fieldset>
        </form>
      {:else}
        <p>
          <strong
            >Podgląd · Nowe {preview.added} · Bez zmian {preview.unchanged} · Nieznane
            źródło {preview.unknown}</strong
          >
        </p>
        {@render metrics(preview.results)}
        <label class="check"
          ><input type="checkbox" bind:checked={consent} />Potwierdzam, że mogę
          użyć tych danych i chcę zapisać je lokalnie.</label
        >
        <div class="line">
          <button
            class="primary"
            disabled={!consent || busy || !preview.added}
            onclick={() =>
              load(0, { action: "import", events: batch, consent })}
            >Zapisz wyniki</button
          >
          <button disabled={busy} onclick={reset}>Anuluj</button>
        </div>
      {/if}
    </details>
    <details>
      <summary>Historia zdarzeń · {count(data.total)}</summary>
      {#each data.events as e}
        <div class="line top row">
          <div>
            {e.day} · {events[e.kind]}{e.qualified ? " · Zakwalifikowane" : ""} ·
            {e.campaign ?? "Nieznane źródło"}
            {#if e.kind === "order"}<p>
                Przychód {pln(e.revenue_gr)} · Koszt {pln(e.cost_gr)}
              </p>{/if}
            <p class="foot">{e.event_id}</p>
          </div>
          <button
            disabled={busy}
            onclick={() =>
              remove({
                action: "remove",
                event_id: e.event_id,
                version: e.version,
              })}>Usuń wpis</button
          >
        </div>
      {/each}
      <div class="line">
        {#if page}<button disabled={busy} onclick={() => load(page - 1)}
            >Poprzednie</button
          >{/if}
        {#if data.more}<button disabled={busy} onclick={() => load(page + 1)}
            >Następne</button
          >{/if}
      </div>
    </details>
    {#if data.campaigns.length}
      <p class="foot">
        {#if data.refreshed}Odczyt portfolio {new Date(
            data.refreshed,
          ).toLocaleString("pl-PL")}.{/if}
        {#if data.traffic_failed}Ostatnie odświeżenie nie powiodło się.{/if}
        {#if data.campaigns_partial}Limit kodów został osiągnięty. Dane kampanii
          są częściowe.{/if}
        Dopasuj kod IG z tematu odebranego e-maila. Jeśli źródło jest niepewne, zapisz
        zapytanie bez przypisania.
      </p>
    {/if}
    {#each data.campaigns as c (c.tag)}
      <article>
        <small
          >{c.destination} · {c.created.slice(0, 10)}{c.post
            ? " · " +
              (posts.find((p) => p.media_id === c.post)?.title ||
                "Post #" + c.post)
            : ""}</small
        >
        <div class="line top">
          <h2>{c.slug}</h2>
          <strong
            >{c.hourly_gr === null
              ? "Brak czasu pracy"
              : pln(c.hourly_gr) + " / godz."}</strong
          >
        </div>
        <div class="line">
          <input
            class="link"
            aria-label={"Link " + c.slug}
            readonly
            value={c.share}
            onfocus={(e) => e.currentTarget.select()}
          /><button onclick={() => copy(c.share)}
            >{c.affiliate
              ? "Kopiuj z oznaczeniem reklamy"
              : "Kopiuj link"}</button
          >
        </div>
        {#if c.last_28d}
          <p>
            <strong>28 dni</strong> · Odsłony {c.last_28d.views} · Kliknięcia e-mail
            {c.last_28d.email_clicks} · Zapytania {c.last_28d.enquiries} · Zakwalifikowane
            {c.last_28d.qualified} · Zamówienia {c.last_28d.orders}
          </p>
        {:else}
          <p class="foot">
            Brak pomiaru dla tego linku. Odśwież ruch w Przeglądzie po
            utworzeniu kampanii na mierzonej stronie.
          </p>
        {/if}
        <div class="line">
          <strong>IG-{c.tag.slice(0, 10)}</strong>
          <button disabled={busy || !!preview} onclick={() => addEnquiry(c)}
            >Dodaj odebrane zapytanie</button
          >
        </div>
        <small>Od początku kampanii</small>
        {@render metrics(c.results)}
        {#if edit?.tag === c.tag}
          <form
            onsubmit={(e) => {
              e.preventDefault();
              void load(page, {
                action: "effort",
                tag: c.tag,
                version: c.version,
                minutes: revision.minutes ?? null,
                cost_gr: gr(revision.cost),
              });
            }}
          >
            <fieldset disabled={busy}>
              <div class="grid">{@render effort(revision)}</div>
              <div class="line">
                <button class="primary">Zapisz nakład</button><button
                  type="button"
                  onclick={() => {
                    edit = undefined;
                  }}>Anuluj</button
                >
              </div>
            </fieldset>
          </form>
        {:else}
          <div class="line top">
            <span class="foot"
              >{c.minutes ?? "—"} min · Koszt kampanii {pln(c.cost_gr)}</span
            >
            <button
              disabled={busy || !!edit}
              onclick={() => {
                edit = c;
                revision = {
                  minutes: c.minutes ?? undefined,
                  cost: c.cost_gr / 100,
                };
              }}>Edytuj czas i koszty</button
            >
            {#if !count(c.results) && !c.interest}<button
                disabled={busy}
                onclick={() =>
                  remove({ action: "retire", tag: c.tag, version: c.version })}
                >Usuń kampanię</button
              >{/if}
          </div>
        {/if}
      </article>
    {/each}
  {/if}
</section>

<style>
  section {
    max-width: 930px;
    margin: auto;
    overflow-wrap: anywhere;
  }
  .line {
    display: flex;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
  }
  .top {
    justify-content: space-between;
    margin: 12px 0;
  }
  .row {
    border-top: 1px solid var(--line);
    padding-top: 12px;
  }
  .row div {
    min-width: 0;
  }
  .metrics,
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(126px, 100%), 1fr));
    gap: 10px;
    margin: 12px 0;
  }
  .metrics div {
    background: #eeeee7;
    padding: 12px;
    border-radius: 10px;
    color: var(--sub);
    font-size: 13px;
  }
  b {
    display: block;
    color: var(--green);
    font-size: 23px;
    margin-top: 8px;
  }
  .grid {
    grid-template-columns: repeat(auto-fit, minmax(min(190px, 100%), 1fr));
  }
  details,
  article {
    background: #fffefa;
    border: 1px solid var(--line);
    border-radius: 14px;
    padding: 0 18px;
    margin: 10px 0;
  }
  article {
    padding: 18px;
    margin-top: 20px;
  }
  summary {
    padding: 15px 0;
    cursor: pointer;
    font-weight: 600;
  }
  details[open] {
    padding-bottom: 14px;
  }
  .unknown {
    background: transparent;
  }
  p {
    margin: 8px 0;
  }
  .foot {
    font-size: 14px;
    color: var(--sub);
  }
  fieldset {
    padding: 0;
    margin: 0;
    border: 0;
    min-width: 0;
  }
  input,
  select {
    min-width: 0;
    max-width: 100%;
    padding: 10px;
    border: 1px solid var(--line);
    border-radius: 8px;
    color: inherit;
    background: white;
    font: inherit;
    font-size: 16px;
  }
  .link {
    flex: 1;
    min-width: 140px;
  }
  label {
    display: grid;
    gap: 4px;
    margin: 10px 0;
    min-width: 0;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .check input {
    min-width: 20px;
    height: 20px;
    accent-color: var(--green);
  }
  @media (max-width: 520px) {
    details,
    article {
      padding-inline: 12px;
    }
    button {
      padding: 10px;
      font-size: 14px;
    }
  }
</style>
