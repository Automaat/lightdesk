<script lang="ts">
  import { onMount } from "svelte";
  import { request } from "./request";

  let { campaigns }: { campaigns: (tag?: string) => void } = $props();
  const kinds = {
    workshop: "Warsztaty",
    sailing: "Rejs",
    commission: "Zlecenie",
    presets: "Presety",
    book: "Fotoksiążka",
    affiliate: "Afiliacja",
  };
  type Plan = {
    kind: keyof typeof kinds;
    target: number;
    fulfilment_minutes: number;
    validated_at: string | null;
    disclosure: string | null;
  };
  type Campaign = {
    slug: string;
    tag: string;
    version: string;
    share: string;
    affiliate: boolean;
    interest: Plan | null;
    results: { enquiries: number; qualified: number };
  };
  type List = Campaign & { interest: Plan };
  type Data = {
    campaigns: Campaign[];
    events: {
      event_id: string;
      version: string;
      day: string;
      qualified: boolean;
    }[];
    more: boolean;
  };
  let data = $state<Data>(),
    busy = $state(false),
    error = $state(""),
    notice = $state("");
  let selected = $state(""),
    page = $state(0),
    newTag = $state(""),
    kind = $state<keyof typeof kinds>("workshop");
  let target = $state<number>(),
    minutes = $state<number>(),
    disclosed = $state(false),
    demo = $state(false),
    expanded = $state(false);
  let lists = $derived(
    data?.campaigns.filter((c): c is List => c.interest != null) ?? [],
  );
  let active = $derived(lists.find((c) => c.tag === selected));
  let free = $derived(data?.campaigns.filter((c) => !c.interest) ?? []);
  let candidate = $derived(free.find((c) => c.tag === newTag));
  let unlocked = $derived(
    !lists.length || lists.some((c) => c.interest.validated_at),
  );
  const duration = (m: number) =>
    [
      m >= 60 ? Math.floor(m / 60) + " godz." : "",
      m % 60 ? (m % 60) + " min" : "",
    ]
      .filter(Boolean)
      .join(" ");
  const examples = [
    {
      slug: "warsztaty-o-swicie",
      kind: "workshop",
      qualified: 6,
      enquiries: 9,
      target: 5,
      minutes: 480,
    },
    {
      slug: "presety-wybrzeze",
      kind: "presets",
      qualified: 3,
      enquiries: 11,
      target: 8,
      minutes: 150,
    },
  ] as const;
  async function load(tag = selected, next = 0, body?: object) {
    if (busy) return;
    busy = true;
    error = notice = "";
    try {
      if (body) {
        await request("/api/portfolio", body);
        notice = "Zapisano zmiany.";
        disclosed = false;
      }
      const query = new URLSearchParams({ page: String(next) });
      if (tag) query.set("interest", tag);
      const result: Data = await request("/api/portfolio?" + query);
      data = result;
      if (!lists.length) expanded = true;
      else if (body) expanded = false;
      selected = tag;
      page = next;
      if (!free.some((c) => c.tag === newTag)) choose(free[0]?.tag ?? "");
      if (tag && !active) {
        selected = "";
        error = "Lista została odłączona. Wybierz inną kampanię.";
      }
    } catch (e) {
      error = e instanceof Error ? e.message : "Błąd połączenia.";
    } finally {
      busy = false;
    }
  }
  function choose(tag: string) {
    newTag = tag;
    kind = candidate?.affiliate ? "affiliate" : "workshop";
    disclosed = false;
    target = minutes = undefined;
  }
  function create() {
    if (!candidate) return;
    void load(candidate.tag, 0, {
      action: "interest",
      tag: candidate.tag,
      version: candidate.version,
      kind,
      target,
      fulfilment_minutes: minutes,
      disclosed: kind === "affiliate" && disclosed,
    });
  }
  function validate(c: List) {
    if (
      confirm(
        "Potwierdzić popyt na podstawie " +
          c.results.qualified +
          " zakwalifikowanych zapytań i zaakceptować planowany czas realizacji?",
      )
    ) {
      void load(c.tag, page, {
        action: "validate",
        tag: c.tag,
        version: c.version,
        qualified: c.results.qualified,
        confirmed: true,
      });
    }
  }
  function detach(c: List) {
    if (
      confirm(
        "Odłączyć listę i usunąć jej cel oraz potwierdzenie? Kampania, jej oznaczenia i zapytania zostaną w portfolio.",
      )
    ) {
      void load("", 0, { action: "detach", tag: c.tag, version: c.version });
    }
  }
  onMount(() => {
    void load();
  });
</script>

{#snippet comparison(
  label: string,
  category: keyof typeof kinds,
  total: number,
  qualified: number,
  goal: number,
  effort: number,
  validated: boolean,
)}
  <div class="comparison">
    <div>
      <small>{kinds[category]}</small>
      <h2>{label}</h2>
    </div>
    <div>Zapytania<strong>{total}</strong></div>
    <div>
      Zakwalifikowane<strong>{qualified} / {goal}</strong><progress
        aria-label={"Cel " + label}
        value={Math.min(qualified, goal)}
        max={goal}
      ></progress>
    </div>
    <div>Realizacja celu<strong>{duration(effort)}</strong></div>
  </div>
  <span class:ok={validated}
    >{validated
      ? "Popyt potwierdzony"
      : qualified >= goal
        ? "Cel osiągnięty · sprawdź zgłoszenia"
        : "Do celu brakuje " + (goal - qualified)}</span
  >
{/snippet}

<section aria-label="Listy zainteresowania">
  <div class="line">
    {#if active}<button disabled={busy} onclick={() => load("")}
        >← Wszystkie listy</button
      >
    {:else}<button onclick={() => (demo = !demo)}
        >{demo ? "Ukryj przykład" : "Zobacz przykład"}</button
      >{/if}
    <button disabled={busy} onclick={() => load(selected, page)}>Odśwież</button
    >
  </div>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <p role="status">{busy ? "Aktualizuję…" : notice}</p>
  {#if active && data}
    {@const c = active}
    <article>
      {@render comparison(
        c.slug,
        c.interest.kind,
        c.results.enquiries,
        c.results.qualified,
        c.interest.target,
        c.interest.fulfilment_minutes,
        !!c.interest.validated_at,
      )}
      <p class="url">{c.share}</p>
      <div class="line">
        <button class="primary" disabled={busy} onclick={() => campaigns(c.tag)}
          >Dodaj zapytanie</button
        >
        {#if !c.interest.validated_at && c.results.qualified >= c.interest.target}
          <button disabled={busy} onclick={() => validate(c)}
            >Potwierdź popyt</button
          >
        {/if}
        <button disabled={busy} onclick={() => detach(c)}>Odłącz listę</button>
      </div>
    </article>
    <h2>Zgłoszenia · {c.results.enquiries}</h2>
    <p>
      Każdy wpis to jedno zapytanie przypisane do kampanii. Dane kontaktowe
      pozostają w źródłowym formularzu. Usuń błędny wpis w historii kampanii.
    </p>
    {#each data.events as event (event.event_id)}
      <div class="entry">
        <time>{event.day}</time><code>{event.event_id}</code><span
          >{event.qualified ? "Zakwalifikowane" : "Pozostałe"}</span
        >
      </div>
    {/each}
    <div class="line">
      {#if page}<button disabled={busy} onclick={() => load(selected, page - 1)}
          >Poprzednie</button
        >{/if}
      {#if data.more}<button
          disabled={busy}
          onclick={() => load(selected, page + 1)}>Następne</button
        >{/if}
    </div>
  {:else}
    <p>
      Porównaj liczbę zakwalifikowanych zapytań z czasem potrzebnym na
      realizację całej oferty przy założonym celu. Zapisy na newsletter i
      zamówienia nie zwiększają wyniku.
    </p>
    {#if demo}
      <aside>
        <small>Przykład · dane fikcyjne</small>
        {#each examples as e}
          <article>
            {@render comparison(
              e.slug,
              e.kind,
              e.enquiries,
              e.qualified,
              e.target,
              e.minutes,
              e.qualified >= e.target,
            )}
          </article>
        {/each}
      </aside>
    {/if}
    {#if data}
      {#each lists as c (c.tag)}
        <article>
          {@render comparison(
            c.slug,
            c.interest.kind,
            c.results.enquiries,
            c.results.qualified,
            c.interest.target,
            c.interest.fulfilment_minutes,
            !!c.interest.validated_at,
          )}
          <button disabled={busy} onclick={() => load(c.tag)}
            >Zgłoszenia →</button
          >
        </article>
      {/each}
      {#if !unlocked}
        <p class="banner">
          Zacznij od jednej oferty. Osiągnij cel i potwierdź popyt w
          zgłoszeniach, aby dodać kolejną listę. Możesz też odłączyć nietrafiony
          pomysł.
        </p>
      {:else if !free.length}
        <article>
          <h2>
            {lists.length ? "Dodaj kolejną kampanię" : "Sprawdź jeden pomysł"}
          </h2>
          <p>
            Utwórz osobną kampanię z linkiem do formularza lub strony oferty.
            Wróć tutaj, by nadać jej cel i zbierać zgłoszenia.
          </p>
          <button class="primary" onclick={() => campaigns()}
            >Kampanie i wyniki</button
          >
        </article>
      {:else}
        <details bind:open={expanded}>
          <summary>Nowa lista zainteresowania</summary>
          <p>
            Użyj osobnej kampanii dla tej oferty. Lista obejmie również jej
            wcześniejsze zapytania. Nie wysyłamy wiadomości ani nie przyjmujemy
            zamówień.
          </p>
          <form
            onsubmit={(e) => {
              e.preventDefault();
              create();
            }}
          >
            <fieldset disabled={busy}>
              <label
                >Kampania<select
                  value={newTag}
                  onchange={(e) => choose(e.currentTarget.value)}
                  required
                >
                  {#each free as c}<option value={c.tag}>{c.slug}</option
                    >{/each}
                </select></label
              >
              <label
                >Oferta<select
                  bind:value={kind}
                  disabled={candidate?.affiliate}
                  onchange={() => (disclosed = false)}
                >
                  {#each Object.entries(kinds) as [key, label]}<option
                      value={key}>{label}</option
                    >{/each}
                </select></label
              >
              <label
                >Cel zakwalifikowanych zapytań<input
                  type="number"
                  min="1"
                  max="100000"
                  required
                  bind:value={target}
                /></label
              >
              <label
                >Realizacja całego celu (min)<input
                  type="number"
                  min="1"
                  max="1000000"
                  required
                  bind:value={minutes}
                /></label
              >
            </fieldset>
            {#if kind === "affiliate"}
              <label class="check"
                ><input
                  type="checkbox"
                  required
                  bind:checked={disclosed}
                />Oznaczę link jako reklamę i podam informację o prowizji.
                Oznaczenie pozostanie przy kampanii po odłączeniu listy.</label
              >
            {/if}
            <button
              class="primary"
              disabled={busy ||
                !candidate ||
                (kind === "affiliate" && !disclosed)}>Utwórz listę</button
            >
          </form>
        </details>
      {/if}
    {/if}
  {/if}
</section>

<style>
  section {
    max-width: 930px;
    margin: auto;
    overflow-wrap: anywhere;
  }
  article,
  details,
  aside {
    background: #fffefa;
    border: 1px solid var(--line);
    border-radius: 14px;
    padding: 18px;
    margin: 12px 0;
  }
  aside {
    background: #efeee5;
  }
  summary {
    cursor: pointer;
    font-weight: 600;
  }
  .line,
  .entry {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: center;
    gap: 12px;
  }
  .entry {
    border-top: 1px solid var(--line);
    padding: 12px 0;
  }
  .comparison {
    display: grid;
    grid-template-columns: 1.6fr repeat(3, 1fr);
    gap: 16px;
    margin-bottom: 12px;
    color: var(--sub);
    font-size: 14px;
  }
  strong,
  h2 {
    display: block;
    color: var(--green);
    margin-top: 5px;
    font-size: 21px;
  }
  progress {
    width: 100%;
    height: 8px;
    accent-color: var(--green);
  }
  span {
    font-size: 14px;
    color: var(--sub);
    margin-right: 12px;
  }
  span.ok {
    color: var(--green);
    font-weight: 600;
  }
  fieldset {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(240px, 100%), 1fr));
    gap: 16px;
    border: 0;
    margin: 0;
    padding: 0 0 16px;
    min-width: 0;
  }
  label {
    display: grid;
    gap: 6px;
    min-width: 0;
  }
  label.check {
    display: flex;
    margin-bottom: 16px;
    align-items: center;
    gap: 10px;
  }
  input,
  select {
    min-width: 0;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: white;
    padding: 10px;
    font: inherit;
    font-size: 16px;
  }
  input[type="checkbox"] {
    min-width: 20px;
    height: 20px;
    accent-color: var(--green);
  }
  .url {
    user-select: all;
    font-size: 14px;
  }
  @media (max-width: 680px) {
    .comparison {
      grid-template-columns: 1fr 1fr;
    }
    .entry {
      display: grid;
      gap: 4px;
    }
    code {
      font-size: 12px;
    }
  }
</style>
