<script lang="ts">
  import { onMount } from "svelte";
  import { request } from "./request";
  import { reelCaption, type Entry } from "./content";

  type Project = {
    trip: string;
    project: string;
    count: number;
    last: boolean;
  };
  const states = {
    ready: "Gotowy",
    rendering: "Trwa montaż…",
    failed: "Błąd renderowania",
    missing: "Brak pliku",
  };
  type Variant = {
    id: string;
    version: number;
    frames: number;
    template: string;
    state: keyof typeof states;
    link: string | null;
    audio: boolean;
    captions: boolean;
    accepted: boolean;
    draftRevision: string;
  };
  type Cut = {
    version: number;
    snapshot: number | null;
    binding: string;
    template: string;
    studio: string;
    variants: Variant[];
  };
  let { entry }: { entry: Entry } = $props();
  let projects = $state<Project[]>([]),
    selected = $state(0),
    cut = $state<Cut>();
  let error = $state(""),
    busy = $state(false),
    audio = $state("keep"),
    caption = $state(""),
    changeCaption = $state(false);
  let design = $state("LocationIntro");
  let open = $state(false);

  onMount(() => {
    void load();
  });
  async function load() {
    error = "";
    try {
      projects = (await request("/api/content/" + entry.id + "/studio"))
        .projects;
      selected = Math.max(
        0,
        projects.findIndex((p) => p.last),
      );
    } catch {
      error = "Nie udało się odczytać ustawień Studio.";
    }
  }
  async function run(kind: string, fields: object = {}) {
    if (busy) return;
    const project = projects[selected];
    busy = true;
    error = "";
    try {
      const action =
        kind === "open" || kind === "refresh"
          ? { kind: "open" }
          : { kind, binding: cut?.binding, ...fields };
      const current: Cut = await request("/api/content/" + entry.id + "/cut", {
        revision: entry.revision,
        trip: project.trip,
        project: project.project,
        action,
      });
      if (kind === "refresh" && current.binding !== cut?.binding) {
        throw Error("Projekt się zmienił. Odśwież montaż i sprawdź wersję.");
      }
      cut = current;
      if (kind === "save") {
        audio = "keep";
        changeCaption = false;
        caption = "";
      }
    } catch (e) {
      error = e instanceof Error ? e.message : "Sprawdź połączenie z Cinebase.";
    } finally {
      busy = false;
    }
  }
  $effect(() => {
    if (
      !open ||
      busy ||
      error ||
      !cut?.variants.some((v) => v.state === "rendering")
    )
      return;
    const timer = setTimeout(() => void run("refresh"), 5000);
    return () => clearTimeout(timer);
  });
</script>

<details bind:open>
  <summary>Pełny montaż w Cinebase</summary>
  <p>
    Pracujesz na zapisanej wersji szkicu. Zmiany montażu trafiają do projektu
    Studio. Nie uruchamiają publikacji.
  </p>
  {#if error}<p role="alert">{error}</p>{/if}
  {#if !projects.length}
    <p>Skonfiguruj projekt Studio i zatwierdź materiały w archiwum.</p>
    <button type="button" onclick={load}>Sprawdź połączenie</button>
  {:else}
    <fieldset disabled={busy}>
      <label
        >Wybór materiałów
        <select
          bind:value={selected}
          onchange={() => {
            cut = undefined;
            error = "";
            caption = "";
            changeCaption = false;
            audio = "keep";
          }}
        >
          {#each projects as item, i}<option value={i}
              >Wyjazd {item.trip} · projekt {item.project} · {item.count} ujęć</option
            >{/each}
        </select>
      </label>
      <button type="button" onclick={() => run("open")}
        >{cut ? "Odśwież montaż" : "Otwórz montaż"}</button
      >
      {#if cut}
        <a href={cut.studio} target="_blank" rel="noreferrer"
          >Edytuj ujęcia i muzykę w Studio ↗</a
        >
        <h3>{cut.snapshot ? "Montaż v" + cut.snapshot : "Nowy montaż"}</h3>
        <label
          >Dźwięk ujęć
          <select bind:value={audio}>
            <option value="keep">Bez zmian</option>
            <option value="original">Zastąp dźwiękiem z klipów</option>
            <option value="silent">Usuń dźwięk ujęć</option>
          </select>
        </label>
        <label class="tick"
          ><input type="checkbox" bind:checked={changeCaption} /> Zmień napis pierwszego
          ujęcia</label
        >
        {#if changeCaption}
          <label
            >Napis (do 120 bajtów, pusty usuwa tekst)<input
              value={caption}
              oninput={(event) => {
                const field = event.currentTarget;
                field.value = reelCaption(field.value);
                caption = field.value;
              }}
            /></label
          >
          <button
            type="button"
            onclick={() => (caption = reelCaption(entry.caption))}
            >Wstaw początek opisu szkicu</button
          >
        {/if}
        <button
          type="button"
          onclick={() =>
            run("save", { audio, caption: changeCaption ? caption : null })}
          >{cut.snapshot
            ? "Zapisz zmiany w Studio"
            : "Utwórz montaż z wyboru"}</button
        >
        {#if cut.snapshot}
          <label
            >Szablon otwarcia · {cut.template === "None"
              ? "brak"
              : cut.template}
            <select bind:value={design}>
              <option value="LocationIntro">Tytuł „W podróży”</option>
              <option value="PhotoReveal">Odsłonięcie zdjęcia</option>
              <option value="ExposureSettings">Parametry zdjęcia</option>
              <option value="None">Bez warstwy Remotion</option>
            </select>
          </label>
          <button type="button" onclick={() => run("template", { design })}
            >Zastosuj szablon</button
          >
          <button type="button" class="primary" onclick={() => run("render")}
            >Renderuj zapisaną wersję v{cut.snapshot}</button
          >
        {/if}
        {#if cut.variants.length}
          <h3>Warianty</h3>
          {#each cut.variants as v}
            <article>
              <strong>v{v.version} · {states[v.state]}</strong>
              <p>
                {(v.frames / 30).toFixed(1)} s · {v.template === "None"
                  ? "bez szablonu"
                  : v.template} · {v.audio ? "dźwięk" : "bez dźwięku"} · {v.captions
                  ? "napisy"
                  : "bez napisów"}
              </p>
              {#if v.accepted}<strong
                  >Wybrano do szkicu v{v.draftRevision}</strong
                >{/if}
              {#if v.link}<a href={v.link} target="_blank" rel="noreferrer"
                  >Obejrzyj film ↗</a
                >{/if}
              {#if v.state === "ready" && v.version === cut.snapshot && (!v.accepted || v.draftRevision !== entry.revision)}
                <button
                  type="button"
                  onclick={() => run("accept", { id: v.id })}
                  >Wybierz v{v.version} do szkicu</button
                >
              {/if}
            </article>
          {/each}
        {/if}
      {/if}
    </fieldset>
    {#if busy}<p role="status">Łączenie ze Studio…</p>{/if}
  {/if}
</details>

<style>
  details {
    margin-top: 1rem;
    border-top: 1px solid var(--line);
    padding-top: 1rem;
  }
  summary {
    cursor: pointer;
    font-weight: 650;
  }
  fieldset,
  article,
  label {
    display: grid;
    gap: 0.55rem;
    min-width: 0;
  }
  fieldset {
    border: 0;
    padding: 0;
  }
  article {
    background: #edf3ee;
    border-radius: 12px;
    padding: 1rem;
  }
  h3,
  p {
    margin: 0.5rem 0;
  }
  p,
  label,
  a {
    font-size: 0.9rem;
    line-height: 1.45;
  }
  a {
    color: inherit;
  }
  .tick {
    display: flex;
    align-items: center;
  }
  .tick input {
    width: auto;
  }
  select,
  input {
    width: 100%;
    min-width: 0;
  }
  [role="alert"] {
    color: #982f18;
  }
</style>
