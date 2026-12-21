<script lang="ts">
  import { onMount } from "svelte";
  let { week }: { week: string } = $props();
  type Export = {
    day: number;
    receipt: string;
    expected: string;
    format: string;
    choices: { media: string; published: string }[];
  };
  type Result = {
    day: number;
    platform: string;
    published_at: string;
    windows: {
      hours: number;
      due: string;
      status: keyof typeof states;
      observed_at: string | null;
      instagram?: {
        reach: number | null;
        saves: number | null;
        shares: number | null;
      };
      youtube?: { views: number | null };
    }[];
  };
  const states = {
    pending: "Oczekuje",
    missing: "Brak pomiaru",
    late: "Pomiar opóźniony",
    observed: "Zmierzono",
  };
  const days = [
    "Poniedziałek",
    "Wtorek",
    "Środa",
    "Czwartek",
    "Piątek",
    "Sobota",
    "Niedziela",
  ];
  const stamp = (s: string) => new Date(s).toLocaleString("pl-PL");
  let data = $state<{ exports: Export[]; results: Result[] }>(),
    error = $state(""),
    busy = $state(false);
  let stories = $state<Record<string, string>>({}),
    dates = $state<Record<string, string>>({});
  export async function load(change?: object) {
    if (busy) return;
    busy = true;
    error = "";
    const url = "/api/plan/" + week;
    try {
      if (change) {
        const res = await fetch(url + "/manual", {
          method: "POST",
          headers: { "X-Lightdesk": "1", "Content-Type": "application/json" },
          body: JSON.stringify(change),
        });
        if (!res.ok) throw Error(await res.text());
      }
      const res = await fetch(url + "/results");
      if (!res.ok) throw Error(await res.text());
      data = await res.json();
    } catch (e) {
      error =
        e instanceof Error ? e.message : "Nie udało się odczytać wyników.";
    } finally {
      busy = false;
    }
  }
  onMount(() => {
    void load();
  });
  function link(item: Export, media: string, published: string) {
    if (
      confirm(
        "Potwierdzasz publikację tej wersji na Instagramie? ID " +
          media +
          " · " +
          stamp(published),
      )
    ) {
      void load({
        action: "confirm",
        expected: item.expected,
        receipt: item.receipt,
        media,
        published,
      });
    }
  }
</script>

{#if data?.exports.length || data?.results.length || error}
  <section aria-label="Wyniki tygodnia">
    <div class="line">
      <h2>Wyniki tygodnia</h2>
      <button disabled={busy} onclick={() => load()}>Sprawdź ponownie</button>
    </div>
    {#if error}<p role="alert" class="error">{error}</p>{/if}
    {#each data?.exports ?? [] as item (item.receipt)}
      <article>
        <strong>{days[item.day]} · Instagram · paczka pobrana</strong>
        {#if item.format === "story"}
          <p>
            Relacja · podaj rzeczywistą godzinę lokalną. Statystyki relacji nie
            są importowane.
          </p>
          <label
            >ID relacji <input
              bind:value={stories[item.receipt]}
              maxlength="64"
            /></label
          >
          <label
            >Czas publikacji <input
              type="datetime-local"
              step="1"
              bind:value={dates[item.receipt]}
            /></label
          >
          <button
            disabled={busy || !stories[item.receipt] || !dates[item.receipt]}
            onclick={() =>
              link(
                item,
                stories[item.receipt],
                new Date(dates[item.receipt]).toISOString(),
              )}>Potwierdź relację</button
          >
        {:else}
          <p>
            Po publikacji zaimportuj statystyki lub zsynchronizuj konto. Wybierz
            właściwy post po identyfikatorze i czasie.
          </p>
          {#each item.choices as post}
            <button
              disabled={busy}
              onclick={() => link(item, post.media, post.published)}
              >Potwierdź post {post.media} · {stamp(post.published)}</button
            >
          {/each}
        {/if}
        <button
          disabled={busy}
          onclick={() => {
            if (
              confirm(
                "Post nie został opublikowany? Zwolnisz blokadę wysyłki. Usuń niewykorzystaną paczkę.",
              )
            )
              void load({ action: "abandon", receipt: item.receipt });
          }}>Rezygnuję z paczki</button
        >
      </article>
    {/each}
    {#each data?.results ?? [] as result}
      <article>
        <strong
          >{days[result.day]} · {result.platform === "instagram"
            ? "Instagram"
            : "YouTube"} · opublikowano {stamp(result.published_at)}</strong
        >
        <div class="windows">
          {#each result.windows as w}
            <div>
              <b
                >{w.hours === 24 ? "24 h" : w.hours / 24 + " dni"} · {states[
                  w.status
                ]}</b
              >
              <small
                >{w.observed_at ? "Odczyt" : "Termin"} · {stamp(
                  w.observed_at ?? w.due,
                )}</small
              >
              {#if w.instagram}Zasięg {w.instagram.reach ?? "—"} · zapisy {w
                  .instagram.saves ?? "—"} · udostępnienia {w.instagram
                  .shares ?? "—"}
              {:else if w.youtube}Wyświetlenia {w.youtube.views ?? "—"}{/if}
            </div>
          {/each}
        </div>
      </article>
    {/each}
    {#if data?.results.length}<p class="foot">
        Pierwszy odczyt od terminu do kolejnego progu. Opóźnienie powyżej 12 h.
        Kreska oznacza brak danych. Wyświetlenia Shorts obejmują powtórki.
      </p>{/if}
  </section>
{/if}

<style>
  section {
    margin: 1rem 0;
    padding: 1rem;
    border: 1px solid var(--line);
    border-radius: 16px;
    background: #fffefa;
  }
  article {
    padding: 0.75rem 0;
    border-top: 1px solid var(--line);
  }
  .line {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
  }
  .windows {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 14rem), 1fr));
    gap: 0.75rem;
    margin-top: 0.75rem;
  }
  .windows div {
    background: #edf1eb;
    border-radius: 10px;
    padding: 0.75rem;
  }
  small {
    display: block;
    margin: 0.4rem 0;
  }
</style>
