<script lang="ts">
  import {
    rank,
    kindName,
    num,
    cover,
    type Board,
    type Group,
    type HistoryItem,
  } from "./content";
  let { board, pick }: { board: Board; pick: (p: HistoryItem) => void } =
    $props();
  const metrics = {
    reach: "Zasięg",
    rate: "Zapisania i udostępnienia / 1000",
    skip: "Pominięcia w 3 s (%)",
  };
  const dimensions = {
    topic: "Temat",
    format: "Format",
    skip: "Pominięcia rolek",
    hook: "Otwarcie (etykieta)",
  };
  const analysis = $derived(board.analysis);
  let metric = $state<keyof typeof metrics>("reach"),
    dimension = $state<Group["dimension"]>("topic"),
    kind = $state("");
  const formats = $derived([...new Set(analysis.groups.map((g) => g.kind))]);
  const groups = $derived(
    rank(
      analysis.groups.filter(
        (g) => g.dimension === dimension && (!kind || g.kind === kind),
      ),
      metric,
    ),
  );
  const size = (g: Group) =>
    g.stats[
      metric === "rate" ? "rate_n" : metric === "skip" ? "skip_n" : "reach_n"
    ];
  const max = $derived(Math.max(1, ...groups.map((g) => g.stats[metric] ?? 0)));
  const label = (g: Group) =>
    g.dimension === "format" ? kindName(g.kind) : g.label;
  const best = $derived(groups.find((g) => size(g) >= 3));
  const baseline = $derived(
    analysis.groups.find(
      (g) => g.dimension === "format" && g.kind === best?.kind,
    ),
  );
</script>

<div class="filters">
  <label
    >Porównaj<select bind:value={dimension}
      >{#each Object.entries(dimensions) as [key, title]}<option value={key}
          >{title}</option
        >{/each}</select
    ></label
  >
  <label
    >Format<select bind:value={kind}
      ><option value="">Wszystkie</option>{#each formats as f}<option value={f}
          >{kindName(f)}</option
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
{#if best}
  <section class="lead">
    <small>Pomysł do sprawdzenia · {analysis.year}</small>
    <h2>
      {label(best)}{dimension !== "format" ? " · " + kindName(best.kind) : ""}
    </h2>
    <p>
      {metrics[metric]} · mediana {num(best.stats[metric])} z {size(best)} pomiarów.
      {#if baseline && dimension !== "format"}Dla całego formatu {num(
          baseline.stats[metric],
        )} ({size(baseline)} pomiarów).{/if}
      {#if best.kind === "reel"}Przetestuj dwa otwarcia podobnych rolek.
        Porównaj pominięcia po 24 godzinach.
      {:else}Zmień pierwszy kadr w kolejnej serii. Porównaj zapisania na 1000
        odbiorców po 7 dniach.{/if}
    </p>
  </section>
{:else}
  <p>
    Za mało danych na rekomendację. Potrzebne są co najmniej trzy pomiary w
    jednej grupie. W Przeglądzie możesz uzupełnić tematy postów.
  </p>
{/if}
<section class="list">
  <h2>{metrics[metric]}</h2>
  <p class="foot">
    Mediany z ostatniego roku publikacji ({analysis.year ?? "brak danych"}).
    Pominięcia · mniej oznacza lepiej. Wykluczone promocje · {analysis.excluded}.
    Nieznany status promocji · {analysis.unknown}. Wiek postów jest różny.
    Przykład to post o największym zasięgu w grupie.
  </p>
  {#each groups as g}
    {@const example = board.history.find((p) => p.id === g.stats.example)}
    {@const image = example ? cover(example, board.history) : null}
    <article>
      {#if image}<img alt="" src={image} />{/if}
      <div class="summaryRow">
        <div class="heading">
          <strong>{label(g)}</strong><strong>{num(g.stats[metric])}</strong>
        </div>
        <div class="track">
          <span style:width={((g.stats[metric] ?? 0) / max) * 100 + "%"}></span>
        </div>
        <div class="context">
          {kindName(g.kind)} · pomiary {size(g)} z {g.stats.count}{size(g) < 3
            ? " · mała próba"
            : ""}
        </div>
        {#if example}<div class="example">{example.title}</div>{/if}
      </div>
      {#if example}<button onclick={() => pick(example)}>Zacznij szkic</button
        >{/if}
    </article>
  {:else}
    <p>
      Brak grup dla tych filtrów. Otwarcia wymagają zaimportowanych etykiet.
      Możesz też porównać rolki według pominięć.
    </p>
  {/each}
</section>

<style>
  .filters,
  .heading,
  article {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .filters {
    flex-wrap: wrap;
    margin: 20px 0;
  }
  label {
    font-size: 13px;
    font-weight: 600;
    color: var(--sub);
    flex: auto;
  }
  select {
    display: block;
    width: 100%;
    margin-top: 4px;
    padding: 10px;
    font: inherit;
    background: #fffefa;
    border: 1px solid var(--line);
    border-radius: 8px;
    color: var(--green);
  }
  .lead {
    padding: 24px;
    background: var(--green);
    border-radius: 16px;
    color: white;
  }
  .lead small {
    color: #ebc987;
  }
  .lead h2 {
    margin: 8px 0;
    overflow-wrap: anywhere;
  }
  .lead p {
    margin: 0;
    color: #e3ebe5;
    max-width: 76ch;
  }
  article {
    padding: 16px 0;
    border-top: 1px solid var(--line);
  }
  .foot {
    margin-bottom: 20px;
  }
  .summaryRow {
    flex: 1;
    min-width: 0;
  }
  .heading {
    justify-content: space-between;
    overflow-wrap: anywhere;
  }
  .track {
    height: 6px;
    margin: 6px 0;
  }
  .track span {
    height: 100%;
  }
  img {
    width: 60px;
    height: 80px;
    object-fit: cover;
    border-radius: 6px;
  }
  .context,
  .example {
    font-size: 13px;
    color: var(--sub);
  }
  .example {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  button {
    font-size: 13px;
  }
  @media (max-width: 600px) {
    article {
      flex-wrap: wrap;
    }
    button {
      width: 100%;
      padding: 6px;
    }
    .filters {
      display: grid;
      grid-template-columns: 1fr;
    }
    select {
      font-size: 14px;
    }
    .list {
      padding: 15px;
    }
  }
</style>
