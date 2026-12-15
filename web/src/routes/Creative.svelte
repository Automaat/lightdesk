<script lang="ts">
  type Ref = { asset: string; revision: string };
  type Choice = Ref & {
    trip: string;
    kind: string;
    topic: string;
    place: string;
    ready: boolean;
    used: boolean;
  };
  const kinds = {
    still: "Zdjęcie",
    carousel: "Karuzela",
    reel: "Rolka",
    story: "Relacja",
    makingof: "Kulisy z finałem",
  };
  type Kind = keyof typeof kinds;
  type Variant = {
    version: string;
    chosen: boolean;
    request: {
      version: string;
      day: number;
      kind: Kind;
      focus: number;
      order: Ref[];
    };
  };
  let {
    week,
    version,
    slot,
    choices,
    onPick,
  }: {
    onPick: () => void;
    week: string;
    version: string;
    slot: Ref & { day: number };
    choices: Choice[];
  } = $props();
  let started = $state(false),
    enabled = $state(false),
    busy = $state(false),
    error = $state("");
  let kind = $state<Kind>("reel"),
    focus = $state(50),
    query = $state(""),
    order = $state<Choice[]>([]);
  let versions = $state<Variant[]>([]),
    active = $state(""),
    crop = $state("portrait"),
    limit = $state(9);
  let current = $derived(versions.find((v) => v.version === active));
  let root = $derived("/api/plan/" + week + "/renders");
  let photos = $derived(order.filter((a) => a.kind !== "video").length);
  let valid = $derived(
    order.length > 0 &&
      (kind === "still"
        ? photos === 1 && order.length === 1
        : kind === "carousel"
          ? photos === order.length && photos > 1
          : kind === "makingof"
            ? order.length > 1 && photos === 1 && order.at(-1)?.kind !== "video"
            : true),
  );
  let more = $derived(
    choices.filter(
      (a) =>
        a.ready &&
        !order.some((o) => o.revision === a.revision) &&
        (kind !== "carousel" || a.kind !== "video") &&
        (kind !== "makingof" || !photos || a.kind === "video") &&
        [
          a.asset,
          a.topic,
          a.place,
          a.kind === "video" ? "film" : "zdjęcie",
        ].some((s) => s.toLowerCase().includes(query.trim().toLowerCase())),
    ),
  );
  const preview = (a: Choice) =>
    "/api/archive/" + a.trip + "/preview/" + a.asset + "/" + a.revision;
  async function api(url: string, body?: object) {
    const r = await fetch(
      url,
      body
        ? {
            method: "POST",
            headers: { "X-Lightdesk": "1", "Content-Type": "application/json" },
            body: JSON.stringify(body),
          }
        : {},
    );
    if (!r.ok)
      throw Error((await r.text()) || "Nie udało się odczytać wersji.");
    return r.json();
  }
  async function load(action: "list" | "render" | "pick") {
    if (busy) return;
    busy = true;
    error = "";
    try {
      if (action === "render") {
        const result = await api(root, {
          version,
          day: slot.day,
          kind,
          focus,
          order: order.map(({ asset, revision }) => ({ asset, revision })),
        });
        active = result.version;
      }
      if (action === "pick")
        await api(root + "/" + active, {
          expected: versions.find((v) => v.chosen)?.version ?? "",
        });
      if (action === "pick") onPick();
      const res = await api(root);
      enabled = res.enabled;
      versions = res.versions.filter(
        (v: Variant) =>
          v.request.day === slot.day && v.request.version === version,
      );
      if (!versions.some((v) => v.version === active))
        active =
          versions.find((v) => v.chosen)?.version ?? versions[0]?.version ?? "";
    } catch (e) {
      error = e instanceof Error ? e.message : "Błąd połączenia.";
      versions = [];
    } finally {
      busy = false;
    }
  }
  function open() {
    if (!started) {
      const first = choices.find((a) => a.asset === slot.asset);
      if (!first) return;
      order = [first];
      kind = first.kind === "video" ? "reel" : "still";
      started = true;
    }
    void load("list");
  }
  function add(a: Choice) {
    if (kind === "makingof" && photos) order.splice(order.length - 1, 0, a);
    else order.push(a);
  }
  function move(i: number) {
    const prev = order[i - 1];
    order[i - 1] = order[i];
    order[i] = prev;
  }
</script>

<details
  ontoggle={(e) => {
    if (e.currentTarget.open) open();
  }}
>
  <summary>Podglądy i warianty</summary>
  {#if busy}<p role="status">Przygotowuję wariant…</p>{/if}
  {#if error}<p role="alert" class="error">{error}</p>
    <button disabled={busy} onclick={open}>Odśwież wersje</button>{/if}
  {#if enabled}
    <fieldset disabled={busy}>
      <div class="line">
        <label
          >Format
          <select
            value={kind}
            onchange={(e) => {
              kind = e.currentTarget.value as Kind;
              order = order.filter((a) => a.asset === slot.asset);
              query = "";
            }}
          >
            {#each Object.entries(kinds) as [id, title]}
              {#if order.find((a) => a.asset === slot.asset)?.kind !== "video" || !["still", "carousel"].includes(id)}<option
                  value={id}>{title}</option
                >{/if}
            {/each}
          </select></label
        >
        <label
          >Środek kadru · {focus}%
          <input type="range" min="0" max="100" step="5" bind:value={focus} />
        </label>
      </div>
      {#if kind === "makingof"}<p class="foot">
          Ustaw filmy z przygotowań przed jednym zdjęciem finałowym.
        </p>
      {:else if kind === "carousel"}<p class="foot">
          Dodaj od 2 do 10 zdjęć. Pierwsze jest okładką.
        </p>{/if}
      <div class="line">
        {#each order as a, i (a.asset)}
          <div class="shot">
            <img src={preview(a)} alt={"Kadr #" + a.asset} />
            <span>{i + 1} · #{a.asset}</span>
            {#if i > 0}<button
                aria-label={"Przesuń wcześniej #" + a.asset}
                onclick={() => move(i)}>←</button
              >{/if}
            {#if a.asset !== slot.asset}<button
                aria-label={"Usuń #" + a.asset}
                onclick={() => order.splice(i, 1)}>×</button
              >{/if}
          </div>
        {/each}
      </div>
      {#if kind !== "still" && order.length < 10}
        <details>
          <summary>Dodaj materiał</summary>
          <input
            type="search"
            aria-label="Szukaj materiału"
            placeholder="Temat, miejsce, rodzaj lub numer"
            bind:value={query}
          />
          <div class="line">
            {#each more.slice(0, limit) as a (a.asset)}
              <button class="shot" onclick={() => add(a)}>
                <img src={preview(a)} alt="" loading="lazy" />
                {a.kind === "video" ? "Film" : "Kadr"} #{a.asset}{a.used
                  ? " · Powtórka"
                  : ""}
              </button>
            {:else}<p class="foot">
                Brak pasujących materiałów z potwierdzonymi prawami.
              </p>{/each}
          </div>
          {#if more.length > limit}<button onclick={() => (limit += 9)}
              >Pokaż więcej</button
            >{/if}
        </details>
      {/if}
      <p class="foot">
        Wyciszony podgląd z lokalnych kopii. Każdy film zaczyna się od początku
        i trwa do 4 s. Zdjęcie trwa 3 s. Muzykę z licencją i efekty Instagrama
        dodaj ręcznie.
      </p>
      <button class="primary" disabled={!valid} onclick={() => load("render")}
        >{error ? "Ponów próbę" : "Przygotuj w Cinebase"}</button
      >
    </fieldset>
  {:else if !busy && !error}
    <p class="foot">
      Połącz lokalny renderer Cinebase na Macu, żeby utworzyć podgląd.
    </p>
  {/if}
  {#if current}
    {@const item = current}
    {@const base = root + "/" + item.version + "/"}
    {@const album = ["still", "carousel"].includes(item.request.kind)}
    <label
      >Wersja
      <select bind:value={active} disabled={busy}>
        {#each versions as v}<option value={v.version}
            >{v.chosen ? "✓ " : ""}{kinds[v.request.kind]} · {v.request.focus}%
            · {v.version.slice(0, 9)}</option
          >{/each}
      </select></label
    >
    <p class="foot">
      Kolejność · {item.request.order.map((a) => "#" + a.asset).join(" → ")}
    </p>
    {#key item.version}
      <video
        muted
        controls
        playsinline
        preload="none"
        src={base + "preview.mp4"}
        poster={base + (album ? "portrait-1.jpg" : "cover.jpg")}
      ></video>
    {/key}
    <div class="line">
      <label
        >Kadrowanie
        <select bind:value={crop}
          ><option value="portrait">4:5</option><option value="square"
            >1:1</option
          ></select
        ></label
      >
      {#if !album}<a href={base + "cover.jpg"} download>Okładka 9:16</a>{/if}
      <a href={base + "preview.mp4"} download>Podgląd MP4</a>
    </div>
    <div class="slides">
      {#each item.request.order.slice(0, album ? 10 : 1) as a, i}
        <a href={base + crop + "-" + (i + 1) + ".jpg"} download
          ><img
            src={base + crop + "-" + (i + 1) + ".jpg"}
            alt={album ? "Slajd " + (i + 1) : "Kadr okładki"}
            loading="lazy"
          />{album ? "Slajd " + (i + 1) : "Okładka"} ↓</a
        >
      {/each}
    </div>
    {#if item.chosen}<strong>Wybrano do dalszej pracy</strong>{:else}
      <button disabled={busy} onclick={() => load("pick")}
        >Wybierz tę wersję</button
      >{/if}
  {/if}
</details>

<style>
  details {
    border-top: 1px solid var(--line);
    margin: 14px 0;
    padding-top: 12px;
  }
  summary {
    cursor: pointer;
    color: var(--green);
    font-weight: 550;
  }
  label {
    display: grid;
    gap: 6px;
    max-width: 100%;
    margin: 12px 0;
  }
  fieldset {
    padding: 0;
    margin: 0;
    border: 0;
    min-width: 0;
  }
  input,
  select {
    font: inherit;
    min-width: 0;
    max-width: 100%;
    border: 1px solid var(--line);
    border-radius: 8px;
    padding: 9px;
    color: var(--green);
    accent-color: var(--green);
    background: white;
  }
  input[type="search"] {
    width: 100%;
    margin: 12px 0;
  }
  .line,
  .slides {
    display: flex;
    align-items: center;
    gap: 9px;
    flex-wrap: wrap;
  }
  .shot {
    width: 94px;
    font-size: 12px;
    padding: 4px;
    text-align: center;
  }
  .shot button {
    padding: 6px 12px;
    font-size: 15px;
  }
  .shot span {
    display: block;
    margin: 4px;
  }
  .shot img {
    aspect-ratio: 1;
    object-fit: cover;
  }
  img {
    display: block;
    width: 100%;
    border-radius: 6px;
  }
  video {
    display: block;
    max-height: 55dvh;
    max-width: 100%;
    margin: 0 auto;
    border-radius: 12px;
    background: #162920;
  }
  .slides {
    margin: 8px 0 16px;
  }
  .slides a {
    width: 120px;
    font-size: 13px;
  }
  @media (max-width: 500px) {
    select,
    input {
      font-size: 16px;
    }
    .shot {
      width: 82px;
    }
  }
</style>
