<script lang="ts">
  import { onMount } from "svelte";
  import { request } from "./request";

  const metrics = {
    reach: "Zasięg",
    saves: "Zapisania",
    shares: "Udostępnienia",
    avg_watch_ms: "Średni czas oglądania (s)",
    watch_ms: "Łączny czas oglądania (s)",
    skip_pct: "Pominięcia w 3 s (%)",
  };
  const dimensions = {
    template: "Szablon",
    hook: "Pierwsze ujęcie",
    length: "Długość",
    typography: "Krój pisma",
  };
  const labels: Record<string, string> = {
    photo: "Zdjęcie",
    video: "Film",
    serif: "Szeryfowy",
    sans: "Bezszeryfowy",
    unknown: "Brak danych",
    None: "Bez szablonu",
    "<10s": "Poniżej 10 s",
    "10–<30s": "Od 10 do poniżej 30 s",
    "30s+": "Od 30 s",
  };
  type Cut = {
    draft: string;
    revision: string;
    studio: string;
    template: string;
    hook: string;
    frames: number;
    typography: string | null;
  };
  type Link = { media: string; version: string; cut: Cut; included: boolean };
  type Group = {
    dimension: keyof typeof dimensions;
    label: string;
    posts: number;
  } & Record<keyof typeof metrics, { median: number | null; n: number }>;
  type Results = {
    choices: { choice: string; title: string; day: string; cut: Cut }[];
    links: Link[];
    reels: { id: string; day: string; title: string }[];
    groups: Group[];
  };
  let data = $state<Results>(),
    busy = $state(true),
    error = $state(""),
    notice = $state("");
  let media = $state(""),
    choice = $state("");
  let dimension = $state<keyof typeof dimensions>("template"),
    metric = $state<keyof typeof metrics>("reach");
  const existing = $derived(data?.links.find((l) => l.media === media));
  const groups = $derived(
    data?.groups.filter((g) => g.dimension === dimension) ?? [],
  );
  const titles = $derived(
    new Map(
      data?.reels.map((p) => [p.id, p.day + " · " + p.title + " · " + p.id]),
    ),
  );
  const fmt = new Intl.NumberFormat("pl-PL", { maximumFractionDigits: 2 });
  const label = (s: string) => labels[s] ?? s;
  function describe(c: Cut) {
    return (
      "Szkic " +
      c.draft +
      " v" +
      c.revision +
      " · Studio v" +
      c.studio +
      " · " +
      label(c.template) +
      " · " +
      label(c.hook) +
      " · " +
      fmt.format(c.frames / 30) +
      " s · " +
      label(c.typography ?? "unknown")
    );
  }
  async function load(change?: object) {
    busy = true;
    error = notice = "";
    try {
      if (change) {
        await request("/api/content/reels", change);
        notice = "Zapisano lokalnie.";
        media = choice = "";
      }
      data = await request("/api/content/reels");
    } catch (e) {
      error = e instanceof Error ? e.message : "Błąd odczytu.";
    } finally {
      busy = false;
    }
  }
  function link() {
    const selected = data?.choices.find((c) => c.choice === choice);
    if (!media || !selected) return;
    void load({
      action: "link",
      media,
      choice,
      draft: selected.cut.draft,
      revision: selected.cut.revision,
      previous: existing?.version,
    });
  }
  onMount(() => {
    void load();
  });
</script>

<section>
  <h2>Wyniki zaakceptowanych montaży</h2>
  {#if error}<p class="error" role="alert">{error} Odśwież widok.</p>{/if}
  {#if busy || notice}<p role="status">{busy ? "Wczytuję…" : notice}</p>{/if}
  {#if data}
    {#if data.groups.length}
      <p>
        Każda powiązana rolka wnosi ostatni pomiar, także przy promocji. Różnice
        nie dowodzą wpływu montażu. Poniżej 3 pomiarów próba jest mała.
      </p>
      <div class="filters">
        <label
          >Porównaj<select bind:value={dimension}
            >{#each Object.entries(dimensions) as [key, title]}<option
                value={key}>{title}</option
              >{/each}</select
          ></label
        >
        <label
          >Miara<select bind:value={metric}
            >{#each Object.entries(metrics) as [key, title]}<option value={key}
                >{title}</option
              >{/each}</select
          ></label
        >
      </div>
      <table>
        <thead
          ><tr
            ><th>{dimensions[dimension]}</th><th>Mediana</th><th
              >Pomiary / rolki</th
            ></tr
          ></thead
        >
        <tbody>
          {#each groups as group}
            {@const stat = group[metric]}
            <tr
              ><th scope="row">{label(group.label)}</th><td
                >{stat.median === null
                  ? "—"
                  : fmt.format(
                      stat.median / (metric.endsWith("_ms") ? 1000 : 1),
                    )}</td
              >
              <td
                >{stat.n} / {group.posts}{#if stat.n < 3}<small
                    >{stat.n ? "Mała próba" : "Brak pomiarów"}</small
                  >{/if}</td
              ></tr
            >
          {/each}
        </tbody>
      </table>
    {:else}<p>Brak powiązanych rolek z aktualnym pomiarem.</p>{/if}
    <h3>Powiąż po ręcznej publikacji</h3>
    <p>
      Wybierz dokładnie ten montaż, który trafił na Instagram. Powiązanie nie
      uruchamia publikacji.
    </p>
    {#if !data.choices.length}
      <p>
        Zaimportuj historię konta i zaakceptuj montaż dla bieżącej wersji szkicu
        w dostępnym wyjeździe.
      </p>
    {:else if !data.reels.length && !data.links.some((l) => l.included)}
      <p>Brak rolek w ostatnich 2000 postach. Odśwież historię Instagrama.</p>
    {:else}
      <label
        >Rolka na Instagramie<select bind:value={media} disabled={busy}>
          <option value="">Wybierz rolkę</option>
          {#each data.reels as p}<option value={p.id}>{titles.get(p.id)}</option
            >{/each}
          {#each data.links.filter((l) => l.included && !titles.has(l.media)) as l}<option
              value={l.media}>{l.media}</option
            >{/each}
        </select></label
      >
      {#if existing}<p>Aktualne powiązanie · {describe(existing.cut)}</p>{/if}
      <label
        >Zaakceptowany montaż<select bind:value={choice} disabled={busy}>
          <option value="">Wybierz wersję</option>
          {#each data.choices as c}<option value={c.choice}
              >{c.day} · {c.title} · {describe(c.cut)}</option
            >{/each}
        </select></label
      >
      <button
        class="primary"
        onclick={link}
        disabled={busy || !choice || !media}
        >{existing ? "Zastąp powiązanie" : "Powiąż z rolką"}</button
      >
    {/if}
    {#if data.links.length}
      <h3>Powiązane publikacje ({data.links.length})</h3>
      {#each data.links as l}
        <article>
          <div>
            {titles.get(l.media) ?? l.media}<small>{describe(l.cut)}</small>
            {#if !l.included}<small
                >Poza analizą · ostatni wpis nie jest rolką.</small
              >{/if}
          </div>
          <button
            disabled={busy}
            onclick={() =>
              load({ action: "unlink", media: l.media, previous: l.version })}
            >Usuń powiązanie</button
          >
        </article>
      {/each}
    {/if}
  {/if}
</section>

<style>
  section {
    border: 1px solid var(--line);
    border-radius: 16px;
    background: white;
    padding: clamp(12px, 3vw, 26px);
    overflow-wrap: anywhere;
  }
  h2 {
    margin-top: 0;
  }
  h3 {
    margin-top: 2rem;
  }
  p,
  small {
    color: var(--sub);
    line-height: 1.55;
  }
  small {
    display: block;
  }
  .filters,
  article {
    display: flex;
    flex-wrap: wrap;
    gap: 12px;
    align-items: center;
    justify-content: space-between;
  }
  label {
    display: grid;
    gap: 5px;
    margin-bottom: 12px;
    font-size: 13px;
    min-width: 0;
    flex: 1 1 200px;
  }
  select {
    width: 100%;
    min-width: 0;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-variant-numeric: tabular-nums;
  }
  td,
  th {
    text-align: right;
    padding: 12px 4px;
    border-bottom: 1px solid var(--line);
  }
  th:first-child {
    text-align: left;
  }
  article {
    border-top: 1px solid var(--line);
    padding: 12px 0;
  }
  article div {
    flex: 1 1 260px;
  }
</style>
