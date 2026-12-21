<script lang="ts">
  import Channels from "./Channels.svelte";
  import { onMount, tick } from "svelte";
  import { phases, type Publications } from "./publications.svelte";
  const labels = {
    pending: "Do sprawdzenia",
    approve: "Zaakceptowano",
    reject: "Odrzucono",
    defer: "Na później",
    changed: "Akceptacja cofnięta",
  };
  const channels = {
    feed: "Aktualności · 4:5",
    stories: "Relacja · 9:16",
    reels: "Rolka · 9:16",
  };
  type Card = {
    date: string;
    brief: string;
    reason?: string;
    slot: {
      proposal?: { time: string };
      day: number;
      pillar: string;
      language: string;
      asset: string;
      revision: string;
      trip: string;
    };
  };
  type Item = {
    day: number;
    plan: string;
    expected: string;
    creative: string | null;
    audio: "music" | "silent" | null;
    intact: boolean;
    channel: keyof typeof channels | null;
    text: { hook: string; caption: string; cta: string; alt: string[] } | null;
    count: number;
    ready: boolean;
    copyApproved: boolean;
    state: keyof typeof labels;
    at: string | null;
  };
  type Board = { account: string | null; cards: Item[] };
  let {
    week,
    version,
    cards,
    edit,
    busy = $bindable(),
    refreshResults,
    elapsed = $bindable(),
    queue,
  }: {
    week: string;
    version: string;
    cards: Card[];
    edit: (d: number) => void;
    busy: boolean;
    refreshResults: () => void;
    elapsed: Record<string, number>;
    queue: Publications;
  } = $props();
  let view = $state("Kalendarz"),
    data = $state<Board>(),
    error = $state(""),
    message = $state("");
  let times = $state<Record<number, string>>({});
  onMount(() => {
    for (const { slot } of cards) {
      if (slot.proposal) times[slot.day] = slot.proposal.time;
    }
  });
  const pad = (n: number) => String(n).padStart(2, "0");
  const date = (d: Date) =>
    [d.getFullYear(), pad(d.getMonth() + 1), pad(d.getDate())].join("-");
  const pretty = (s: string) =>
    new Date(s).toLocaleDateString("pl-PL", {
      timeZone: "UTC",
      weekday: "long",
      month: "short",
      day: "numeric",
    });
  let today = $state(date(new Date()));
  let seconds = $derived(elapsed[version] ?? 0);
  let rows = $derived(
    cards
      .flatMap((card) => {
        const item = data?.cards.find((i) => i.day === card.slot.day);
        return item ? [{ card, item }] : [];
      })
      .sort((a, b) => a.item.day - b.item.day),
  );
  let pending = $derived(
    rows.filter(({ item }) => ["pending", "changed"].includes(item.state))
      .length,
  );
  let visible = $derived(
    rows.filter(({ card, item }) =>
      view === "Dziś"
        ? card.date === today
        : view === "Pomysły"
          ? item.state === "defer" || (!item.ready && item.state !== "reject")
          : true,
    ),
  );
  let status: HTMLParagraphElement;
  function stamp(day: string, time: string) {
    const d = new Date(day + "T" + time + ":00");
    if (
      date(d) !== day ||
      pad(d.getHours()) + ":" + pad(d.getMinutes()) !== time
    )
      return "";
    const m = -d.getTimezoneOffset();
    return (
      day +
      "T" +
      time +
      ":00" +
      (m < 0 ? "-" : "+") +
      pad(Math.floor(Math.abs(m) / 60)) +
      ":" +
      pad(Math.abs(m) % 60)
    );
  }
  async function load(
    change?: {
      day: number;
      action: string;
      expected: string;
      at: string | null;
    },
    feedback = "",
  ) {
    if (busy) return;
    busy = true;
    error = message = "";
    const url = "/api/plan/" + week + "/review";
    try {
      if (change) {
        const result = await fetch(url, {
          method: "POST",
          headers: { "X-Lightdesk": "1", "Content-Type": "application/json" },
          body: JSON.stringify(change),
        });
        if (!result.ok) throw Error(await result.text());
      }
      const res = await fetch(url);
      if (!res.ok) throw Error(await res.text());
      const next: Board = await res.json();
      if (
        next.cards.some((i) => i.plan !== version) ||
        next.cards.length !== cards.length
      )
        throw Error("Plan zmienił się. Odśwież tydzień.");
      data = next;
      message = feedback;
    } catch (e) {
      data = undefined;
      error =
        (e instanceof Error && e.message) ||
        "Odśwież tydzień i sprawdź zapisane decyzje.";
    } finally {
      busy = false;
      if (change) {
        await tick();
        const target = document.getElementById("post-review-" + change.day);
        (target ?? status)?.focus({ preventScroll: !!target });
      }
    }
  }
  async function download(expected: string) {
    if (busy) return;
    busy = true;
    error = message = "";
    try {
      const result = await fetch("/api/plan/" + week + "/manual", {
        method: "POST",
        headers: { "X-Lightdesk": "1", "Content-Type": "application/json" },
        body: JSON.stringify({ action: "export", expected }),
      });
      if (!result.ok) throw Error(await result.text());
      const a = document.createElement("a");
      a.href = URL.createObjectURL(await result.blob());
      a.download = "lightdesk-instagram.zip";
      a.click();
      setTimeout(() => URL.revokeObjectURL(a.href), 30000);
      message =
        "Pobrano paczkę. Po publikacji potwierdź post w sekcji Wyniki tygodnia.";
      refreshResults();
    } catch (e) {
      error = e instanceof Error ? e.message : "Nie udało się pobrać paczki.";
    } finally {
      busy = false;
    }
  }
  function decide(
    card: Card,
    item: Item,
    action: "approve" | "defer" | "reject" | "reset",
  ) {
    const at =
      action === "approve" ? stamp(card.date, times[item.day] ?? "") : null;
    if (action === "approve" && (!at || new Date(at).getTime() <= Date.now())) {
      error = "Wybierz przyszłą godzinę w dniu publikacji.";
      status?.scrollIntoView({ block: "center" });
      return;
    }
    void load(
      { day: item.day, expected: item.expected, action, at },
      pretty(card.date) +
        " · " +
        (action === "reset" ? "Przywrócono do przeglądu" : labels[action]),
    );
  }
  onMount(() => {
    void load();
    const id = setInterval(() => {
      today = date(new Date());
      if (!document.hidden && document.hasFocus() && pending && !busy)
        elapsed[version] = seconds + 1;
    }, 1000);
    return () => clearInterval(id);
  });
</script>

<section aria-label="Przegląd postów">
  <div class="line summary">
    <strong
      >{data
        ? rows.length - pending + " z " + rows.length + " decyzji"
        : "Przegląd tygodnia"}</strong
    >
    <span role="timer"
      >Czas przeglądu · {pad(Math.floor(seconds / 60))}:{pad(seconds % 60)} · cel
      10–15 min</span
    >
  </div>
  <p class="foot">
    Akceptacja zapisuje wybór. Publikacja wymaga osobnego zaplanowania.
  </p>
  {#if data}
    {#if data.account}<p>Konto Instagram · {data.account}</p>
    {:else}<p class="banner">
        Połącz konto lub zaimportuj własne statystyki, aby zaakceptować posty.
      </p>{/if}
  {/if}
  <nav class="line" aria-label="Filtr przeglądu">
    {#each ["Dziś", "Kalendarz", "Pomysły"] as title}
      <button aria-pressed={view === title} onclick={() => (view = title)}
        >{title}</button
      >
    {/each}
  </nav>
  <p tabindex="-1" bind:this={status} role="status">
    {busy ? "Aktualizuję przegląd…" : message}
  </p>
  {#if error}<p role="alert" class="error">{error}</p>{/if}
  {#if data}
    {#each visible as { card, item } (item.day)}
      {@const slot = card.slot}
      {@const base = "/api/plan/" + week + "/renders/" + item.creative + "/"}
      {@const time = stamp(card.date, times[item.day] ?? "")}
      <article
        id={"post-review-" + item.day}
        tabindex="-1"
        aria-label={pretty(card.date) + " · " + slot.pillar}
      >
        <div class="line summary">
          <small>{pretty(card.date)} · {slot.language.toUpperCase()}</small>
          <strong class:changed={item.state === "changed"}
            >{labels[item.state]}</strong
          >
        </div>
        <div class="content">
          <div>
            {#if !item.creative}
              <img
                src={"/api/archive/" +
                  slot.trip +
                  "/preview/" +
                  slot.asset +
                  "/" +
                  slot.revision}
                alt={"Planowany kadr #" + slot.asset}
              />
            {:else if item.channel === "feed"}
              <div class="slides">
                {#each Array(item.count) as _, i}
                  <a
                    href={base + "portrait-" + (i + 1) + ".jpg"}
                    target="_blank"
                    rel="noreferrer"
                  >
                    <img
                      loading="lazy"
                      src={base + "portrait-" + (i + 1) + ".jpg"}
                      alt={item.text?.alt[i] || "Slajd " + (i + 1)}
                    />
                  </a>
                {/each}
              </div>
            {:else}
              <video
                playsinline
                muted={item.audio !== "music"}
                controls
                preload="none"
                aria-label={"Film końcowy · " + slot.pillar}
                poster={base + "cover.jpg"}
                src={base + "final.mp4"}
              ></video>
            {/if}
          </div>
          <div>
            <h2>{slot.pillar} {slot.proposal?.time ?? ""}</h2>
            {#if card.reason}<p>{card.reason}</p>{/if}
            {#if !item.creative}<p class="foot">Przygotuj i wybierz wariant.</p>
            {:else if !item.intact}<p class="error">
                Pliki uległy zmianie. Przygotuj inny wariant.
              </p>
            {:else if item.audio}<p>
                Film końcowy · {item.audio === "music"
                  ? "zweryfikowana muzyka"
                  : "świadoma cisza"}
              </p>{/if}
            <strong
              >{item.channel
                ? channels[item.channel]
                : "Wybierz wariant"}{item.count > 1
                ? " · " + item.count + " kadrów"
                : ""}</strong
            >
            {#if item.text}
              <p lang={slot.language} class="caption">
                {[item.text.hook, item.text.caption, item.text.cta]
                  .filter((s) => s.trim())
                  .join("\n\n")}
              </p>
              <details>
                <summary>Opisy alternatywne</summary>
                <ol lang={slot.language}>
                  {#each item.text.alt as alt}<li>
                      {alt || "Brak opisu"}
                    </li>{/each}
                </ol>
              </details>
            {:else}<p>{card.brief}</p>{/if}
            {#if !item.copyApproved}<p class="foot">
                Zatwierdź tekst w języku planu.
              </p>{/if}
          </div>
        </div>
        <div class="line">
          {#if item.state === "approve" && item.at}
            <strong>{item.at.slice(11, 16)} · UTC{item.at.slice(19)}</strong>
            <button disabled={busy} onclick={() => decide(card, item, "reset")}
              >Cofnij akceptację</button
            >
          {:else if item.state === "reject" || item.state === "defer"}
            <button disabled={busy} onclick={() => decide(card, item, "reset")}
              >Przywróć</button
            >
          {:else}
            {#if item.ready && card.date >= today}
              <label
                >Godzina {time ? "UTC" + time.slice(19) : "lokalna"}
                <input
                  type="time"
                  aria-label={"Godzina · " + pretty(card.date)}
                  disabled={busy}
                  bind:value={times[item.day]}
                />
              </label>
              <button
                class="primary"
                disabled={busy || !time}
                onclick={() => decide(card, item, "approve")}>Akceptuj</button
              >
            {:else if card.date < today}<span
                >Termin minął. Zmień dzień w planie.</span
              >{/if}
            <button disabled={busy} onclick={() => decide(card, item, "defer")}
              >Na później</button
            >
            <button disabled={busy} onclick={() => decide(card, item, "reject")}
              >Odrzuć</button
            >
          {/if}
          <button disabled={busy} onclick={() => edit(item.day)}>Edytuj</button>
        </div>
        {#if item.state === "approve" && item.at && item.text && item.channel}
          {@const entries =
            queue.data?.jobs.filter((j) => j.approval === item.expected) ?? []}
          {@const localTime =
            item.at.slice(0, 16).replace("T", " ") + " UTC" + item.at.slice(19)}
          <div class="handoff">
            <button disabled={busy} onclick={() => download(item.expected)}
              >Pobierz do publikacji ręcznej · ZIP</button
            >
            <p class="foot">
              Paczka blokuje automatyczną wysyłkę tego wpisu. Po publikacji
              potwierdź post w wynikach tygodnia.
            </p>
          </div>
          {#key item.expected}
            <Channels
              {week}
              {base}
              expected={item.expected}
              text={item.text}
              feed={item.channel === "feed"}
            />
          {/key}
          {#each entries as job}
            <p role="status">
              {job.live ? "Instagram" : "Symulacja"} · {phases[job.phase]}
            </p>
          {/each}
          {#if queue.data && !queue.data.paused && Date.parse(item.at) > Date.now()}
            <div class="line">
              {#if !entries.some((j) => !j.live)}
                <button
                  disabled={busy || queue.busy}
                  onclick={() => queue.schedule(week, item.expected, false, "")}
                  >Zaplanuj symulację</button
                >
              {/if}
              {#if queue.data.live && !entries.some((j) => j.live)}
                <button
                  disabled={busy || queue.busy}
                  onclick={() =>
                    queue.schedule(
                      week,
                      item.expected,
                      true,
                      "Konto " +
                        data?.account +
                        " · " +
                        localTime +
                        " · " +
                        slot.pillar,
                    )}>Zaplanuj na Instagramie</button
                >
              {/if}
            </div>
          {/if}
          {#if item.channel === "stories"}<p class="foot">
              Relacja wymaga konta firmowego. API wyśle wyłącznie film bez
              tekstu i naklejek.
            </p>
          {:else if item.channel === "reels"}<p class="foot">
              Rolka zawiera film końcowy, okładkę i podpis. Opisy alternatywne
              pozostaną lokalne.
            </p>{/if}
          {#if entries.some( (j) => ["blocked", "cancelled"].includes(j.phase) )}<p
              class="foot"
            >
              Ponowne zaplanowanie wymaga cofnięcia akceptacji i nowej decyzji.
            </p>{/if}
          {#if queue.error}<p class="error">{queue.error}</p>{/if}
        {/if}
      </article>
    {:else}
      <p class="banner">
        {view === "Dziś"
          ? "Brak postów na dziś w tym planie. Sprawdź bieżący tydzień."
          : "Nie ma odłożonych ani niegotowych postów."}
      </p>
    {/each}
  {/if}
</section>

<style>
  .handoff {
    margin: 12px 0;
    border-top: 1px solid var(--line);
  }
  section {
    overflow-wrap: anywhere;
  }
  article {
    background: #fffefa;
    border: 1px solid var(--line);
    border-radius: 16px;
    padding: 18px;
    margin: 12px 0;
  }
  .line {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    align-items: center;
    margin-top: 12px;
  }
  .summary {
    justify-content: space-between;
    margin: 0 0 8px;
  }
  .summary span,
  .summary strong {
    font-size: 14px;
  }
  .content {
    display: grid;
    grid-template-columns: minmax(0, 170px) minmax(0, 1fr);
    gap: 18px;
    margin: 14px 0;
  }
  .slides {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 4px;
  }
  .slides a:only-child {
    grid-column: span 2;
  }
  img,
  video {
    display: block;
    width: 100%;
    border-radius: 8px;
    max-height: 300px;
    object-fit: contain;
  }
  .caption {
    white-space: pre-wrap;
    margin: 10px 0;
  }
  summary {
    cursor: pointer;
    min-height: 40px;
    padding-top: 8px;
  }
  label {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 14px;
    flex-wrap: wrap;
  }
  input {
    font: inherit;
    font-size: 16px;
    border: 1px solid var(--line);
    padding: 8px;
    min-height: 44px;
    background: white;
    border-radius: 8px;
    color: inherit;
  }
  button {
    min-height: 44px;
  }
  button[aria-pressed="true"] {
    background: #e2ece4;
    border-color: #759582;
  }
  .changed {
    color: #953818;
  }
  :focus-visible {
    outline: 3px solid #287255;
    outline-offset: 3px;
  }
  @media (max-width: 540px) {
    article {
      padding: 12px;
    }
    .content {
      grid-template-columns: minmax(0, 1fr);
      gap: 10px;
    }
    .slides {
      grid-template-columns: repeat(3, minmax(0, 1fr));
    }
    .slides a:only-child {
      grid-column: span 3;
    }
    img,
    video {
      max-height: 220px;
    }
    button {
      font-size: 14px;
      padding: 9px;
    }
  }
</style>
