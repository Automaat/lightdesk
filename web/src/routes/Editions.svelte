<script lang="ts">
  import { request } from "./request";
  import { onMount } from "svelte";
  import EditionCard from "./EditionCard.svelte";
  import PrintFrame from "./PrintFrame.svelte";
  import { type Source, type Offer, master } from "./editions";
  let { campaigns, archive }: { campaigns: () => void; archive: () => void } =
    $props();
  let data = $state<{ sources: Source[]; offers: Offer[] }>(),
    example = $state<Offer>(),
    busy = $state(false),
    error = $state(""),
    notice = $state("");
  let selected = $state(""),
    filter = $state(""),
    title = $state(""),
    price = $state<number | undefined>(),
    kind = $state("print");
  let w = $state(450),
    h = $state(300),
    paper = $state(""),
    limit = $state<number | undefined>(),
    checkout = $state(false);
  let usage = $state(""),
    territory = $state(""),
    months = $state(12),
    exclusive = $state(false);
  const key = (s: Source) => [s.asset, s.revision, s.destination].join(":");
  let source = $derived(data?.sources.find((s) => key(s) === selected));
  let ppi = $derived(
    source?.width && source.height && w > 0 && h > 0
      ? Math.floor(
          Math.min(
            (source.width * 254) / (10 * w),
            (source.height * 254) / (10 * h),
          ),
        )
      : 0,
  );
  let destinations = $derived([
    ...new Set(data?.offers.map((o) => o.destination)),
  ]);
  let offers = $derived(
    data?.offers.filter((o) => !filter || o.destination === filter) ?? [],
  );
  async function load() {
    error = "";
    try {
      const value = await request("/api/editions");
      data = value;
      if (!source) selected = data?.sources[0] ? key(data.sources[0]) : "";
      if (!destinations.includes(filter)) filter = "";
    } catch (e) {
      error = e instanceof Error ? e.message : "Błąd połączenia.";
      data = undefined;
    }
  }
  onMount(() => {
    void load();
  });
  async function sample() {
    if (example) {
      example = undefined;
      return;
    }
    try {
      example = (await request("/api/editions/example/1")).offer;
    } catch {
      error = "Nie udało się pobrać przykładu.";
    }
  }
  async function save(file?: File) {
    if (!source || busy) return;
    busy = true;
    error = notice = "";
    try {
      if (file) {
        if (
          !file.size ||
          file.size > 128 * 1024 * 1024 ||
          file.type !== "image/jpeg"
        )
          throw Error("Wybierz JPEG do 128 MiB.");
        await request(master(source), file);
        notice = "Plik zgodny z eksportem Lightroom.";
      } else {
        const terms =
          kind === "print"
            ? {
                kind,
                width_mm: w,
                height_mm: h,
                paper: paper.trim(),
                limit: limit ?? null,
                checkout: source.kind === "product" && checkout,
              }
            : {
                kind,
                usage: usage.trim(),
                territory: territory.trim(),
                months,
                exclusive,
              };
        await request("/api/editions", {
          action: "create",
          asset: source.asset,
          revision: source.revision,
          destination: source.destination,
          design: {
            title: title.trim(),
            price_gr: Math.round((price ?? 0) * 100),
            terms,
          },
        });
        title = "";
        price = undefined;
        filter = source.destination;
        notice = "Zapisano szkic. Sprawdź ofertę przed zatwierdzeniem.";
      }
      await load();
    } catch (e) {
      error = e instanceof Error ? e.message : "Błąd połączenia.";
    } finally {
      busy = false;
    }
  }
</script>

<section aria-label="Wydruki i licencje">
  <div class="line">
    <strong>Oferty · {data?.offers.length ?? 0}</strong>
    <div class="buttons">
      <button onclick={sample}
        >{example ? "Ukryj przykład" : "Zobacz przykład"}</button
      >
      <button disabled={busy} onclick={() => load()}>Odśwież</button>
    </div>
  </div>
  <p class="foot">
    Oferty są prywatne. Test zakupu sprawdza cenę i nakład lokalnie. Płatności i
    publikację oferty obsługujesz osobno.
  </p>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <p role="status">{busy ? "Sprawdzam…" : notice}</p>
  {#if example}<EditionCard offer={example} refresh={load} />{/if}
  {#if data}
    {#if !data.sources.length}
      <div class="panel">
        <h2>Wybierz zdjęcie do kolekcji</h2>
        <ol>
          <li>
            W kampaniach dodaj adres galerii, produktu lub kontaktu i nadaj mu
            ID.
          </li>
          <li>
            W Archiwum wybierz eksport z Lightrooma. Potwierdź prawa do
            publikacji i powiązanie z tym samym ID portfolio.
          </li>
          <li>Wróć tutaj i wybierz dokładnie ten sam JPEG do sprawdzenia.</li>
        </ol>
        <div class="buttons">
          <button onclick={campaigns}>Adresy w portfolio</button><button
            onclick={archive}>Otwórz archiwum</button
          >
        </div>
      </div>
    {:else}
      <details class="panel" open={!data.offers.length}>
        <summary>Przygotuj ofertę</summary>
        <fieldset disabled={busy}>
          <label
            >Kadr i strona portfolio
            <select
              bind:value={selected}
              onchange={() => {
                checkout = false;
                notice = error = "";
              }}
            >
              {#each data.sources as s}
                <option value={key(s)}
                  >{s.destination} · Wyjazd #{s.trip} · Kadr #{s.asset}
                  {s.width ? "· JPEG sprawdzony" : ""}</option
                >
              {/each}
            </select>
          </label>
          {#if source}
            <p class="foot">{source.url}</p>
            <div class="editor">
              <div>
                {#if source.width && source.height}
                  <PrintFrame
                    src={master(source)}
                    width={kind === "print" && w > 0 ? w : source.width}
                    height={kind === "print" && h > 0 ? h : source.height}
                  />
                  <p>
                    {source.width} × {source.height} px{kind === "print"
                      ? " · " + ppi + " ppi"
                      : ""}
                  </p>
                  <p class="foot">
                    Makieta pokazuje kadr centralny. Kolor i papier sprawdź na
                    próbnym wydruku.
                  </p>
                {:else}
                  <img
                    src={"/api/archive/" +
                      source.trip +
                      "/preview/" +
                      source.asset +
                      "/" +
                      source.revision}
                    alt="Wybrany kadr"
                  />
                {/if}
              </div>
              {#if !source.width}
                <div>
                  <p>
                    Wybierz oryginalny eksport JPEG z Lightrooma (do 128 MiB).
                    Na Macu sprawdzimy zgodność pliku i rozdzielczość. Zachowamy
                    wymiary, skrót i mały podgląd.
                  </p>
                  <label
                    >Sprawdź JPEG<input
                      type="file"
                      accept="image/jpeg"
                      onchange={(e) => {
                        const f = e.currentTarget.files?.[0];
                        e.currentTarget.value = "";
                        if (f) void save(f);
                      }}
                    /></label
                  >
                </div>
              {:else}
                <form
                  onsubmit={(e) => {
                    e.preventDefault();
                    void save();
                  }}
                >
                  <label
                    >Typ oferty<select bind:value={kind}
                      ><option value="print">Wydruk</option><option
                        value="license">Licencja</option
                      ></select
                    ></label
                  >
                  <label
                    >Tytuł<input
                      bind:value={title}
                      maxlength="120"
                      required
                    /></label
                  >
                  {#if kind === "print"}
                    <div class="grid">
                      <label
                        >Szerokość (mm)<input
                          type="number"
                          bind:value={w}
                          required
                          min="30"
                          max="3000"
                        /></label
                      >
                      <label
                        >Wysokość (mm)<input
                          type="number"
                          bind:value={h}
                          required
                          min="30"
                          max="3000"
                        /></label
                      >
                    </div>
                    {#if ppi < 240}<p class="banner">
                        Wymagane 240 ppi. Zmniejsz format lub wybierz większy
                        eksport.
                      </p>{/if}
                    <label
                      >Papier<input
                        required
                        maxlength="120"
                        bind:value={paper}
                      /></label
                    >
                    <label
                      >Nakład<input
                        type="number"
                        min="1"
                        max="100000"
                        placeholder="Edycja otwarta"
                        bind:value={limit}
                      /></label
                    >
                    {#if source.kind === "product"}
                      <label class="check"
                        ><input type="checkbox" bind:checked={checkout} />Zakup
                        przez stronę produktu</label
                      >
                    {:else}<p class="foot">
                        Ten adres obsługuje wyceny. Aby testować zakup, użyj
                        strony produktu.
                      </p>{/if}
                  {:else}
                    <label
                      >Zakres wykorzystania<input
                        maxlength="120"
                        required
                        bind:value={usage}
                      /></label
                    >
                    <label
                      >Terytorium<input
                        maxlength="120"
                        required
                        bind:value={territory}
                      /></label
                    >
                    <label
                      >Okres (miesiące)<input
                        type="number"
                        min="1"
                        max="120"
                        required
                        bind:value={months}
                      /></label
                    >
                    <label class="check"
                      ><input
                        type="checkbox"
                        bind:checked={exclusive}
                      />Wyłączność</label
                    >
                  {/if}
                  <label
                    >Cena (PLN)<input
                      type="number"
                      step="0.01"
                      min="0.01"
                      max="10000000"
                      required
                      bind:value={price}
                    /></label
                  >
                  <button
                    class="primary"
                    disabled={kind === "print" && ppi < 240}
                    >Zapisz szkic</button
                  >
                </form>
              {/if}
            </div>
          {/if}
        </fieldset>
      </details>
    {/if}
    {#if destinations.length}
      <label
        >Kolekcja<select bind:value={filter}
          ><option value="">Wszystkie strony</option
          >{#each destinations as d}<option value={d}>{d}</option
            >{/each}</select
        ></label
      >
    {/if}
    {#each offers as o (o.id + "-" + o.version + "-" + o.state)}
      <EditionCard offer={o} refresh={load} />
    {/each}
  {/if}
</section>

<style>
  section {
    max-width: 900px;
    margin: auto;
    overflow-wrap: anywhere;
  }
  .panel {
    padding: 18px;
    border: 1px solid var(--line);
    border-radius: 16px;
    background: #fffefa;
    margin: 14px 0;
  }
  .line,
  .buttons {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
  .line {
    justify-content: space-between;
  }
  .buttons {
    justify-content: flex-start;
  }
  .grid,
  .editor {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 14px;
  }
  .editor {
    grid-template-columns: minmax(0, 36%) minmax(0, 1fr);
    gap: 22px;
  }
  p,
  li {
    margin: 10px 0;
  }
  .foot {
    font-size: 14px;
    color: var(--sub);
  }
  summary {
    cursor: pointer;
    font-weight: 600;
  }
  fieldset {
    border: 0;
    min-width: 0;
    margin: 0;
    padding: 0;
  }
  form {
    min-width: 0;
  }
  label {
    display: grid;
    gap: 5px;
    margin: 12px 0;
    min-width: 0;
  }
  .check {
    display: flex;
    gap: 8px;
    align-items: center;
  }
  input,
  select {
    min-width: 0;
    max-width: 100%;
    font-size: 16px;
    padding: 10px;
    color: inherit;
    background: white;
    border: 1px solid var(--line);
    border-radius: 9px;
  }
  input[type="checkbox"] {
    width: 20px;
    height: 20px;
    accent-color: var(--green);
  }
  img {
    width: 100%;
    border-radius: 10px;
  }
  @media (max-width: 620px) {
    .editor {
      grid-template-columns: minmax(0, 1fr);
      gap: 0;
    }
    .panel {
      padding: 14px;
    }
    button {
      font-size: 14px;
      padding: 10px;
    }
    .buttons {
      width: auto;
    }
    .editor > div:first-child {
      max-width: 290px;
      width: 100%;
      margin: auto;
    }
  }
</style>
