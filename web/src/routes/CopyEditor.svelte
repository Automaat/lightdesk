<script lang="ts">
  type Fact = {
    trip: string;
    asset: string;
    revision: string;
    kind: string;
    topic: string;
    place: string;
    camera: string | null;
    exposure: string | null;
  };
  type Copy = { hook: string; caption: string; alt: string[]; cta: string };
  type Notes = {
    voice: string;
    visual: string[];
    technical: boolean;
    location: boolean;
    cue: [string, number] | null;
  };
  type Content = { notes: Notes; text: Copy };
  type Context = {
    binding: string;
    version: string;
    plan: string;
    approved: boolean;
    creative: string | null;
    facts: Fact[];
    provider: boolean;
    content: Content | null;
  };
  type Suggestion = {
    variants: Copy[];
    selected: number;
    style: { examples: number; hook_length: number | null; questions: number };
  };
  type Cue = { start_ms: number; text: string };
  let {
    week,
    slot,
    plan,
    generation,
  }: {
    week: string;
    slot: { day: number; language: string };
    plan: string;
    generation: number;
  } = $props();
  let lang = $state(""),
    revision = $state(0),
    ctx = $state<Context>(),
    data = $state<Content>(),
    busy = $state(false),
    error = $state(""),
    info = $state(""),
    saved = $state("");
  let choices = $state<Suggestion>(),
    cues = $state<Record<string, Cue[]>>({});
  let dirty = $derived(!!data && JSON.stringify(data) !== saved);
  let stale = $derived(!!ctx && revision !== generation);
  let complete = $derived(
    !!data?.text.caption.trim() && data.text.alt.every((a) => a.trim()),
  );
  let preview = $derived(
    data
      ? [data.text.hook, data.text.caption, data.text.cta]
          .filter((s) => s.trim())
          .join("\n\n")
      : "",
  );
  async function api(suffix: string, language: string, body?: object) {
    const url =
      "/api/plan/" +
      week +
      "/copy/" +
      slot.day +
      suffix +
      "?language=" +
      language;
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
      throw Error((await r.text()) || "Nie udało się odczytać tekstu.");
    return r.json();
  }
  async function run(task: () => Promise<void>) {
    if (busy) return;
    busy = true;
    error = info = "";
    try {
      await task();
    } catch (e) {
      error = e instanceof Error ? e.message : "Błąd połączenia.";
    } finally {
      busy = false;
    }
  }
  function load(language: string) {
    if (dirty && !confirm("Odrzucić niezapisane zmiany?")) return;
    const initial = generation;
    void run(async () => {
      const result: Context = await api("", language);
      if (result.plan !== plan) throw Error("Zmieniono plan. Odśwież tydzień.");
      const empty = result.facts.map(() => "");
      data = result.content ?? {
        notes: {
          voice: "",
          visual: [...empty],
          technical: false,
          location: false,
          cue: null,
        },
        text: { hook: "", caption: "", alt: empty, cta: "" },
      };
      lang = language;
      ctx = result;
      revision = initial;
      saved = JSON.stringify(data);
      choices = undefined;
      cues = {};
    });
  }
  function speech(asset: string) {
    void run(async () => {
      cues[asset] = (
        await api("/speech", lang, { binding: ctx?.binding, asset })
      ).cues;
    });
  }
  function suggest(provider = false) {
    if (
      provider &&
      !confirm(
        "Przekazać modelowi na Macu język, cel, statystyki stylu oraz trzy pary otwarć i zakończeń? Zdjęcia, opisy i notatki pozostają w Lightdesk.",
      )
    )
      return;
    void run(async () => {
      choices = await api("/draft", lang, {
        binding: ctx?.binding,
        notes: data?.notes,
        provider,
      });
    });
  }
  function use(text: Copy) {
    if (!data) return;
    if (
      (preview || data.text.alt.some(Boolean)) &&
      !confirm("Zastąpić bieżący tekst i opisy alternatywne tym wariantem?")
    )
      return;
    data.text = { ...text, alt: [...text.alt] };
    info = "";
  }
  function save(approve: boolean) {
    if (!ctx || !data || stale) return;
    if (
      approve &&
      !confirm(
        "Potwierdzasz fakty, autorstwo wypowiedzi, zgodność z kadrami i język tekstu? To akceptacja redakcyjna bez publikacji.",
      )
    )
      return;
    const content = data,
      review = ctx;
    void run(async () => {
      const result = await api("", lang, {
        binding: review.binding,
        expected: review.version,
        content,
        approve,
      });
      review.version = result.version;
      review.approved = result.approved;
      saved = JSON.stringify(content);
      info = approve
        ? "Tekst zatwierdzony. Nic nie opublikowano."
        : "Szkic zapisany na tym komputerze.";
    });
  }
</script>

<details
  ontoggle={(e) => {
    if (e.currentTarget.open && !ctx) load(slot.language);
  }}
>
  <summary>Tekst publikacji · PL / EN</summary>
  <div class="line">
    {#each ["pl", "en"] as language}<button
        disabled={busy}
        class:primary={lang === language}
        aria-pressed={lang === language}
        onclick={() => load(language)}
        >{language === "pl" ? "Polski" : "English"}</button
      >{/each}
    <button disabled={busy} onclick={() => load(lang || slot.language)}
      >Wczytaj ponownie</button
    >
  </div>
  {#if busy}<p role="status">Przetwarzam tekst…</p>{/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if stale}<p class="banner">
      Zmieniono wariant. Skopiuj niezapisany tekst i wczytaj nowe źródła.
    </p>{/if}
  {#if ctx && data}
    {@const edit = data}
    <small
      >{dirty
        ? "Niezapisane zmiany"
        : ctx.approved
          ? "Tekst zatwierdzony"
          : "Szkic"} · {lang.toUpperCase()}</small
    >
    <fieldset disabled={busy || stale} oninput={() => (info = "")}>
      <details open oninput={() => (choices = undefined)}>
        <summary>Źródła prywatne i notatki</summary>
        <p class="foot">
          {ctx.creative
            ? "Wersja Cinebase · " + ctx.creative.slice(0, 12)
            : "Kadr z zatwierdzonego planu. Wybór wariantu otworzy osobny tekst."}
          Wpisuj tekst w wybranym języku. Propozycje wykorzystują Twoje słowa bez
          tłumaczenia.
        </p>
        {#each ctx.facts as f, i}
          <div class="source">
            <img
              alt=""
              src={"/api/archive/" +
                f.trip +
                "/preview/" +
                f.asset +
                "/" +
                f.revision}
            />
            <div>
              <strong>{i + 1} · Wyjazd #{f.trip} · Kadr #{f.asset}</strong>
              <div class="foot">
                Wersja {f.revision.slice(0, 10)} · {f.place ||
                  "Miejsce nieznane"} · {f.topic || "Brak tematu"}
              </div>
              <div class="foot">
                {f.camera || "Brak modelu aparatu"} · {f.exposure ||
                  "Brak danych ekspozycji"}
              </div>
            </div>
          </div>
          <label
            >Co widać w kadrze #{f.asset}?<textarea
              rows="2"
              maxlength="500"
              bind:value={edit.notes.visual[i]}
              placeholder="Opisz tylko widoczne szczegóły."
            ></textarea></label
          >
          {#if f.kind === "video"}
            <button onclick={() => speech(f.asset)}
              >Pokaż wypowiedzi z #{f.asset}</button
            >
            {#if cues[f.asset]}
              <p class="foot">
                Transkrypcja jest automatyczna. Sprawdź słowa i osobę mówiącą.
              </p>
              <div class="clips">
                {#each cues[f.asset] as cue}
                  <button
                    onclick={() => {
                      if (
                        !edit.notes.voice ||
                        confirm("Zastąpić notatkę wybraną wypowiedzią?")
                      ) {
                        edit.notes.voice = cue.text;
                        edit.notes.cue = [f.asset, cue.start_ms];
                        choices = undefined;
                      }
                    }}>{(cue.start_ms / 1000).toFixed(1)} s · {cue.text}</button
                  >
                {:else}<p>Brak wypowiedzi.</p>{/each}
              </div>
            {/if}
          {/if}
        {/each}
        <label
          >Twoja notatka lub transkrypcja głosowa<textarea
            maxlength="1000"
            rows="3"
            bind:value={edit.notes.voice}
            oninput={() => (edit.notes.cue = null)}
            placeholder="Wklej słowa, które chcesz wykorzystać."
          ></textarea></label
        >
        {#if edit.notes.cue}<div class="foot">
            Źródło notatki · #{edit.notes.cue[0]} · {edit.notes.cue[1] / 1000} s
          </div>{/if}
        <label class="check"
          ><input
            type="checkbox"
            bind:checked={edit.notes.technical}
          />Uwzględnij dostępne dane aparatu</label
        >
        <label class="check"
          ><input
            type="checkbox"
            bind:checked={edit.notes.location}
          />Uwzględnij wpisane miejsca</label
        >
        {#if !edit.notes.voice.trim() && !edit.notes.visual.some( (t) => t.trim() )}<p
            class="foot"
          >
            Brak opisu sceny i osobistej relacji. Dostaniesz ogólne propozycje
            bez dopisywania wydarzeń.
          </p>{/if}
        <div class="line">
          <button onclick={() => suggest()}>Zaproponuj 3 warianty</button>
          {#if ctx.provider}<button onclick={() => suggest(true)}
              >Poproś model o wybór</button
            >{/if}
        </div>
        {#if choices}
          <p class="foot">
            Styl · zatwierdzone teksty w tym języku · {choices.style
              .examples}{choices.style.hook_length !== null
              ? " · średnia długość otwarcia " +
                choices.style.hook_length +
                " znaków"
              : ""}
          </p>
          {#each choices.variants as v, i}
            <div class="option">
              <strong
                >{i === choices.selected ? "Propozycja · " : ""}{v.hook}</strong
              >
              <p>
                {v.caption ||
                  "Brak opisu. Uzupełnij notatkę lub tekst poniżej."}
              </p>
              <p>{v.cta}</p>
              <button onclick={() => use(v)}>Użyj wariantu {i + 1}</button>
            </div>
          {/each}
        {/if}
      </details>
      <label
        >Otwarcie<input bind:value={edit.text.hook} maxlength="240" /></label
      >
      <label
        >Opis<textarea bind:value={edit.text.caption} rows="5" maxlength="2200"
        ></textarea></label
      >
      <label
        >Wezwanie do działania<input
          bind:value={edit.text.cta}
          maxlength="300"
        /></label
      >
      {#each ctx.facts as f, i}
        <label
          >Tekst alternatywny · {i + 1} · #{f.asset}<textarea
            rows="2"
            bind:value={edit.text.alt[i]}
            maxlength="800"
          ></textarea></label
        >
      {/each}
      <details>
        <summary>Podgląd tekstu · {Array.from(preview).length} znaków</summary>
        <p>{preview}</p>
      </details>
      {#if !complete}<p class="foot">
          Do zatwierdzenia uzupełnij opis i tekst alternatywny każdego kadru.
        </p>{/if}
      <div class="line">
        <button onclick={() => save(false)}>Zapisz szkic</button><button
          class="primary"
          disabled={!complete}
          onclick={() => save(true)}>Zatwierdź tekst</button
        >
      </div>
    </fieldset>
    {#if info}<p role="status">{info}</p>{/if}
  {/if}
</details>

<style>
  details {
    border-top: 1px solid var(--line);
    margin: 14px 0;
    padding-top: 12px;
    overflow-wrap: anywhere;
  }
  summary {
    cursor: pointer;
    color: var(--green);
    font-weight: 550;
  }
  fieldset {
    padding: 0;
    margin: 0;
    border: 0;
    min-width: 0;
  }
  .source,
  .line {
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 12px 0;
  }
  .line {
    flex-wrap: wrap;
  }
  img {
    width: 72px;
    height: 72px;
    object-fit: cover;
    border-radius: 8px;
  }
  label {
    display: grid;
    gap: 5px;
    margin: 10px 0;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  textarea,
  input {
    font: inherit;
    color: inherit;
    min-width: 0;
    border: 1px solid var(--line);
    padding: 10px;
    border-radius: 8px;
    resize: vertical;
    max-width: 100%;
  }
  input[type="checkbox"] {
    accent-color: var(--green);
    width: 18px;
    height: 18px;
  }
  .clips {
    display: grid;
    gap: 6px;
    max-height: 210px;
    overflow: auto;
  }
  .clips button {
    text-align: left;
  }
  .option {
    background: #f5f4ed;
    padding: 14px;
    margin: 12px 0;
    border-radius: 10px;
  }
  p {
    white-space: pre-wrap;
  }
  @media (max-width: 500px) {
    input,
    textarea {
      font-size: 16px;
    }
    button {
      font-size: 14px;
      padding: 10px;
    }
  }
</style>
