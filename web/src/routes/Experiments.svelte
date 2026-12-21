<script lang="ts">
  import { onMount, tick } from "svelte";
  import References from "./References.svelte";
  import Strategy from "./Strategy.svelte";
  import {
    factors,
    metrics,
    formats,
    format,
    type Design,
  } from "./experiments";
  const reasons = {
    paid: "Płatna promocja",
    unknown: "Sprawdź promocję",
    format: "Inny format",
    window: "Brak pomiaru po 7 dniach",
    metric: "Brak wyniku",
    reach: "Brak dodatniego zasięgu",
    missing: "Brak spójnych danych",
  };
  const examples: Record<Design["factor"], [string, string]> = {
    opening: ["Od gotowego zdjęcia", "Od sceny w terenie"],
    exif: ["Z parametrami zdjęcia", "Bez parametrów"],
    series: ["Część serii", "Osobna historia"],
    presence: ["Fotograf w kadrze", "Sam krajobraz"],
    timing: ["Rano", "Wieczorem"],
  };
  type Post = {
    media_id: string;
    title: string;
    format: string;
    published_at: string;
    boosted: boolean | null;
  };
  type Arm = {
    n: number;
    median: number | null;
    min: number | null;
    max: number | null;
    observations: {
      id: string;
      published: string | null;
      observed: string | null;
      value: number | null;
      reason: keyof typeof reasons | null;
    }[];
  };
  type Test = {
    id: string;
    version: string;
    design: Design;
    cohorts: { groups: string[][]; organic: string[] };
    created: string;
    updated: string;
    arms: Arm[];
    repeat: number | null;
  };
  let { posts, sample }: { posts: Post[]; sample: boolean } = $props();
  let data = $state<{ tests: Test[]; bound: boolean }>(),
    error = $state(""),
    busy = $state(false),
    message = $state("");
  let editing = $state(false),
    selected = $state<Test>(),
    draft = $state<Design>({
      hypothesis: "",
      metric: "saves",
      factor: "opening",
      format: "reel",
      variants: [...examples.opening],
    });
  let picks = $state<Record<string, string>>({}),
    confirmed = $state<Record<string, boolean>>({}),
    search = $state(""),
    limit = $state(15);
  let editor = $state<HTMLInputElement>();
  const time = (d: string) =>
    new Date(d).toLocaleString("pl-PL", {
      dateStyle: "medium",
      timeStyle: "short",
    });
  let catalog = $derived(new Map(posts.map((p) => [p.media_id, p])));
  let candidates = $derived(
    posts.filter(
      (p) =>
        p.format === draft.format &&
        p.boosted !== true &&
        (p.title + " " + p.media_id)
          .toLowerCase()
          .includes(search.trim().toLowerCase()),
    ),
  );
  let chosen = $derived(Object.keys(picks).filter((id) => picks[id]));
  let exclusions = $derived(
    new Map(
      selected?.arms.flatMap((arm) =>
        arm.observations.map((row) => [row.id, row.reason] as const),
      ),
    ),
  );
  let unavailable = $derived(
    chosen.filter(
      (id) =>
        !catalog.has(id) ||
        catalog.get(id)?.boosted === true ||
        catalog.get(id)?.format !== draft.format,
    ),
  );
  let groups = $derived(
    ["A", "B"].map((key) => chosen.filter((id) => picks[id] === key)),
  );
  async function load(change?: object) {
    if (busy) return;
    busy = true;
    error = message = "";
    try {
      if (change) {
        if (sample) throw Error("Przykład jest tylko do odczytu.");
        const res = await fetch("/api/experiments", {
          method: "POST",
          headers: { "X-Lightdesk": "1", "Content-Type": "application/json" },
          body: JSON.stringify(change),
        });
        if (!res.ok) throw Error(await res.text());
        editing = false;
        message = "Zapisano zmiany.";
      }
      const res = await fetch("/api/experiments?sample=" + sample);
      if (!res.ok) throw Error(await res.text());
      data = await res.json();
    } catch (e) {
      error = e instanceof Error ? e.message : "Błąd połączenia.";
    } finally {
      busy = false;
    }
  }
  onMount(() => {
    void load();
  });
  async function open(test?: Test, proposal?: Design) {
    selected = test;
    draft = test
      ? structuredClone($state.snapshot(test.design))
      : (proposal ?? {
          hypothesis: "",
          metric: "saves",
          factor: "opening",
          format: "reel",
          variants: [...examples.opening],
        });
    picks = {};
    confirmed = {};
    search = "";
    limit = 15;
    error = message = "";
    test?.cohorts.groups.forEach((g, i) =>
      g.forEach((id) => (picks[id] = i ? "B" : "A")),
    );
    test?.cohorts.organic.forEach((id) => (confirmed[id] = true));
    editing = true;
    await tick();
    editor?.focus();
  }
  function plan(design: Design, repeat: string | null) {
    const original = data?.tests.find((test) => test.id === repeat);
    if (repeat && !original) {
      error = "Test źródłowy jest niedostępny. Odśwież wyniki.";
      return;
    }
    const draft = structuredClone(design);
    if (original) draft.variants = [...original.design.variants];
    void open(undefined, draft);
  }
  function save() {
    const cohorts = { groups, organic: chosen.filter((id) => confirmed[id]) };
    void load(
      selected
        ? {
            action: "assign",
            id: selected.id,
            version: selected.version,
            cohorts,
          }
        : {
            action: "create",
            design: {
              ...draft,
              hypothesis: draft.hypothesis.trim(),
              variants: draft.variants.map((s) => s.trim()),
            },
            cohorts,
          },
    );
  }
</script>

<section aria-label="Eksperymenty">
  <div class="line top">
    <strong
      >{sample ? "Przykładowy test" : "Twoje testy"} · {data?.tests.length ??
        0}</strong
    >
    <div class="line">
      <button disabled={busy} onclick={() => load()}>Odśwież wyniki</button>
      {#if data?.bound && !sample && !editing}<button
          class="primary"
          disabled={busy}
          onclick={() => open()}>Nowy test</button
        >{/if}
    </div>
  </div>
  <p class="foot">
    Porównuj jeden element w tym samym formacie. Liczymy mediany na podstawie
    pomiaru po 7 dniach (±12 godzin). Zapisy, udostępnienia i obserwacje
    przeliczamy na 1000 odbiorców.
  </p>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <p role="status">{busy ? "Aktualizuję…" : message}</p>
  {#if !sample && data && !busy && !editing && !error}
    <Strategy {plan} bound={data.bound} />
  {/if}
  {#if editing}
    <article>
      <h2>{selected ? "Zmień grupy" : "Zaplanuj test"}</h2>
      <fieldset disabled={busy || !!selected}>
        <label
          >Hipoteza<input
            bind:this={editor}
            bind:value={draft.hypothesis}
            placeholder="Czy zdjęcia z EXIF częściej trafiają do zapisanych?"
            maxlength="240"
          /></label
        >
        <div class="grid">
          <label
            >Porównaj<select
              bind:value={draft.factor}
              onchange={(e) =>
                (draft.variants = [
                  ...examples[e.currentTarget.value as Design["factor"]],
                ])}
              >{#each Object.entries(factors) as [key, title]}<option
                  value={key}>{title}</option
                >{/each}</select
            ></label
          >
          <label
            >Format<select
              bind:value={draft.format}
              onchange={() => {
                picks = {};
                confirmed = {};
                if (draft.metric === "watch") draft.metric = "saves";
              }}
              >{#each Object.entries(formats) as [key, title]}<option
                  value={key}>{title}</option
                >{/each}</select
            ></label
          >
          <label
            >Wynik<select bind:value={draft.metric}
              >{#each Object.entries(metrics) as [key, title]}{#if key !== "watch" || ["reel", "video"].includes(draft.format)}<option
                    value={key}>{title}</option
                  >{/if}{/each}</select
            ></label
          >
        </div>
        <div class="grid">
          {#each ["A", "B"] as key, i}<label
              >Wariant {key}<input
                maxlength="80"
                bind:value={draft.variants[i]}
              /></label
            >{/each}
        </div>
      </fieldset>
      <fieldset disabled={busy}>
        <legend
          >Grupa A · {groups[0].length} &nbsp; Grupa B · {groups[1]
            .length}</legend
        >
        <p class="foot">
          Możesz najpierw zapisać hipotezę i dodać posty później. Oznacz tylko
          publikacje, które nie były promowane.
        </p>
        <input
          type="search"
          aria-label="Szukaj publikacji"
          placeholder="Szukaj po tytule lub ID"
          bind:value={search}
        />
        {#each unavailable as id}<button onclick={() => delete picks[id]}
            >Usuń niedostępny post #{id} z grupy</button
          >{/each}
        {#each candidates.slice(0, limit) as p (p.media_id)}
          {@const id = p.media_id}
          {@const reason = exclusions.get(id)}
          <div class="line top post">
            <div class="title">
              {p.title}
              <div class="foot">{time(p.published_at)} · #{id}</div>
              {#if reason && ["paid", "missing", "format"].includes(reason)}
                <div class="error">{reasons[reason]} · wybierz „Pomiń”.</div>
              {/if}
            </div>
            <select
              aria-label={"Grupa dla #" + id}
              value={picks[id] ?? ""}
              onchange={(e) => (picks[id] = e.currentTarget.value)}
              ><option value="">Pomiń</option><option value="A">A</option
              ><option value="B">B</option></select
            >
            {#if picks[id] && p.boosted === null}<label class="check"
                ><input
                  type="checkbox"
                  bind:checked={confirmed[id]}
                />Potwierdzam brak promocji #{id}</label
              >{/if}
          </div>
        {:else}<p class="foot">Brak pasujących publikacji.</p>{/each}
        {#if candidates.length > limit}<button onclick={() => (limit += 15)}
            >Pokaż więcej</button
          >{/if}
        {#if chosen.length > 200}
          <p role="alert" class="error">Wybierz maksymalnie 200 postów.</p>
        {/if}
        <div class="line">
          <button
            class="primary"
            disabled={!draft.hypothesis.trim() ||
              draft.variants.some((s) => !s.trim()) ||
              chosen.length > 200}
            onclick={save}>{selected ? "Zapisz grupy" : "Zapisz test"}</button
          >
          <button onclick={() => (editing = false)}>Anuluj</button>
        </div>
      </fieldset>
    </article>
  {:else if data}
    {#each data.tests as t (t.id)}
      <article>
        <small
          >{factors[t.design.factor]} · {formats[t.design.format]} · {sample
            ? "Demo"
            : "#" + t.id}</small
        >
        <h2>{t.design.hypothesis}</h2>
        <p>{metrics[t.design.metric]} · mediana i zakres wyników</p>
        <div class="grid">
          {#each t.arms as arm, i}
            <div class="arm">
              <strong>{i ? "B" : "A"} · {t.design.variants[i]}</strong>
              <b>{format(arm.median)}</b>
              <span
                >{format(arm.min)} – {format(arm.max)} · {arm.n} z {arm
                  .observations.length} postów</span
              >
            </div>
          {/each}
        </div>
        {#if t.repeat !== null}
          <p class="signal">
            Warto powtórzyć wariant „{t.design.variants[t.repeat]}”. To
            obserwacja z Twoich postów. Na wynik mogły wpłynąć też temat i pora
            publikacji.
          </p>
        {:else}<p class="foot">
            {t.arms.some((a) => a.n < 3 || a.n !== a.observations.length)
              ? "Za mało danych. Potrzeba co najmniej 3 postów w każdej grupie i wyników dla wszystkich wybranych publikacji."
              : "Zakresy wyników się pokrywają. Brak wskazania do planu."}
          </p>{/if}
        <details>
          <summary>Pomiary i wykluczenia</summary>
          <p class="foot">
            Test od {time(t.created)} · ostatnia edycja {time(t.updated)}
          </p>
          {#each t.arms as arm, i}{#each arm.observations as row}
              <div class="post">
                <strong
                  >{i ? "B" : "A"} · {catalog.get(row.id)?.title ??
                    "#" + row.id}</strong
                >
                · {row.reason ? reasons[row.reason] : format(row.value)}
                {#if row.published && row.observed}<div class="foot">
                    Publikacja {time(row.published)} · pomiar {time(
                      row.observed,
                    )}
                  </div>{/if}
              </div>
            {/each}{/each}
        </details>
        {#if !sample}<div class="line">
            <button disabled={busy} onclick={() => open(t)}>Zmień grupy</button>
            <button
              disabled={busy}
              onclick={() => {
                if (
                  confirm(
                    "Usunąć ten test? Statystyki postów pozostaną bez zmian.",
                  )
                )
                  void load({ action: "remove", id: t.id, version: t.version });
              }}>Usuń test</button
            >
          </div>{/if}
      </article>
    {:else}<p class="banner">
        {data.bound
          ? "Zacznij od jednego pytania, na przykład czy pokazanie gotowego zdjęcia na początku rolki zwiększa liczbę zapisów."
          : "Zaimportuj własne wyniki lub połącz Instagram, aby zapisać test."}
      </p>{/each}
  {/if}
  <References />
</section>

<style>
  section {
    max-width: 820px;
    margin: auto;
    overflow-wrap: anywhere;
  }
  article {
    background: #fffefa;
    padding: 20px;
    border: 1px solid var(--line);
    border-radius: 16px;
    margin: 18px 0;
  }
  h2 {
    margin: 8px 0 12px;
  }
  .line {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
    margin: 8px 0;
  }
  .top {
    justify-content: space-between;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(190px, 100%), 1fr));
    gap: 10px;
    margin: 12px 0;
  }
  .arm {
    background: #f3f2ed;
    border-radius: 10px;
    padding: 13px;
    font-size: 14px;
  }
  b {
    display: block;
    font-size: 32px;
    margin: 6px 0;
  }
  .signal {
    background: #e5eee6;
    padding: 12px;
    border-radius: 10px;
  }
  summary {
    cursor: pointer;
    min-height: 44px;
    padding: 12px 0;
  }
  fieldset {
    border: 0;
    min-width: 0;
    margin: 10px 0;
    padding: 0;
  }
  label {
    display: grid;
    gap: 4px;
    min-width: 0;
  }
  input,
  select {
    min-width: 0;
    max-width: 100%;
    font: inherit;
    font-size: 16px;
    color: inherit;
    background: white;
    padding: 10px;
    border: 1px solid var(--line);
    border-radius: 8px;
  }
  input[type="search"] {
    width: 100%;
    margin: 12px 0;
  }
  input[type="checkbox"] {
    width: 20px;
    height: 20px;
    accent-color: var(--green);
  }
  .check {
    display: flex;
    align-items: center;
    flex-basis: 100%;
  }
  .title {
    flex: 1;
    min-width: 110px;
  }
  .post {
    padding: 10px 0;
    border-top: 1px solid var(--line);
  }
  @media (max-width: 520px) {
    article {
      padding: 13px;
    }
    .arm {
      padding: 10px;
    }
    button {
      padding: 10px;
      font-size: 14px;
    }
  }
</style>
