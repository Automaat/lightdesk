<script lang="ts">
  import { request } from "./request";
  import TrendSource from "./TrendSource.svelte";
  import { status, type Trend, type Update } from "./radar";
  import { factors, metrics, formats, type Design } from "./experiments";

  type Idea = {
    untrusted_trend?: Trend;
    observation: string;
    limitation: string;
    design: Design;
    repeat_test: string | null;
  };
  type Report = Update & {
    state: "insufficient" | "observations";
    protocol: string;
    reference: {
      published_at: string;
      format: Design["format"];
      untrusted_title: string | null;
      untrusted_topic: string | null;
      withheld: string[];
    } | null;
    ideas: Idea[];
    youtube: {
      untrusted_title: string | null;
      published_at: string | null;
      fetched_at: string;
      views: number | null;
      hypothesis: string;
      test: string;
    } | null;
  };
  let {
    plan,
    bound,
  }: {
    plan: (design: Design, repeat: string | null) => void;
    bound: boolean;
  } = $props();
  const report: Promise<Report> = request("/api/experiments/strategy");
  const utc = (s: string) =>
    new Date(s).toLocaleString("pl-PL", {
      timeZone: "UTC",
      dateStyle: "medium",
      timeStyle: "short",
    }) + " UTC";
</script>

<section aria-label="Strategia redakcyjna">
  <h2>Co przetestować na Instagramie</h2>
  {#await report}
    <p role="status">Sprawdzam lokalne wyniki…</p>
  {:then data}
    <p class="foot">Radar trendów · {status(data)}</p>
    {#if data.radar_status === "fresh" || data.radar_status === "partial"}
      <p>
        {data.ideas.some((idea) => idea.untrusted_trend)
          ? "Z rynku wybieramy najnowsze źródło dla każdego tematu. Sprawdź treść przed użyciem."
          : "Brak źródeł dopasowanych do fotografii lub podróży."}
      </p>
    {/if}
    {#if data.state === "insufficient"}
      <p>
        Za mało danych do wyciągnięcia wniosków. {data.reference
          ? "Zacznij od testu na podstawie historii."
          : "Dodaj niepromowaną publikację z tytułem i datą."}
      </p>
    {/if}
    {#if data.reference}
      {@const ref = data.reference}
      <p class="foot">
        Punkt odniesienia · {formats[ref.format]} · {utc(ref.published_at)} ·
        <bdi>{ref.untrusted_title ?? "Tytuł ukryty"}</bdi>
        {#if ref.untrusted_topic}
          · Temat: <bdi>{ref.untrusted_topic}</bdi>
        {:else if ref.withheld.includes("untrusted_topic")}
          · Temat ukryty{/if}
      </p>
    {/if}
    {#if data.ideas.length}<p>{data.protocol}</p>{/if}
    {#each data.ideas as idea}
      {@const d = idea.design}
      <article>
        {#if idea.untrusted_trend}
          <h3>
            Radar · {idea.untrusted_trend.focus === "travel"
              ? "Podróże"
              : "Fotografia"}
          </h3>
          <TrendSource trend={idea.untrusted_trend} />
        {/if}
        <small>{formats[d.format]} · {factors[d.factor]}</small>
        <h3>Hipoteza · {d.hypothesis}</h3>
        <p>
          <strong>{idea.untrusted_trend ? "Dopasowanie" : "Obserwacja"}</strong>
          · {idea.observation}
        </p>
        <p class="foot">{idea.limitation}</p>
        <p>
          <strong>A</strong> · {d.variants[0]} <strong>B</strong> · {d
            .variants[1]}
        </p>
        <div class="line">
          <span>Porównaj · {metrics[d.metric]}</span>
          {#if bound}<button onclick={() => plan(d, idea.repeat_test)}
              >Przygotuj test</button
            >{/if}
        </div>
      </article>
    {/each}
    {#if data.youtube}
      {@const yt = data.youtube}
      <aside>
        <h3>YouTube · osobna obserwacja</h3>
        <p>
          <bdi>{yt.untrusted_title ?? "Tytuł niedostępny"}</bdi>
          {#if yt.published_at}
            · {utc(yt.published_at)}{/if}
          · Wyświetlenia: {yt.views?.toLocaleString("pl-PL") ?? "brak danych"}
        </p>
        <small>Katalog pobrany {utc(yt.fetched_at)}</small>
        <p>Hipoteza · {yt.hypothesis}</p>
        <p>{yt.test}</p>
      </aside>
    {/if}
  {:catch}
    <p role="alert">Nie udało się odczytać strategii. Odśwież wyniki.</p>
  {/await}
</section>

<style>
  article,
  aside {
    border-top: 1px solid currentColor;
    padding-block: 1rem;
    overflow-wrap: anywhere;
  }
  article h3 {
    margin: 0.4rem 0;
  }
  aside {
    margin-top: 1rem;
  }
  bdi {
    overflow-wrap: anywhere;
  }
</style>
