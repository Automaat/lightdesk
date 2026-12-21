<script lang="ts">
  import { onMount, tick } from "svelte";
  import { request } from "./request";
  import {
    formats,
    stages,
    localDay,
    shift,
    monday,
    planned,
    cover,
    kindName,
    num,
    proposeWeek,
    type Board,
    type Draft,
    type Entry,
    type Kind,
    type HistoryItem,
  } from "./content";
  import ContentInsights from "./ContentInsights.svelte";
  import ReelOutcomes from "./ReelOutcomes.svelte";
  import DraftEditor from "./DraftEditor.svelte";

  let {
    connected,
    prepared,
    openPlan,
  }: {
    connected: boolean;
    prepared: string;
    openPlan: (date: string) => void;
  } = $props();
  type PlannedCard = {
    date: string;
    slot: {
      pillar: string;
      proposal?: { time: string; format: Kind; accepted: boolean };
    };
  };
  let calendar = $state<PlannedCard[]>([]);
  $effect(() => {
    const date = week;
    void prepared;
    let active = true;
    calendar = [];
    request("/api/archive")
      .then(async ({ trips }) => {
        if (!active || !trips.length) return;
        const plan = await request("/api/plan/" + date);
        if (active)
          calendar = plan.cards.filter(
            (card: PlannedCard) => card.slot.proposal,
          );
      })
      .catch(() => {
        if (active) notice = "Nie udało się odczytać planu tygodnia.";
      });
    return () => {
      active = false;
    };
  });
  const today = localDay(new Date());
  let week = $state(monday(today)),
    data = $state<Board>(),
    busy = $state(false),
    error = $state(""),
    notice = $state("");
  let current = $state(false),
    view = $state("calendar");
  let editor = $state<{ value: Draft; existing?: Entry }>(),
    proposals = $state<Draft[]>([]);
  let detail = $state<HistoryItem>(),
    preview = $state<HTMLDialogElement>();
  const days = $derived(Array.from({ length: 7 }, (_, i) => shift(week, i)));
  const entries = $derived(
    data?.drafts.filter((d) => days.includes(d.day)) ?? [],
  );
  const grid = $derived(
    data
      ? [
          ...(current ? [] : planned(data.drafts, today, days[6])),
          ...data.history,
        ].slice(0, 12)
      : [],
  );
  const nextDay = $derived(
    days.find((day) => day >= today && !entries.some((e) => e.day === day)) ??
      days.find((day) => day >= today) ??
      days[0],
  );
  const fmt = (day: string) =>
    new Date(day + "T12:00:00").toLocaleDateString("pl-PL", {
      day: "numeric",
      month: "short",
    });
  function navigate(to: string) {
    week = monday(to);
    proposals = [];
    notice = "";
  }
  async function load(refresh = false) {
    busy = true;
    error = notice = "";
    try {
      if (refresh) {
        const result = await request("/api/content/covers", {});
        notice =
          "Pobrane okładki · " + result.updated + " z " + result.requested;
      }
      data = await request("/api/content");
      proposals = [];
    } catch (e) {
      error = e instanceof Error ? e.message : "Błąd odczytu.";
    } finally {
      busy = false;
    }
  }
  onMount(() => {
    void load();
  });

  async function save(change: object, day?: string) {
    await request("/api/content", change);
    editor = undefined;
    if (day) {
      navigate(day);
      view = "calendar";
      current = false;
    }
    proposals = [];
    await load();
    notice = "Zapisano lokalnie. Kolejka publikacji bez zmian.";
  }
  async function commitWeek() {
    busy = true;
    error = "";
    try {
      await save({ action: "add", drafts: proposals });
    } catch (e) {
      error = e instanceof Error ? e.message : "Błąd zapisu.";
    } finally {
      busy = false;
    }
  }
  function create(day: string, ref?: HistoryItem) {
    const used = new Set(
      entries.filter((e) => e.day === day).map((e) => e.slot),
    );
    for (const card of calendar)
      if (card.date === day && card.slot.proposal)
        used.add(card.slot.proposal.time);
    const slot =
      ["18:00", "12:00", "09:00", "20:00"].find((x) => !used.has(x)) ?? "17:00";
    editor = {
      value: {
        day,
        slot,
        kind: ref?.kind === "video" ? "reel" : (ref?.kind ?? "reel"),
        title: ref?.title.slice(0, 120) ?? "",
        caption: "",
        stage: "draft",
        source: ref?.id ?? null,
      },
    };
  }
  function edit(entry: Entry) {
    const { day, slot, kind, title, caption, stage, source } = entry;
    editor = {
      existing: entry,
      value: { day, slot, kind, title, caption, stage, source },
    };
  }
  async function open(item: HistoryItem | Entry) {
    if ("at" in item) {
      detail = item;
      await tick();
      preview?.showModal();
    } else edit(item);
  }
  function suggest() {
    if (!data) return;
    const target = days[6] <= today ? shift(monday(today), 7) : week;
    navigate(target);
    proposals = proposeWeek(
      data,
      target,
      today,
      calendar.map((c) => c.date),
    );
    if (!proposals.length) notice = "Brak wolnych dni. Wybierz inny tydzień.";
  }
</script>

<section aria-label="Redakcja Instagrama">
  <div class="tools">
    <div class="switch">
      <button
        aria-pressed={view === "calendar"}
        onclick={() => (view = "calendar")}>Kalendarz</button
      >
      <button
        aria-pressed={view === "insights"}
        onclick={() => (view = "insights")}>Analiza treści</button
      >
      <button aria-pressed={view === "reels"} onclick={() => (view = "reels")}
        >Wyniki rolek</button
      >
    </div>
    <div class="tools">
      <button disabled={busy} onclick={() => load()}>Odśwież</button>
      <button
        class="primary"
        disabled={!data || busy}
        onclick={() => create(nextDay)}>+ Nowy szkic</button
      >
    </div>
  </div>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if busy || notice}<p role="status">{busy ? "Wczytuję…" : notice}</p>{/if}
  {#if data}
    {#if view === "reels"}
      {#key data}<ReelOutcomes />{/key}
    {:else if view === "insights"}
      <ContentInsights board={data} pick={(p) => create(nextDay, p)} />
    {:else}
      <div class="layout">
        <section class="sheet">
          <div class="tools">
            <h2>{fmt(week)} – {fmt(days[6])} {days[6].slice(0, 4)}</h2>
            <div class="arrows">
              <button
                aria-label="Poprzedni tydzień"
                onclick={() => navigate(shift(week, -7))}>←</button
              >
              <button onclick={() => navigate(today)}>Dziś</button>
              <button
                aria-label="Następny tydzień"
                onclick={() => navigate(shift(week, 7))}>→</button
              >
            </div>
          </div>
          <div class="tools plan">
            <span
              >{entries.length} w kalendarzu · {entries.filter(
                (e) => e.stage === "ready",
              ).length} gotowych</span
            >
            <button disabled={busy} onclick={suggest}>Zaproponuj tydzień</button
            >
          </div>
          {#each days as day}
            {@const dayItems = entries.filter((d) => d.day === day)}
            <div class="date" class:today={day === today}>
              <div>
                <small
                  >{new Date(day + "T12:00:00").toLocaleDateString("pl-PL", {
                    weekday: "short",
                  })}</small
                ><b>{Number(day.slice(8))}</b>
              </div>
              <div class="events">
                {#each dayItems as entry}
                  {@const image = cover(entry, data.history)}
                  <button
                    class="event"
                    disabled={busy}
                    onclick={() => edit(entry)}
                  >
                    {#if image}<img src={image} alt="" />{/if}
                    <span
                      ><span class="meta"
                        >{entry.slot} · {kindName(entry.kind)} · {stages[
                          entry.stage
                        ]}</span
                      ><strong>{entry.title}</strong></span
                    >
                  </button>
                {/each}
                {#each calendar.filter((c) => c.date === day) as card}
                  {#if card.slot.proposal}
                    {@const p = card.slot.proposal}
                    <button
                      class="event"
                      disabled={busy}
                      onclick={() => openPlan(week)}
                    >
                      <span
                        ><span class="meta"
                          >{p.time} · {formats[p.format]} · Plan tygodnia</span
                        >
                        <strong
                          >{card.slot.pillar} · {p.accepted
                            ? "Do przygotowania"
                            : "Do oceny"}</strong
                        ></span
                      >
                    </button>
                  {/if}
                {/each}
                {#each proposals.filter((p) => p.day === day) as d}
                  <div class="proposal">
                    <span class="meta"
                      >{d.slot} · {formats[d.kind]} · Propozycja</span
                    ><strong>{d.title}</strong>
                  </div>
                {/each}
                {#if !dayItems.length && !calendar.some((c) => c.date === day) && !proposals.some((p) => p.day === day)}
                  <button class="empty" onclick={() => create(day)}
                    >Dodaj szkic</button
                  >
                {/if}
              </div>
              <button
                class="plus"
                aria-label={"Dodaj wpis " + day}
                onclick={() => create(day)}>+</button
              >
            </div>
          {/each}
          {#if proposals.length}
            <p class="foot">
              Sugestie zajmują wolne dni. Godziny są robocze, a okładki z
              wcześniejszych postów służą jako inspiracja.
            </p>
            <div class="tools actions">
              <button onclick={() => (proposals = [])}>Odrzuć propozycje</button
              ><button class="primary" disabled={busy} onclick={commitWeek}
                >Zapisz szkice ({proposals.length})</button
              >
            </div>
          {/if}
          <p class="foot">
            Godziny lokalne. Ten kalendarz służy do planowania. Nie publikuje na
            Instagramie.
          </p>
        </section>
        <section class="sheet feed">
          <div class="tools">
            <h2>Podgląd profilu</h2>
            <div class="switch">
              <button aria-pressed={current} onclick={() => (current = true)}
                >Teraz</button
              >
              <button aria-pressed={!current} onclick={() => (current = false)}
                >Po zmianach</button
              >
            </div>
          </div>
          <p class="foot">
            {current || days[6] < today
              ? "Ostatnie publikacje z historii."
              : "Szkice od dziś do " +
                fmt(days[6]) +
                " i ostatnie publikacje. Bez relacji."}
          </p>
          <div class="grid">
            {#each grid as item}
              {@const src = cover(item, data.history)}
              <button
                class:draft={!("at" in item)}
                title={item.title}
                aria-label={kindName(item.kind) + " · " + item.title}
                onclick={() => open(item)}
              >
                {#if src}<img alt="" {src} />{:else}<span class="placeholder"
                    >{item.title}</span
                  >{/if}
                <span class="badge">{kindName(item.kind)}</span>
                {#if !("at" in item)}<span class="when"
                    >{fmt(item.day)}{!item.cover && src ? " · wzór" : ""}</span
                  >{/if}
              </button>
            {:else}<p>
                Dodaj pierwszy szkic lub pobierz historię Instagrama.
              </p>{/each}
          </div>
          <p class="foot">
            Symulacja chronologiczna bez przypięć i ręcznych zmian układu.
            Kliknij kafelek, aby zobaczyć post lub edytować szkic.
          </p>
          {#if connected && data.history.length}<button
              class="fetch"
              disabled={busy}
              onclick={() => load(true)}>Pobierz okładki z Instagrama</button
            >{/if}
        </section>
      </div>
    {/if}
    {#if editor}<DraftEditor
        {...editor}
        {save}
        history={data.history}
        close={() => (editor = undefined)}
      />{/if}
    {#if detail}
      {@const src = cover(detail, data.history)}
      <dialog
        bind:this={preview}
        onclose={() => (detail = undefined)}
        aria-label="Publikacja na Instagramie"
      >
        {#if src}<img class="large" {src} alt="Okładka publikacji" />{/if}
        <small
          >{kindName(detail.kind)} · {new Date(detail.at).toLocaleDateString(
            "pl-PL",
          )}</small
        >
        <p>{detail.title}</p>
        <p>
          Zasięg {num(detail.reach)} · Zapisania {num(detail.saves)} · Udostępnienia
          {num(detail.shares)}{detail.skip !== null
            ? " · Pominięcia " + num(detail.skip) + "%"
            : ""}
        </p>
        <div class="tools">
          <button onclick={() => preview?.close()}>Zamknij</button><button
            class="primary"
            onclick={() => {
              create(nextDay, detail);
              preview?.close();
            }}>Użyj jako inspiracji</button
          >
        </div>
      </dialog>
    {/if}
  {/if}
</section>

<style>
  .layout {
    display: grid;
    grid-template-columns: 1.2fr 1fr;
    gap: 20px;
    align-items: start;
    margin: 20px 0;
  }
  .sheet,
  dialog {
    min-width: 0;
    background: #fffefa;
    border: 1px solid var(--line);
    border-radius: 16px;
    padding: 22px;
    color: inherit;
  }
  .tools,
  .arrows,
  .switch,
  .event {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .tools {
    justify-content: space-between;
    flex-wrap: wrap;
  }
  .switch {
    flex-wrap: wrap;
    background: #e8ebe4;
    border-radius: 10px;
    padding: 3px;
    gap: 1px;
  }
  .switch button,
  .arrows button,
  .plan button,
  .fetch {
    padding: 7px 10px;
    font-size: 13px;
  }
  .switch button {
    border: 0;
  }
  .switch [aria-pressed="true"] {
    color: white;
    background: var(--green);
  }
  .plan {
    font-size: 13px;
    color: var(--sub);
    margin: 16px 0;
  }
  .date {
    display: grid;
    grid-template-columns: 50px 1fr auto;
    align-items: center;
    gap: 10px;
    min-height: 77px;
    border-top: 1px solid var(--line);
    padding: 9px 0;
  }
  .date b {
    font-size: 24px;
    margin: 0;
  }
  .today b,
  .today small {
    color: #a44920;
  }
  .events {
    display: grid;
    gap: 5px;
    min-width: 0;
  }
  .empty,
  .plus {
    color: #718379;
    font-weight: 400;
    border: 0;
    text-align: left;
    padding: 8px;
    font-size: 13px;
  }
  .plus {
    font-size: 21px;
  }
  .event,
  .proposal {
    width: 100%;
    text-align: left;
    padding: 8px 10px;
    border: 0;
    background: #e6eee6;
    border-radius: 8px;
    font-size: 14px;
    overflow-wrap: anywhere;
  }
  .event img {
    width: 38px;
    height: 48px;
    object-fit: cover;
    border-radius: 4px;
  }
  .event strong,
  .proposal strong {
    display: block;
    font-weight: 550;
    line-height: 1.35;
  }
  .proposal {
    background: #fff1d4;
  }
  .meta {
    display: block;
    font-size: 12px;
    color: var(--sub);
    font-weight: 400;
  }
  .actions,
  .fetch {
    margin-top: 12px;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 3px;
    margin-top: 16px;
  }
  .grid p {
    grid-column: 1/-1;
  }
  .grid button {
    position: relative;
    overflow: hidden;
    padding: 0;
    aspect-ratio: 3/4;
    border: 0;
    border-radius: 2px;
    background: #dfe9df;
  }
  .grid button:nth-child(3n + 2) {
    background: #eee3cf;
  }
  .grid button:nth-child(3n) {
    background: #dce5eb;
  }
  .grid img {
    height: 100%;
    width: 100%;
    object-fit: cover;
    display: block;
  }
  .grid button:hover img {
    opacity: 0.83;
  }
  .grid button.draft:after {
    content: "";
    position: absolute;
    inset: 0;
    border: 3px solid #e8b459;
  }
  .badge,
  .when {
    position: absolute;
    background: #132a23cd;
    color: white;
    font-size: 11px;
    line-height: 1.3;
    padding: 3px 6px;
    border-radius: 4px;
    top: 6px;
    right: 6px;
  }
  .when {
    top: auto;
    bottom: 6px;
    left: 6px;
    right: auto;
    background: #ffe4ae;
    color: #34402d;
  }
  .placeholder {
    font-family: Georgia, serif;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    overflow: hidden;
    overflow-wrap: anywhere;
    margin: 6px;
    line-height: 1.2;
    font-size: clamp(13px, 1.3vw, 18px);
  }
  dialog {
    width: min(94vw, 440px);
    overflow-wrap: anywhere;
  }
  dialog::backdrop {
    background: #0b211e85;
  }
  .large {
    display: block;
    width: 100%;
    max-height: 42vh;
    object-fit: contain;
    margin-bottom: 16px;
  }
  @media (max-width: 850px) {
    .layout {
      grid-template-columns: 1fr;
    }
    .sheet {
      padding: 15px;
    }
    .date {
      grid-template-columns: 38px 1fr auto;
      gap: 5px;
    }
  }
</style>
