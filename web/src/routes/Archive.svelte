<script lang="ts">
  import { onMount } from "svelte";
  type Post = {
    media_id: string;
    title: string;
    format: string;
    published_at: string;
  };
  type Link = {
    kind: "portfolio" | "publication";
    revision: string;
    target: string;
    state: "suggested" | "confirmed" | "rejected";
  };
  type Asset = {
    trip: string;
    offline: boolean;
    event: string | null;
    topic: string;
    place: string;
    occasion: string;
    disposition: string;
    curation_version: number;
    ready: boolean;
    cooling: boolean;
    cooldown_until: string | null;
    last_published: string | null;
    score: number;
    reasons: string[];
    asset: string;
    revision: string;
    kind: string;
    present: boolean;
    changed: boolean;
    rights: string;
    labels: string[];
    captured_ms: number | null;
    duration_ms: number;
    edits: string[];
    uses: number;
    repeat: boolean;
    unpublished: boolean;
    links: Link[];
    publications: string[];
  };
  type Index = {
    cached: number;
    refreshed: string | null;
    offline: boolean;
    assets: Asset[];
  };
  let {
    posts,
    inspect,
  }: { posts: Post[]; inspect?: { trip: string; asset: string } } = $props();
  let trips = $state<string[]>([]),
    trip = $state(""),
    data = $state<Index>(),
    busy = $state(true),
    error = $state("");
  let purpose = $state("library"),
    month = $state(new Date().getUTCMonth() + 1),
    days = $state(90),
    query = $state("");
  let ranked = $derived(purpose !== "library");
  const purposes = {
    library: "Cała lista",
    series: "Seria",
    season: "Sezon",
    print: "Do druku",
  };
  let filter = $state("all"),
    kind = $state("all"),
    focus = $state(""),
    count = $state(36);
  let target = $state(""),
    mode = $state<Link["kind"]>("publication"),
    dialog: HTMLDialogElement;
  const labels: Record<string, string> = {
    video: "Film",
    jpeg: "JPEG",
    lightroom: "Lightroom",
    unknown: "Prawa do sprawdzenia",
    blocked: "Zablokowano",
    allowed: "Prawa potwierdzone",
    suggested: "Do potwierdzenia",
    confirmed: "Potwierdzono",
    rejected: "Odrzucono",
  };
  const filters = {
    all: "Wszystkie",
    ready: "Gotowe do użycia",
    pinned: "Przypięte",
    hidden: "Ukryte",
    cooling: "W trakcie przerwy",
    unused: "Bez znanej publikacji",
    used: "Publikowane",
    repeat: "Powtórki",
    pending: "Do potwierdzenia",
    changed: "Nowe wersje",
    blocked: "Prawa niepotwierdzone",
    missing: "Niedostępne",
  };
  const preview = (a: Asset) =>
    "/api/archive/" + a.trip + "/preview/" + a.asset + "/" + a.revision;
  function indexUrl() {
    const params = new URLSearchParams({
      mode: purpose,
      month: String(month),
      days: String(days),
    });
    if (trip !== "all") params.set("trip", trip);
    return "/api/shortlist?" + params;
  }
  const display = (s: number | string) =>
    new Date(s).toLocaleDateString("pl-PL");
  let all = $derived(data?.assets ?? []);
  let active = $derived(all.find((a) => a.asset === focus));
  let available = $derived(!!active?.present && !active?.offline && !busy);
  let needle = $derived(query.trim().toLowerCase());
  let selected = $derived(
    all.filter((a) => {
      if (
        (kind === "photo" && a.kind === "video") ||
        (kind === "video" && a.kind !== "video")
      )
        return false;
      if (
        needle &&
        ![
          a.topic,
          a.place,
          a.occasion,
          a.event,
          ...a.labels,
          ...a.publications,
        ].some((v) => v?.toLowerCase().includes(needle))
      )
        return false;
      switch (filter) {
        case "ready":
          return a.ready;
        case "pinned":
          return a.disposition === "pinned";
        case "hidden":
          return a.disposition === "hidden";
        case "cooling":
          return a.cooling;
        case "unused":
          return a.unpublished && a.present;
        case "used":
          return a.uses > 0;
        case "repeat":
          return a.repeat;
        case "pending":
          return a.links.some((l) => l.state === "suggested");
        case "changed":
          return a.changed;
        case "blocked":
          return a.rights !== "allowed";
        case "missing":
          return !a.present;
        default:
          return true;
      }
    }),
  );
  const match = (a: Asset, p: Post) =>
    [...a.labels, a.topic, a.place, a.occasion].some(
      (label) =>
        label &&
        p.title
          .toLowerCase()
          .split(/[^\p{L}]+/u)
          .includes(label.toLowerCase()),
    );
  let candidates = $derived.by(() => {
    const a = active;
    if (!a) return [];
    return posts
      .filter(
        (p) =>
          !a.links.some(
            (l) =>
              l.kind === "publication" &&
              l.revision === a.revision &&
              l.target === p.media_id &&
              l.state !== "rejected",
          ),
      )
      .sort((x, y) => Number(match(a, y)) - Number(match(a, x)));
  });
  async function fetchJSON(path: string, body?: string) {
    const res = await fetch(
      path,
      body === undefined
        ? {}
        : {
            method: "POST",
            headers: { "X-Lightdesk": "1", "Content-Type": "application/json" },
            body,
          },
    );
    if (!res.ok)
      throw Error((await res.text()) || "Nie udało się odczytać danych.");
    return res.json();
  }
  function switchPurpose(value: string) {
    purpose = value;
    filter = kind = "all";
    count = 36;
    void load(trip);
  }
  async function load(id: string, action = "", body = "") {
    if (busy && data) return;
    busy = true;
    error = "";
    if (id !== trip) {
      trip = id;
      query = "";
      data = undefined;
      filter = kind = "all";
      count = 36;
    }
    try {
      if (action) {
        const owner =
          action === "review" || action === "curate" ? active?.trip : trip;
        try {
          await fetchJSON("/api/archive/" + owner + "/" + action, body);
        } catch (e) {
          error = e instanceof Error ? e.message : "Błąd zapisu.";
        }
      }
      data = await fetchJSON(indexUrl());
      if (focus && !active) dialog.close();
    } catch (e) {
      error = e instanceof Error ? e.message : "Błąd połączenia.";
      data = undefined;
      if (focus) dialog.close();
    } finally {
      busy = false;
    }
  }
  onMount(() => {
    void fetchJSON("/api/archive")
      .then(async (v) => {
        trips = v.trips;
        if (trips.length) {
          await load(
            inspect && trips.includes(inspect.trip) ? inspect.trip : trips[0],
          );
          const item = all.find(
            (a) => a.asset === inspect?.asset && a.trip === inspect?.trip,
          );
          if (item) openAsset(item);
        } else busy = false;
      })
      .catch(() => {
        busy = false;
        error = "Nie udało się pobrać wyjazdów.";
      });
  });
  function openAsset(a: Asset) {
    focus = a.asset;
    error = target = "";
    mode = posts.length ? "publication" : "portfolio";
    dialog.showModal();
  }
  async function change(action: string, link: Link) {
    if (!active) return;
    await load(
      trip,
      "review",
      JSON.stringify({
        asset: active.asset,
        revision: link.revision,
        kind: link.kind,
        target: link.target,
        action,
        expected: link.state,
      }),
    );
  }
  async function propose(a: Asset) {
    const existing = a.links.find(
      (l) =>
        l.revision === a.revision && l.kind === mode && l.target === target,
    );
    await load(
      trip,
      "review",
      JSON.stringify({
        asset: a.asset,
        revision: a.revision,
        kind: mode,
        target,
        action: "suggest",
        expected: existing?.state ?? "",
      }),
    );
    if (!error) target = "";
  }
  async function rights(a: Asset, value: string) {
    if (
      value === "allowed" &&
      !confirm("Potwierdzasz prawa do wykorzystania tej wersji w publikacjach?")
    )
      return;
    await load(
      trip,
      "review",
      JSON.stringify({
        asset: a.asset,
        revision: a.revision,
        target: value,
        action: "rights",
        expected: a.rights,
      }),
    );
  }
  async function curate(a: Asset, form: HTMLFormElement) {
    await load(
      trip,
      "curate",
      JSON.stringify({
        asset: a.asset,
        revision: a.revision,
        version: a.curation_version,
        ...Object.fromEntries(new FormData(form)),
      }),
    );
    if (!error) dialog.close();
  }
  function forget() {
    if (
      confirm(
        "Usunąć z Lightdesk miniatury, decyzje, powiązania, oferty z historią nakładu, teksty, podglądy i plany tygodniowe zawierające ten wyjazd? Pliki w Cinebase pozostaną bez zmian.",
      )
    )
      void load(trip, "forget", "FORGET");
  }
</script>

<section aria-label="Archiwum Cinebase">
  {#if error && !focus}<p class="error" role="alert">{error}</p>{/if}
  {#if !trips.length}
    {#if busy}<p role="status">Odczytuję wyjazdy…</p>
    {:else if !error}<div class="list">
        <h2>Połącz wyjazd z Cinebase</h2>
        <p>
          Wybierz na Macu, które wyjazdy mają być dostępne w Lightdesk. Do
          przeglądania wystarczą miniatury z lokalnego katalogu.
        </p>
        <a
          href="https://github.com/Automaat/lightdesk#cinebase-archive"
          target="_blank"
          rel="noreferrer">Instrukcja połączenia</a
        >
      </div>{/if}
  {:else}
    <div class="bar options">
      <select
        aria-label="Wyjazd"
        disabled={busy}
        value={trip}
        onchange={(e) => load(e.currentTarget.value)}
        >{#if trips.length > 1}<option value="all">Wszystkie wyjazdy</option
          >{/if}{#each trips as id}<option value={id}>Wyjazd #{id}</option
          >{/each}</select
      >
      {#if trip !== "all"}<button
          class="primary"
          disabled={busy}
          onclick={() => load(trip, "sync")}
          >{busy
            ? "Pobieram…"
            : data?.refreshed
              ? "Odśwież z Cinebase"
              : "Pobierz miniatury"}</button
        >{:else}<span
          >Wczytane wyjazdy · {data?.cached ?? 0} z {trips.length}</span
        >{/if}
    </div>
    {#if data?.offline}<p class="banner">
        Co najmniej jeden wyjazd jest niedostępny. Jego zapisana kopia pozostaje
        w archiwum, poza propozycjami.
      </p>{/if}
    {#if data?.refreshed}
      <div class="options" role="group" aria-label="Wybór materiałów">
        {#each Object.entries(purposes) as [id, name]}
          <button
            aria-pressed={id === purpose}
            class:primary={id === purpose}
            disabled={busy}
            onclick={() => switchPurpose(id)}>{name}</button
          >
        {/each}
      </div>
      {#if ranked}
        <p class="foot">
          Najpierw materiały z potwierdzonymi prawami, potem propozycje do
          sprawdzenia. Pomijamy ukryte, zablokowane, niedostępne, oczekujące na
          weryfikację postu i objęte przerwą.
        </p>
        {#if purpose === "print"}<p class="banner">
            Wstępny wybór zdjęć. Przed drukiem sprawdź rozdzielczość oryginału i
            prawa do sprzedaży.
          </p>{/if}
      {/if}
      <p class="foot">
        {trip === "all" ? "Najstarszy odczyt" : "Ostatni odczyt"}
        {new Date(data.refreshed).toLocaleString("pl-PL")} · Zdjęcia
        {all.filter((a) => a.kind !== "video" && a.present).length} · Filmy {all.filter(
          (a) => a.kind === "video" && a.present,
        ).length}
      </p>
      <div class="options">
        <input
          type="search"
          aria-label="Szukaj w archiwum"
          placeholder="Temat, miejsce, wydarzenie, ID postu"
          bind:value={query}
          oninput={() => (count = 36)}
        />
        {#if purpose === "season"}
          <select
            aria-label="Miesiąc docelowy"
            disabled={busy}
            value={month}
            onchange={(e) => {
              month = Number(e.currentTarget.value);
              void load(trip);
            }}
          >
            {#each Array.from({ length: 12 }, (_, i) => i + 1) as m}
              <option value={m}
                >{new Date(2024, m - 1, 1).toLocaleString("pl-PL", {
                  month: "long",
                })}</option
              >
            {/each}
          </select>
        {/if}
        <select
          aria-label="Przerwa od publikacji"
          disabled={busy}
          value={days}
          onchange={(e) => {
            days = Number(e.currentTarget.value);
            void load(trip);
          }}
        >
          {#each [0, 30, 90, 180, 365] as n}<option value={n}
              >{n === 0 ? "Bez przerwy" : "Przerwa · " + n + " dni"}</option
            >{/each}
        </select>
        {#if purpose !== "print"}<select
            aria-label="Rodzaj materiału"
            bind:value={kind}
            onchange={() => (count = 36)}
            ><option value="all">Zdjęcia i filmy</option><option value="photo"
              >Zdjęcia</option
            ><option value="video">Filmy</option></select
          >{/if}
        <select
          aria-label="Historia i prawa"
          bind:value={filter}
          onchange={() => (count = 36)}
          >{#each Object.entries(filters).filter(([key]) => !ranked || !["cooling", "hidden", "pending", "missing"].includes(key)) as [id, name]}<option
              value={id}>{name}</option
            >{/each}</select
        >
        <span>{selected.length} z {all.length}</span>
      </div>
      {#if !selected.length}<p>Brak materiałów w tym widoku.</p>{/if}
      <div class="gallery">
        {#each selected.slice(0, count) as a (a.asset)}
          <button class="tile" disabled={busy} onclick={() => openAsset(a)}>
            {#if a.present}<img
                src={preview(a)}
                alt=""
                loading="lazy"
              />{:else}<span class="missing">Niedostępny</span>{/if}
            <span
              ><strong>{labels[a.kind]} #{a.asset}</strong>{a.changed
                ? " · Nowa wersja"
                : ""}</span
            >
            <span
              >{a.uses
                ? "Publikacje · " + a.uses
                : a.unpublished
                  ? "Bez znanej publikacji"
                  : "Do potwierdzenia"}</span
            >
            {#if trip === "all"}<span>Wyjazd #{a.trip}</span>{/if}
            {#if a.disposition !== "normal"}<span
                >{a.disposition === "pinned" ? "Przypięte" : "Ukryte"}</span
              >{/if}
            {#if a.cooling}<span
                >Przerwa {a.cooldown_until
                  ? "do " + display(a.cooldown_until)
                  : "· sprawdź datę"}</span
              >{/if}
            {#if ranked}<span class="score"
                >{a.score} pkt · {a.ready ? "Gotowe" : "Do sprawdzenia"}</span
              >{/if}
            <span class:allowed={a.rights === "allowed"}
              >{labels[a.rights]}</span
            >
          </button>
        {/each}
      </div>
      {#if count < selected.length}<button onclick={() => (count += 36)}
          >Pokaż więcej</button
        >{/if}
      <p class="foot">
        Historia obejmuje potwierdzone powiązania w podłączonych wyjazdach. Brak
        powiązania nie wyklucza wcześniejszej publikacji. Prawa wymagają Twojej
        decyzji.
      </p>
      {#if trip !== "all"}<button
          class="forget"
          disabled={busy}
          onclick={forget}>Usuń lokalną kopię wyjazdu</button
        >{/if}
    {:else if !busy}<p>
        Pobierz indeks JPEG-ów i filmów wraz z miniaturami. Oryginały pozostaną
        w archiwum.
      </p>{/if}
  {/if}
</section>

<dialog
  bind:this={dialog}
  onclose={() => {
    focus = "";
  }}
  aria-label="Dane materiału"
>
  <div class="bar">
    <small>Cinebase · Wyjazd #{active?.trip}</small><button
      onclick={() => dialog.close()}>Zamknij</button
    >
  </div>
  {#if error && focus}<p role="alert" class="error">{error}</p>{/if}
  {#if active}
    {@const a = active}
    <div class="info">
      {#if a.present}<img src={preview(a)} alt="Podgląd materiału" />{/if}
      <div>
        <h2>{labels[a.kind]} #{a.asset}</h2>
        <p>
          {a.captured_ms === null
            ? "Brak daty"
            : display(a.captured_ms)}{a.kind === "video"
            ? " · " + (a.duration_ms / 1000).toFixed(1) + " s"
            : ""}
        </p>
        <small>Wersja {a.revision.slice(0, 10)}</small>
        {#if a.edits.length}<p>Projekty i wersje · {a.edits.join(", ")}</p>{/if}
        {#if a.event}<p>Wydarzenie #{a.event}</p>{/if}
        {#if a.labels.length}<p>{a.labels.join(" · ")}</p>{/if}
      </div>
    </div>
    {#if ranked}
      <h3>Skąd {a.score} pkt?</h3>
      {#each a.reasons as reason}<div>{reason}</div>{/each}
    {/if}
    {#if a.last_published}<p>
        Ostatnia publikacja · {display(a.last_published)}{a.cooling &&
        a.cooldown_until
          ? " · przerwa do " +
            new Date(a.cooldown_until).toLocaleString("pl-PL")
          : ""}
      </p>{/if}
    {#key a.asset + ":" + a.curation_version + ":" + a.revision}
      <form
        class="tags"
        onsubmit={(e) => {
          e.preventDefault();
          void curate(a, e.currentTarget);
        }}
      >
        <label
          >W propozycjach<select name="disposition" value={a.disposition}>
            <option value="normal">Standardowo</option><option value="pinned"
              >Przypnij</option
            ><option value="hidden">Ukryj</option>
          </select></label
        >
        <label>Temat<input name="topic" maxlength="60" value={a.topic} /></label
        >
        <label
          >Miejsce<input name="place" maxlength="60" value={a.place} /></label
        >
        <label
          >Wydarzenie<input
            name="occasion"
            maxlength="60"
            value={a.occasion}
          /></label
        >
        <small
          >Własne opisy tylko w Lightdesk. Wpisz co najmniej jedną literę.
          Możesz dodać cyfry, spacje, apostrofy i łączniki.</small
        >
        <button disabled={busy} type="submit">Zapisz wybór</button>
      </form>
    {/key}
    {#if a.changed}<p class="banner">
        Wykryto nową wersję. Sprawdź prawa i historię.
      </p>{/if}
    <label
      >Prawa do wykorzystania
      <select
        value={a.rights}
        disabled={busy}
        onchange={(e) => {
          const el = e.currentTarget;
          const value = el.value;
          el.value = a.rights;
          void rights(a, value);
        }}
      >
        {#each ["unknown", "allowed", "blocked"] as item}<option
            value={item}
            disabled={!available && item === "allowed"}>{labels[item]}</option
          >{/each}
      </select></label
    >
    <h3>Historia wykorzystania</h3>
    {#if a.publications.length}<p>
        Potwierdzone posty · {a.publications.join(", ")}
      </p>{/if}
    {#each a.links as link}
      <div class="link">
        <strong
          >{link.kind === "publication" ? "Post" : "Portfolio"} · {link.target}</strong
        >
        {#if link.kind === "publication"}<div>
            {posts.find((p) => p.media_id === link.target)?.title ?? ""}
          </div>{/if}
        <span
          >{labels[link.state]}{link.revision !== a.revision
            ? " · Wcześniejsza wersja"
            : ""}</span
        >
        <div class="options">
          {#if link.state === "suggested" && link.revision === a.revision}
            <button
              class="primary"
              disabled={!available}
              onclick={() => change("confirm", link)}
              >Potwierdź powiązanie</button
            >
          {/if}
          {#if link.state !== "rejected"}<button
              disabled={busy}
              onclick={() => change("reject", link)}
              >{link.state === "confirmed"
                ? "Cofnij powiązanie"
                : "Odrzuć"}</button
            >{/if}
        </div>
      </div>
    {:else}<p>Brak bezpośrednich powiązań.</p>{/each}
    {#if available}
      <div class="options">
        <select
          aria-label="Rodzaj powiązania"
          bind:value={mode}
          onchange={() => (target = "")}
          ><option value="publication">Post na Instagramie</option><option
            value="portfolio">Portfolio</option
          ></select
        >
        {#if mode === "publication"}
          <select aria-label="Publikacja" bind:value={target}
            ><option value="">Wybierz post</option>
            {#each candidates as post}<option value={post.media_id}
                >{match(a, post) ? "Zgodna etykieta · " : ""}{display(
                  post.published_at,
                )} · {post.title}</option
              >{/each}
          </select>
        {:else}<input
            aria-label="Identyfikator w portfolio"
            bind:value={target}
            placeholder="ID w portfolio"
            maxlength="80"
          />{/if}
        <button
          disabled={!target ||
            (mode === "portfolio" && !/^[a-zA-Z0-9_-]+$/.test(target))}
          onclick={() => propose(a)}>Zaproponuj powiązanie</button
        >
      </div>
      {#if !posts.length}<p>
          Zaimportuj własne statystyki, żeby powiązać materiał z postem.
        </p>{/if}
    {/if}
  {/if}
</dialog>

<style>
  .tags {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(175px, 100%), 1fr));
    gap: 10px;
    margin: 18px 0;
  }
  .tags label {
    min-width: 0;
  }
  input[type="search"] {
    flex: 1 1 270px;
  }
  .tile .score {
    color: var(--green);
    font-weight: 600;
  }
  .options {
    display: flex;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
    margin: 15px 0;
  }
  select,
  input {
    font: inherit;
    color: var(--green);
    background: #fffefa;
    border: 1px solid var(--line);
    border-radius: 8px;
    padding: 10px;
    max-width: 100%;
    min-width: 0;
  }
  .gallery {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(150px, 43%), 1fr));
    gap: 13px;
    margin: 20px 0;
  }
  .tile {
    padding: 0 0 10px;
    overflow: hidden;
    text-align: left;
    background: #fffefa;
    font-size: 13px;
  }
  .tile img,
  .missing {
    display: block;
    width: 100%;
    aspect-ratio: 1;
    object-fit: cover;
    background: #e6e9df;
    margin-bottom: 9px;
  }
  .tile span,
  .link span {
    display: block;
    padding: 0 9px;
    color: var(--sub);
    font-weight: 400;
  }
  .tile strong {
    color: var(--green);
  }
  .tile .allowed {
    color: #227750;
  }
  .forget {
    border: none;
    font-size: 13px;
    padding: 8px 0;
    margin-top: 12px;
  }
  dialog {
    width: min(560px, 94vw);
    max-height: 90dvh;
    padding: 20px;
    border: 0;
    border-radius: 16px;
    background: #fffefa;
    color: inherit;
    overflow-wrap: anywhere;
  }
  dialog::backdrop {
    background: #15281ed1;
  }
  .info {
    display: flex;
    flex-wrap: wrap;
    gap: 18px;
    margin: 18px 0;
  }
  .info img {
    width: 140px;
    height: 140px;
    object-fit: cover;
    border-radius: 10px;
  }
  label {
    display: grid;
    gap: 5px;
  }
  .link {
    border-top: 1px solid var(--line);
    padding: 10px 0;
  }
  .link span {
    padding: 3px 0;
    font-size: 13px;
  }
  .link .options {
    margin: 6px 0;
  }
  h3 {
    margin: 20px 0 8px;
  }
  @media (max-width: 500px) {
    .gallery {
      gap: 9px;
    }
    dialog {
      padding: 16px;
    }
    .info img {
      width: 105px;
      height: 105px;
    }
    .options,
    .options button {
      font-size: 14px;
    }
  }
</style>
