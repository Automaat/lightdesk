<script lang="ts">
  import { onMount } from "svelte";
  import { request } from "./request";
  import {
    stages,
    closed,
    type Lead,
    type Details,
    type Desk,
  } from "./partners";
  import Proposal from "./Proposal.svelte";
  const blank = (): Details => ({
    organization: "",
    fit: "",
    offer: "",
    rights: "",
    stage: "qualified",
    deadline: null,
    follow_up: null,
  });
  let desk = $state<Desk>(),
    editing = $state(false),
    current = $state<Lead>(),
    writing = $state<Lead>();
  let details = $state<Details>(blank()),
    source = $state(""),
    filter = $state("open");
  let busy = $state(false),
    error = $state(""),
    notice = $state(""),
    example = $state("");
  let leads = $derived(
    desk?.leads.filter((c) =>
      filter === "open"
        ? !closed(c)
        : filter === "due"
          ? c.due
          : filter === "closed"
            ? closed(c)
            : true,
    ) ?? [],
  );
  async function load(body?: object, success = "") {
    if (busy) return;
    busy = true;
    notice = error = "";
    try {
      if (body) await request("/api/partners", body);
      editing = false;
      current = writing = undefined;
      desk = await request("/api/partners");
      notice = success;
    } catch (e) {
      error = e instanceof Error ? e.message : "Błąd połączenia.";
    } finally {
      busy = false;
    }
  }
  onMount(() => {
    void load();
  });
  function edit(c?: Lead) {
    current = c;
    details = c ? { ...c.details } : blank();
    source = "";
    editing = true;
    example = notice = error = "";
  }
  function save() {
    const data = {
      ...details,
      follow_up: details.follow_up || null,
      deadline: details.deadline || null,
    };
    filter = ["lost", "won"].includes(data.stage) ? "closed" : "open";
    void load(
      current
        ? {
            action: "edit",
            id: current.id,
            version: current.version,
            details: data,
          }
        : { action: "create", details: data, enquiry: source || null },
      "Zapisano współpracę.",
    );
  }
  function remove(c: Lead) {
    if (
      confirm(
        "Usunąć współpracę z Lightdesk? Zgłoszenie w portfolio zostanie zachowane.",
      )
    )
      void load(
        { action: "remove", id: c.id, version: c.version },
        "Usunięto współpracę.",
      );
  }
  async function demo() {
    if (example) {
      example = "";
      return;
    }
    busy = true;
    error = "";
    try {
      example = (await request("/api/partners/example")).content;
    } catch {
      error = "Nie udało się pobrać przykładu.";
    } finally {
      busy = false;
    }
  }
</script>

<section class="partners" aria-label="Współprace">
  {#if error}<p role="alert" class="error">{error}</p>{/if}
  {#if notice}<p role="status">{notice}</p>{/if}
  {#if writing && desk}
    <Proposal
      lead={writing}
      metrics={desk.metrics}
      back={() => (writing = undefined)}
      done={() =>
        load(
          undefined,
          "Zatwierdzono i rozpoczęto pobieranie pliku. Wiadomość nie została wysłana.",
        )}
    />
  {:else if editing && desk}
    <article>
      <h2>{current ? "Edytuj współpracę" : "Nowa współpraca"}</h2>
      <p>
        Dodaj firmę po sprawdzeniu, czy pasuje do Twojej fotografii. Pomiń
        imiona, telefony, e-maile i prywatną korespondencję.
      </p>
      <form
        onsubmit={(e) => {
          e.preventDefault();
          save();
        }}
      >
        <fieldset disabled={busy}>
          {#if !current}
            <label
              >Źródło<select bind:value={source}
                ><option value="">Własna kwalifikacja</option>
                {#each desk.sources as s}<option value={s.event}
                    >{s.day} · {s.campaign ?? "Bez kampanii"} · {s.event.slice(
                      0,
                      8,
                    )}</option
                  >{/each}
              </select></label
            >
          {:else if current.enquiry}<p>Zapytanie · {current.enquiry}</p>{/if}
          <div class="pair">
            <label
              >Firma<input
                required
                maxlength="80"
                bind:value={details.organization}
                placeholder="Przystań Północna"
              /></label
            >
            <label
              >Etap<select bind:value={details.stage}
                >{#each Object.entries(stages) as [key, label]}<option
                    value={key}>{label}</option
                  >{/each}</select
              ></label
            >
          </div>
          <label
            >Dlaczego ta firma?<input
              required
              maxlength="240"
              bind:value={details.fit}
              placeholder="Wasze kameralne rejsy dobrze pasują do mojego cyklu o Bałtyku."
            /></label
          >
          <label
            >Co proponujesz?<input
              required
              maxlength="240"
              bind:value={details.offer}
              placeholder="Sześć zdjęć z rejsu i pionowa rolka"
            /></label
          >
          <label
            >Prawa komercyjne i ograniczenia<input
              required
              maxlength="240"
              bind:value={details.rights}
              placeholder="Strona marki, Polska, 12 miesięcy, bez wyłączności"
            /></label
          >
          <p>
            Te trzy pola trafią do szkicu propozycji. Etap i daty pozostaną
            prywatne.
          </p>
          <div class="pair">
            <label
              >Następny kontakt<input
                type="date"
                min="2000-01-01"
                max={details.deadline || "2100-12-31"}
                bind:value={details.follow_up}
              /></label
            >
            <label
              >Termin decyzji<input
                type="date"
                min="2000-01-01"
                max="2100-12-31"
                bind:value={details.deadline}
              /></label
            >
          </div>
          <div class="actions">
            <button class="primary">Zapisz współpracę</button>
            <button
              type="button"
              onclick={() => {
                editing = false;
                error = "";
              }}>Anuluj</button
            >
          </div>
        </fieldset>
      </form>
    </article>
  {:else}
    <div class="actions">
      <button class="primary" disabled={!desk || busy} onclick={() => edit()}
        >Nowa współpraca</button
      >
      <button disabled={busy} onclick={demo}
        >{example ? "Ukryj przykład" : "Przykładowy media kit"}</button
      >
      <button disabled={busy} onclick={() => load()}>Odśwież</button>
    </div>
    {#if example}<iframe
        title="Przykładowy media kit"
        sandbox=""
        srcdoc={example}
      ></iframe>{/if}
    {#if desk}
      <p>
        Terminy według UTC · {desk.today}. Lightdesk przygotowuje szkice i
        przypomina o kontakcie w tym widoku. Wysyłka jest ręczna.
      </p>
      <div class="actions">
        {#each [["open", "Aktywne"], ["due", "Na dziś i zaległe · " + desk.leads.filter((l) => l.due).length], ["closed", "Zamknięte"], ["all", "Wszystkie"]] as tab}
          <button
            aria-pressed={tab[0] === filter}
            onclick={() => (filter = tab[0])}>{tab[1]}</button
          >
        {/each}
      </div>
      {#each leads as lead (lead.id)}
        {@const d = lead.details}
        <article>
          <small>{stages[d.stage]}{lead.due ? " · Wymaga uwagi" : ""}</small>
          <h2>{d.organization}</h2>
          <p>{d.offer}</p>
          <div class="dates">
            <span>Kontakt · {d.follow_up || "—"}</span><span
              >Decyzja · {d.deadline || "—"}</span
            >
          </div>
          <details>
            <summary>Uzasadnienie i prawa</summary>
            <p>{d.fit}</p>
            <p>{d.rights}</p>
            {#if lead.last_approval}<p>
                Ostatnia akceptacja pliku · {lead.last_approval.slice(0, 10)} UTC
              </p>{/if}
          </details>
          <div class="actions">
            {#if !closed(lead)}<button
                class="primary"
                disabled={busy}
                onclick={() => {
                  writing = lead;
                  error = notice = example = "";
                }}>Przygotuj propozycję</button
              >{/if}
            <button disabled={busy} onclick={() => edit(lead)}>Edytuj</button>
            <button disabled={busy} onclick={() => remove(lead)}>Usuń</button>
          </div>
        </article>
      {:else}
        <article>
          <h2>
            {desk.leads.length
              ? "Brak współprac w tej grupie"
              : "Zacznij od jednej firmy"}
          </h2>
          {#if !desk.leads.length}<p>
              Połącz zapytanie z portfolio albo dodaj firmę samodzielnie.
              Przygotujesz dla niej ofertę i opcjonalnie media kit z wynikami
              Instagrama.
            </p>{/if}
        </article>
      {/each}
    {:else if busy}<p>Wczytuję…</p>{/if}
  {/if}
</section>

<style>
  .partners {
    max-width: 860px;
    margin: auto;
    overflow-wrap: anywhere;
  }
  .partners :global(article) {
    padding: 22px;
    border-radius: 16px;
    background: #fffefa;
    border: 1px solid var(--line);
    margin: 16px 0;
  }
  .partners :global(.actions),
  .dates {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    align-items: center;
  }
  .dates {
    color: var(--sub);
    font-variant-numeric: tabular-nums;
    gap: 18px;
  }
  h2 {
    margin-top: 7px;
  }
  details {
    margin: 12px 0 20px;
  }
  summary {
    cursor: pointer;
  }
  button[aria-pressed="true"] {
    background: #e0e9df;
    border-color: #95b6a2;
  }
  .partners :global(fieldset) {
    border: 0;
    padding: 0;
    margin: 0;
    min-width: 0;
  }
  .partners :global(label) {
    display: grid;
    gap: 5px;
    margin: 12px 0;
    min-width: 0;
  }
  .partners :global(input:not([type="checkbox"])),
  select,
  .partners :global(textarea) {
    min-width: 0;
    width: 100%;
    padding: 11px;
    border: 1px solid var(--line);
    border-radius: 8px;
    color: inherit;
    background: white;
    font: inherit;
    font-size: 16px;
  }
  .pair {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(240px, 100%), 1fr));
    gap: 0 12px;
  }
  .partners :global(iframe) {
    width: 100%;
    height: 68vh;
    border: 1px solid var(--line);
    border-radius: 12px;
    margin: 14px 0;
  }
  @media (max-width: 550px) {
    .partners :global(article) {
      padding: 14px;
    }
    .partners :global(button) {
      font-size: 14px;
      padding: 10px;
    }
  }
</style>
