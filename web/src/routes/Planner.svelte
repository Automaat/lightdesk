<script lang="ts">
  import { onMount, tick } from "svelte";
  import {
    formats as postFormats,
    type Kind,
    monday,
    localDay,
  } from "./content";
  import { request } from "./request";
  import { factors, metrics, formats, format, type Hint } from "./experiments";
  import Creative from "./Creative.svelte";
  import CopyEditor from "./CopyEditor.svelte";
  import Results from "./Results.svelte";
  let results = $state<Results>();
  import PublicationQueue from "./PublicationQueue.svelte";
  import { Publications } from "./publications.svelte";
  const queue = new Publications();
  import PostReview from "./PostReview.svelte";
  let reviewing = $state(false),
    deciding = $state(false),
    currentWeek = $state("");
  let elapsed = $state<Record<string, number>>({});
  async function editPost(day: number) {
    reviewing = false;
    await tick();
    const card = document.getElementById("plan-day-" + day);
    card?.focus({ preventScroll: true });
    card?.scrollIntoView({ block: "start" });
  }
  let picks = $state<Record<number, number>>({});
  const goals = {
    growth: "Zasięg",
    engagement: "Rozmowa",
    print: "Odbitki",
    licensing: "Licencje",
  };
  type Goal = keyof typeof goals;
  type Ref = { asset: string; trip: string; revision: string };
  type Choice = Ref & {
    topic: string;
    place: string;
    kind: string;
    ready: boolean;
    used: boolean;
    preview: boolean;
    uses: number;
    recently_planned: boolean;
    reasons: string[];
  };
  type Slot = Ref & {
    proposal?: { time: string; format: Kind; accepted: boolean };
    day: number;
    goal: Goal;
    pillar: string;
    language: string;
  };
  type Card = {
    reason?: string;
    preview: boolean;
    alternatives: { asset: string; reason: string }[];
    slot: Slot;
    date: string;
    brief: string;
    suggestion?: Hint;
    why: string[];
    warnings: string[];
    ready: boolean;
    kind: string | null;
  };
  type Plan = {
    version: string;
    cards: Card[];
    choices: Choice[];
    ready: boolean;
    approved: boolean;
    invalidated: boolean;
    fingerprint: string;
    settings: {
      count: number;
      goals: Goal[];
      pillars: string[];
      language: string;
    } | null;
  };
  let {
    week = $bindable(),
    review,
  }: { week: string; review: (a: Ref) => void } = $props();
  let data = $state<Plan>(),
    busy = $state(false),
    error = $state(""),
    connected = $state(false);
  let count = $state(4),
    language = $state("pl"),
    focus = $state(Object.keys(goals) as Goal[]),
    topics = $state(
      "Przygoda, Żeglarstwo, Krajobraz, Edukacja, Kulisy, Osobiste",
    );
  let picker: HTMLDialogElement,
    replacing = $state<Slot>(),
    search = $state(""),
    limit = $state(18);
  const days = [
    "Poniedziałek",
    "Wtorek",
    "Środa",
    "Czwartek",
    "Piątek",
    "Sobota",
    "Niedziela",
  ];
  const iso = (d: Date) => d.toISOString().slice(0, 10);
  function shift(date: string, n: number) {
    const d = new Date(date);
    d.setUTCDate(d.getUTCDate() + n);
    return iso(d);
  }
  const display = (s: string) =>
    new Date(s).toLocaleDateString("pl-PL", {
      timeZone: "UTC",
      day: "numeric",
      month: "short",
    });
  const preview = (a: Ref) =>
    "/api/archive/" + a.trip + "/preview/" + a.asset + "/" + a.revision;
  const kind = (k: string) =>
    k === "video"
      ? "Klip"
      : k === "lightroom"
        ? "Eksport Lightroom"
        : "Zdjęcie JPEG";
  let recommended = $derived(
    data?.cards.find((c) => c.slot.day === replacing?.day)?.alternatives ?? [],
  );
  const priority = (a: Choice) => {
    const index = recommended.findIndex((r) => r.asset === a.asset);
    return index < 0 ? recommended.length : index;
  };
  let alternatives = $derived(
    data?.choices
      .filter((a) => {
        const slot = replacing;
        if (
          !slot ||
          (slot.goal === "print" && a.kind === "video") ||
          data?.cards.some(
            (c) =>
              c.slot.revision === a.revision ||
              (c.slot.day !== slot.day && c.slot.asset === a.asset),
          )
        )
          return false;
        return [a.asset, a.topic, a.place, kind(a.kind), "#" + a.trip].some(
          (v) => v.toLowerCase().includes(search.trim().toLowerCase()),
        );
      })
      .sort((a, b) => priority(a) - priority(b)) ?? [],
  );
  async function rights(card: Card, target: "allowed" | "blocked") {
    const s = card.slot;
    const action =
      target === "allowed"
        ? "Potwierdzić prawa do użycia"
        : "Zablokować użycie";
    if (
      busy ||
      !card.kind ||
      !confirm(
        `${action} tylko tej wersji?\nWyjazd #${s.trip} · Kadr #${s.asset}\n${s.revision}\nDecyzja dotyczy całego archiwum. Nie uruchamia publikacji.`,
      )
    )
      return;
    busy = true;
    error = "";
    try {
      await request("/api/archive/" + s.trip + "/review", {
        action: "rights",
        asset: s.asset,
        revision: s.revision,
        expected: card.ready ? "allowed" : "unknown",
        target,
      });
    } catch (e) {
      error = e instanceof Error ? e.message : "Nie udało się zapisać decyzji.";
      data = undefined;
      return;
    } finally {
      busy = false;
    }
    await load(week);
  }
  async function load(date: string, change?: object) {
    if (busy) return;
    busy = true;
    error = "";
    if (week !== date) {
      data = undefined;
      week = date;
    }
    try {
      if (!change && date === monday(localDay(new Date()))) {
        try {
          await request("/api/plan/prepare", {});
        } catch {
          error =
            "Nie udało się przygotować propozycji. Pokazuję zapisany plan. Odśwież, aby ponowić próbę.";
        }
      }
      const res = await fetch(
        "/api/plan/" + week,
        change
          ? {
              method: "POST",
              headers: {
                "X-Lightdesk": "1",
                "Content-Type": "application/json",
              },
              body: JSON.stringify({ version: data?.version, change }),
            }
          : {},
      );
      if (!res.ok) {
        if (res.status === 409 || !change) data = undefined;
        throw Error((await res.text()) || "Nie udało się odczytać planu.");
      }
      const plan: Plan = await res.json();
      data = plan;
      if (!change && plan.settings) {
        count = plan.settings.count;
        language = plan.settings.language;
        focus = plan.settings.goals;
        topics = plan.settings.pillars.join(", ");
      }
    } catch (e) {
      error = e instanceof Error ? e.message : "Błąd połączenia.";
    } finally {
      busy = false;
    }
  }
  onMount(() => {
    currentWeek = monday(localDay(new Date()));
    if (!week) week = currentWeek;
    const boundary = setInterval(() => {
      const next = monday(localDay(new Date()));
      if (!busy && !deciding && next !== currentWeek) {
        const follow = week === currentWeek && !reviewing && !picker?.open;
        currentWeek = next;
        if (connected && follow) void load(next);
      }
    }, 60000);
    void fetch("/api/archive")
      .then(async (r) => {
        if (!r.ok) throw Error();
        connected = (await r.json()).trips.length > 0;
        if (connected) await load(week);
      })
      .catch(() => (error = "Nie udało się odczytać archiwum."));
    return () => clearInterval(boundary);
  });
  function generate() {
    if (
      data?.cards.length &&
      !confirm(
        "Zastąpić bieżący plan i jego zatwierdzenie nowymi propozycjami?",
      )
    )
      return;
    void load(week, {
      action: "generate",
      settings: {
        count,
        language,
        goals: focus,
        pillars: topics
          .split(",")
          .map((s) => s.trim())
          .filter(Boolean),
      },
    });
  }
  function edit(change: object) {
    if (
      !data?.approved ||
      confirm("Zmiana cofnie zatwierdzenie tego tygodnia. Zapisać?")
    )
      void load(week, change);
  }
  function approve() {
    if (
      data?.ready &&
      confirm(
        "Zatwierdzić cały plan do dalszej pracy? Nie uruchomi to publikacji.",
      )
    )
      void load(week, { action: "approve", fingerprint: data.fingerprint });
  }
</script>

<section aria-label="Planowanie tygodnia">
  {#if error}<p role="alert" class="error">{error}</p>{/if}
  {#if connected}
    <PublicationQueue {queue} />
    <div class="dates">
      <button
        disabled={busy || deciding}
        aria-label="Poprzedni tydzień"
        onclick={() => load(shift(week, -7))}>←</button
      >
      <strong
        >{display(week)} – {display(shift(week, 6))}
        {shift(week, 6).slice(0, 4)}</strong
      >
      <button
        disabled={busy || deciding}
        aria-label="Następny tydzień"
        onclick={() => load(shift(week, 7))}>→</button
      >
      {#if currentWeek !== week}<button
          disabled={busy || deciding}
          onclick={() => load(currentWeek)}>Bieżący tydzień</button
        >{/if}
      <button disabled={busy || deciding} onclick={() => load(week)}
        >Odśwież</button
      >
    </div>
    {#if busy}<p role="status">Aktualizuję tydzień…</p>{/if}
    {#if data}
      {@const plan = data}
      {#key week}
        <Results {week} bind:this={results} />
      {/key}
      {#if plan.cards.some((c) => c.slot.proposal)}
        <p class="banner">
          Propozycje na ten tydzień · godziny lokalne. Akceptacja dotyczy tylko
          przygotowania. Edycja wymaga ponownej akceptacji.
        </p>
      {:else if plan.version && !plan.cards.length}
        <p class="banner">
          Odrzucono wszystkie propozycje. Tydzień pozostanie pusty do czasu
          ręcznej zmiany.
        </p>
      {/if}
      {#if !plan.choices.length && !plan.cards.length}
        <p class="banner">
          Brak propozycji. W archiwum pobierz wyjazd i sprawdź dostępność
          materiałów. Plan uwzględnia 90 dni przerwy od publikacji.
        </p>
      {:else}
        {#if plan.approved}
          <nav class="tabs" aria-label="Praca nad tygodniem">
            <button
              disabled={deciding || busy}
              aria-pressed={!reviewing}
              onclick={() => (reviewing = false)}>Przygotowanie</button
            >
            <button
              disabled={deciding || busy}
              aria-pressed={reviewing}
              onclick={() => (reviewing = true)}>Przegląd postów</button
            >
          </nav>
          {#if reviewing && !busy}
            {#key plan.version}
              <PostReview
                refreshResults={() => void results?.load()}
                {queue}
                {week}
                version={plan.version}
                cards={plan.cards}
                edit={editPost}
                bind:busy={deciding}
                bind:elapsed
              />
            {/key}
          {/if}
        {/if}
        <div hidden={plan.approved && reviewing}>
          <details class="settings" open={!plan.cards.length}>
            <summary>Tematy, cele i liczba publikacji</summary>
            <fieldset disabled={busy}>
              <label
                >Tematy oddzielone przecinkami (do 12)<input
                  bind:value={topics}
                  maxlength="742"
                /></label
              >
              <div class="controls">
                <label
                  >Publikacje<select bind:value={count}
                    >{#each [1, 2, 3, 4, 5, 6, 7] as n}<option value={n}
                        >{n}</option
                      >{/each}</select
                  ></label
                >
                <label
                  >Język publikacji<select bind:value={language}
                    ><option value="pl">Polski</option><option value="en"
                      >Angielski</option
                    ></select
                  ></label
                >
              </div>
              <div class="controls">
                {#each Object.entries(goals) as [key, title]}
                  <label class="check"
                    ><input
                      type="checkbox"
                      value={key}
                      bind:group={focus}
                    />{title}</label
                  >
                {/each}
              </div>
              <button
                class="primary"
                disabled={!focus.length ||
                  !topics.trim() ||
                  !plan.choices.length}
                onclick={generate}
                >{plan.cards.length
                  ? "Ułóż od nowa"
                  : "Zaproponuj tydzień"}</button
              >
              <p class="foot">
                Co tydzień zmieniamy kolejność tematów i celów. Pomijamy
                materiały opublikowane w ostatnich 90 dniach. Jeśli zabraknie
                różnych ujęć, propozycji będzie mniej.
              </p>
            </fieldset>
          </details>
          {#if plan.cards.length}
            <div class="status">
              <small
                >{plan.approved ? "Zatwierdzony plan" : "Szkic"} · {plan.cards
                  .length} z {plan.settings?.count} pozycji</small
              >
              {#if plan.invalidated}<p class="banner">
                  Zmieniły się materiały lub uzasadnienie wyboru. Sprawdź plan
                  ponownie.
                </p>{/if}
            </div>
            {#each plan.cards as card (card.slot.day)}
              {@const s = card.slot}
              <article
                id={"plan-day-" + s.day}
                tabindex="-1"
                aria-label={days[s.day] + " · " + s.pillar}
              >
                <div class="entry">
                  {#if card.kind && card.preview}<button
                      class="photo"
                      aria-label={"Otwórz w archiwum #" + s.asset}
                      disabled={busy}
                      onclick={() => review(s)}
                      ><img alt="" src={preview(s)} /></button
                    >{:else}<span class="photo missing"
                      >{card.kind ? "Brak podglądu" : "Brak materiału"}</span
                    >{/if}
                  <div>
                    <small
                      >{days[s.day]} · {display(card.date)}
                      {s.proposal?.time ?? ""}</small
                    >
                    <h2>{s.pillar}</h2>
                    <strong
                      >{goals[s.goal]} · {s.proposal
                        ? postFormats[s.proposal.format]
                        : card.kind
                          ? kind(card.kind)
                          : "Brak"} ·
                      {s.language.toUpperCase()}</strong
                    >
                    {#if card.kind}<div class="foot">
                        {kind(card.kind)} · Wyjazd #{s.trip} · Kadr #{s.asset}
                        <details>
                          <summary>Wersja {s.revision.slice(0, 12)}…</summary
                          ><code>{s.revision}</code>
                        </details>
                      </div>{/if}
                  </div>
                </div>
                <p>{card.brief}</p>
                {#if card.reason}<p class="learning">{card.reason}</p>{/if}
                {#if card.suggestion}
                  {@const hint = card.suggestion}
                  <div class="learning">
                    <strong
                      >Test #{hint.id} · {formats[hint.format]} · {factors[
                        hint.factor
                      ]}</strong
                    >
                    <p>Spróbuj ponownie wariantu „{hint.variant}”.</p>
                    <div class="foot">
                      {metrics[hint.metric]} · mediana {format(hint.median)} ({hint.n}
                      postów) wobec {format(hint.other)} ({hint.otherN} postów)
                    </div>
                  </div>
                {/if}
                {#if card.why.length}<details>
                    <summary>Dlaczego ten materiał?</summary
                    >{#each card.why as reason}<div class="foot">
                        {reason}
                      </div>{/each}
                  </details>{/if}
                {#if card.warnings.length}<div class="notice">
                    {#each card.warnings as w}<div>{w}</div>{/each}
                  </div>{/if}
                {#if card.kind}
                  <div class="controls">
                    <strong
                      >{card.ready
                        ? "Prawa potwierdzone"
                        : "Prawa nieustalone"}</strong
                    >
                    {#if !card.ready}<button
                        disabled={busy}
                        onclick={() => rights(card, "allowed")}
                        >Potwierdź prawa do tej wersji</button
                      >{/if}
                    <button
                      disabled={busy}
                      onclick={() => rights(card, "blocked")}
                      >Zablokuj użycie</button
                    >
                    <button disabled={busy} onclick={() => review(s)}
                      >Sprawdź w archiwum</button
                    >
                  </div>
                {:else}
                  <p>
                    Pobierz miniatury lub odśwież wyjazd w Archiwum, a następnie
                    wybierz „Wymień”.
                  </p>
                {/if}
                <div class="controls">
                  {#if s.proposal}
                    {@const proposal = s.proposal}
                    <label
                      >Godzina lokalna<input
                        type="time"
                        value={proposal.time}
                        disabled={busy}
                        onchange={(e) => {
                          const time = e.currentTarget.value;
                          e.currentTarget.value = proposal.time;
                          if (time) edit({ action: "time", day: s.day, time });
                        }}
                      /></label
                    >
                    <button
                      disabled={busy}
                      aria-pressed={proposal.accepted}
                      onclick={() =>
                        edit({
                          action: "decide",
                          day: s.day,
                          accepted: !proposal.accepted,
                        })}
                      >{proposal.accepted
                        ? "Cofnij akceptację propozycji"
                        : "Akceptuj propozycję"}</button
                    >
                  {/if}
                  <select
                    aria-label={"Dzień dla #" + s.asset}
                    value={s.day}
                    disabled={busy}
                    onchange={(e) => {
                      const to = Number(e.currentTarget.value);
                      e.currentTarget.value = String(s.day);
                      edit({ action: "move", day: s.day, to });
                    }}
                  >
                    {#each days as day, i}<option value={i}>{day}</option
                      >{/each}
                  </select>
                  <select
                    aria-label={"Język dla #" + s.asset}
                    value={s.language}
                    disabled={busy}
                    onchange={(e) => {
                      const value = e.currentTarget.value;
                      e.currentTarget.value = s.language;
                      edit({ action: "language", day: s.day, language: value });
                    }}
                  >
                    <option value="pl">PL</option><option value="en">EN</option>
                  </select>
                  <button
                    disabled={busy}
                    onclick={() => {
                      replacing = s;
                      search = "";
                      limit = 18;
                      picker.showModal();
                    }}
                    >Wymień{card.alternatives.length
                      ? " · propozycje: " + card.alternatives.length
                      : ""}</button
                  >
                  {#if plan.cards.length > 1 || s.proposal}<button
                      disabled={busy}
                      onclick={() => edit({ action: "remove", day: s.day })}
                      >{s.proposal ? "Odrzuć" : "Usuń z planu"}</button
                    >{/if}
                </div>
                {#if plan.approved}
                  {#key week + ":" + plan.version + ":" + s.day}
                    <Creative
                      {week}
                      version={plan.version}
                      slot={s}
                      choices={plan.choices}
                      onPick={() => (picks[s.day] = (picks[s.day] ?? 0) + 1)}
                    />
                    <CopyEditor
                      {week}
                      slot={s}
                      plan={plan.version}
                      generation={picks[s.day] ?? 0}
                    />
                  {/key}
                {/if}
              </article>
            {/each}
            <div class="finish">
              {#if !plan.approved}<button
                  class="primary"
                  disabled={!plan.ready || busy}
                  onclick={approve}>Zatwierdź cały plan</button
                >{/if}
              <p class="foot">
                {plan.approved
                  ? "Plan zatwierdzony do dalszej pracy."
                  : plan.ready
                    ? "Sprawdź tematy i daty przed zatwierdzeniem."
                    : "Zaakceptuj propozycje, sprawdź prawa i uzupełnij materiały."}
                Zatwierdzenie nie publikuje postów.
              </p>
            </div>
          {/if}
        </div>
      {/if}
    {/if}
  {:else if !error}<p>
      Połącz wyjazd w zakładce Archiwum, aby przygotować plan.
    </p>{/if}
  <details class="settings">
    <summary>Jak wyeksportować post na inne kanały?</summary>
    <p>
      W przeglądzie zatwierdzonego tygodnia zaakceptuj post, a następnie wybierz
      „Eksport na inne kanały”. Przygotujesz osobne paczki na YouTube Shorts,
      TikToka, Pinterest i do newslettera.
    </p>
    <a href="/api/channels/example.zip" download="lightdesk-newsletter-demo.zip"
      >Pobierz przykładowy newsletter · ZIP z fikcyjnymi danymi</a
    >
  </details>
</section>

<dialog bind:this={picker} aria-label="Wybór zamiennika">
  <div class="bar">
    <h2>Wybierz materiał</h2>
    <button onclick={() => picker.close()}>Zamknij</button>
  </div>
  <input
    type="search"
    aria-label="Szukaj zamiennika"
    placeholder="Temat, miejsce, rodzaj, numer kadru lub #wyjazd"
    bind:value={search}
  />
  <div class="grid">
    {#each alternatives.slice(0, limit) as a (a.asset)}
      {@const suggestion = recommended.find((r) => r.asset === a.asset)}
      <button
        onclick={() => {
          picker.close();
          edit({
            action: "replace",
            day: replacing?.day,
            asset: a.asset,
            revision: a.revision,
          });
        }}
      >
        {#if a.preview}<img
            src={preview(a)}
            alt=""
            loading="lazy"
          />{:else}<span>Brak podglądu</span>{/if}
        {kind(a.kind)} #{a.asset}
        <span>Wyjazd #{a.trip} · Wersja {a.revision.slice(0, 12)}…</span>
        <span>{a.topic || a.place}</span>
        {#if suggestion}<strong>Polecane · {suggestion.reason}</strong>{/if}
        <span>{a.reasons.join(" · ")}</span>
        <span
          >Znane publikacje · {a.uses}{a.recently_planned
            ? " · W planie w ostatnich 12 tygodniach"
            : ""}</span
        >
        <strong>{a.ready ? "Prawa potwierdzone" : "Prawa nieustalone"}</strong>
      </button>
    {:else}<p>Brak zamienników.</p>{/each}
  </div>
  {#if alternatives.length > limit}<button onclick={() => (limit += 18)}
      >Pokaż więcej</button
    >{/if}
</dialog>

<style>
  code {
    overflow-wrap: anywhere;
  }
  section {
    max-width: 780px;
    margin: auto;
  }
  .dates,
  .controls,
  .entry,
  .finish {
    display: flex;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
  }
  .dates {
    justify-content: space-between;
    margin: 18px 0;
  }
  fieldset {
    border: 0;
    padding: 0;
    min-width: 0;
    margin: 16px 0 0;
  }
  label {
    display: grid;
    gap: 5px;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 6px;
    min-height: 40px;
  }
  input,
  select {
    font: inherit;
    min-width: 0;
    max-width: 100%;
    padding: 10px;
    background: white;
    color: var(--green);
    border: 1px solid var(--line);
    border-radius: 8px;
  }
  input[type="checkbox"] {
    accent-color: var(--green);
    width: 18px;
    height: 18px;
  }
  summary {
    cursor: pointer;
    color: var(--green);
    font-weight: 550;
  }
  article,
  .settings {
    padding: 20px;
    border-radius: 16px;
    border: 1px solid var(--line);
    background: #fffefa;
    margin: 14px 0;
    overflow-wrap: anywhere;
  }
  article h2 {
    margin: 4px 0 8px;
  }
  .controls {
    margin: 14px 0;
    gap: 8px;
  }
  article .controls {
    margin-bottom: 0;
  }
  .entry > div {
    flex: 1;
    min-width: 0;
  }
  .photo {
    width: 125px;
    aspect-ratio: 1;
    overflow: hidden;
    padding: 0;
    border-radius: 9px;
  }
  .missing {
    display: grid;
    place-items: center;
    background: var(--line);
  }
  img {
    display: block;
    width: 100%;
    aspect-ratio: 1;
    object-fit: cover;
  }
  .learning {
    background: #e5eee6;
    padding: 12px;
    border-radius: 10px;
    margin: 12px 0;
  }
  .notice {
    line-height: 1.55;
    padding: 12px;
    background: #f8edd6;
    border-radius: 9px;
    color: #68441c;
    margin: 12px 0;
    font-size: 14px;
  }
  .status {
    margin-top: 24px;
  }
  .finish {
    margin: 22px 0;
  }
  .finish p {
    flex: 1 1 235px;
  }
  dialog {
    background: #fffefa;
    border: 0;
    border-radius: 16px;
    width: min(680px, 95vw);
    max-height: 90dvh;
    padding: 18px;
    color: inherit;
  }
  dialog::backdrop {
    background: #15281ed1;
  }
  dialog input {
    width: 100%;
    margin: 16px 0;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(150px, 43%), 1fr));
    gap: 10px;
    margin-bottom: 15px;
  }
  .grid button {
    padding: 0 0 8px;
    overflow: hidden;
    font-size: 14px;
    overflow-wrap: anywhere;
  }
  .grid span {
    display: block;
    font-weight: 400;
    font-size: 13px;
  }
  .grid img {
    margin-bottom: 8px;
  }
  @media (max-width: 540px) {
    .dates {
      gap: 6px;
      font-size: 14px;
    }
    button,
    select {
      padding: 10px;
      font-size: 14px;
    }
    input,
    select {
      font-size: 16px;
    }
    .photo {
      width: 88px;
    }
    article,
    .settings {
      padding: 14px;
    }
    .entry {
      font-size: 13px;
    }
  }
</style>
