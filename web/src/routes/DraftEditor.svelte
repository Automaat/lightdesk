<script lang="ts">
  import { onMount, untrack } from "svelte";
  import ReelCut from "./ReelCut.svelte";
  import {
    cover,
    formats,
    stages,
    type Draft,
    type Entry,
    type HistoryItem,
  } from "./content";
  let {
    value,
    existing,
    history,
    save,
    close,
  }: {
    value: Draft;
    existing?: Entry;
    history: HistoryItem[];
    save: (change: object, day?: string) => Promise<void>;
    close: () => void;
  } = $props();
  let draft = $state<Draft>(untrack(() => ({ ...value })));
  let modal: HTMLDialogElement;
  let error = $state(""),
    busy = $state(false);
  const source = $derived(history.find((p) => p.id === draft.source));
  const own = $derived(
    draft.jpeg !== undefined
      ? draft.jpeg
        ? "data:image/jpeg;base64," + draft.jpeg
        : null
      : existing?.cover
        ? cover(existing, history)
        : null,
  );
  const preview = $derived(own ?? (source ? cover(source, history) : null));
  onMount(() => modal.showModal());
  async function submit(remove = false) {
    if (busy) return;
    if (remove && !confirm("Usunąć ten szkic razem z jego okładką?")) return;
    busy = true;
    error = "";
    try {
      const payload = existing
        ? {
            id: existing.id,
            revision: existing.revision,
            ...(remove ? { action: "remove" } : { action: "edit", draft }),
          }
        : { action: "add", drafts: [draft] };
      await save(payload, remove ? undefined : draft.day);
    } catch (e) {
      error = e instanceof Error ? e.message : "Nie udało się zapisać szkicu.";
    } finally {
      busy = false;
    }
  }
  async function selectCover(input: HTMLInputElement) {
    const file = input.files?.[0];
    input.value = "";
    if (!file) return;
    busy = true;
    error = "";
    try {
      if (file.type !== "image/jpeg" || file.size > 32 * 1024 * 1024)
        throw Error();
      const image = await createImageBitmap(file);
      try {
        const scale = Math.min(1, 900 / image.width, 1200 / image.height);
        const canvas = document.createElement("canvas");
        canvas.width = Math.max(1, Math.round(image.width * scale));
        canvas.height = Math.max(1, Math.round(image.height * scale));
        const ctx = canvas.getContext("2d");
        if (!ctx) throw Error();
        ctx.drawImage(image, 0, 0, canvas.width, canvas.height);
        draft.jpeg = canvas.toDataURL("image/jpeg", 0.84).split(",")[1];
      } finally {
        image.close();
      }
    } catch {
      error = "Wybierz prawidłowy plik JPEG do 32 MB.";
    } finally {
      busy = false;
    }
  }
</script>

<dialog
  bind:this={modal}
  aria-labelledby="edit-title"
  oncancel={(e) => {
    e.preventDefault();
    if (!busy) close();
  }}
>
  <form
    onsubmit={(e) => {
      e.preventDefault();
      void submit();
    }}
  >
    <fieldset disabled={busy}>
      <div class="line">
        <h2 id="edit-title">{existing ? "Edytuj szkic" : "Nowy szkic"}</h2>
        <button type="button" aria-label="Zamknij" onclick={close}>×</button>
      </div>
      <div class="pair">
        <label
          >Data<input
            type="date"
            min="2000-01-01"
            max="2100-12-31"
            required
            bind:value={draft.day}
          /></label
        >
        <label
          >Godzina<input type="time" required bind:value={draft.slot} /></label
        >
        <label
          >Format<select bind:value={draft.kind}
            >{#each Object.entries(formats) as [key, label]}<option value={key}
                >{label}</option
              >{/each}</select
          ></label
        >
        <label
          >Status<select bind:value={draft.stage}
            >{#each Object.entries(stages) as [key, label]}<option value={key}
                >{label}</option
              >{/each}</select
          ></label
        >
      </div>
      <label
        >Tytuł<input
          required
          maxlength="120"
          bind:value={draft.title}
          placeholder="Pomysł na publikację"
        /></label
      >
      <label
        >Opis lub scenariusz<textarea
          rows="4"
          maxlength="2200"
          bind:value={draft.caption}
          placeholder="Pierwsze zdanie, kadry i pytanie do odbiorców"
        ></textarea></label
      >
      <div class="media">
        {#if preview}<img src={preview} alt="Podgląd okładki" />{/if}
        <div>
          <label
            >Inspiracja z Instagrama<select bind:value={draft.source}>
              <option value={null}>Bez inspiracji</option>
              {#each history as p}<option value={p.id}
                  >{p.at.slice(0, 10)} · {p.title.slice(0, 70)}</option
                >{/each}
            </select></label
          >
          <label
            >Własna okładka JPEG<input
              type="file"
              accept="image/jpeg"
              onchange={(e) => selectCover(e.currentTarget)}
            /></label
          >
          {#if own}<button type="button" onclick={() => (draft.jpeg = "")}
              >Usuń okładkę</button
            >
          {:else if preview}<p class="foot">
              Okładka wcześniejszego posta służy jako wzór.
            </p>{/if}
        </div>
      </div>
      <p class="foot">
        Na Macu zapisze się tylko miniatura. Status nie uruchamia publikacji.
        Zrealizowane wpisy znikają z symulacji.
      </p>
      {#if error}<p role="alert" class="error">{error}</p>{/if}
      <div class="line actions">
        {#if existing}<button
            class="remove"
            type="button"
            onclick={() => submit(true)}>Usuń</button
          >{/if}
        <button type="button" onclick={close}>Anuluj</button>
        <button class="primary"
          >{busy ? "Przetwarzanie…" : "Zapisz szkic"}</button
        >
      </div>
    </fieldset>
  </form>
  {#if existing?.kind === "reel" && draft.kind === "reel"}
    <ReelCut entry={existing} />
  {/if}
</dialog>

<style>
  dialog {
    width: min(94vw, 560px);
    max-height: 92dvh;
    border: 1px solid var(--line);
    border-radius: 16px;
    background: #fffefa;
    padding: 22px;
    color: inherit;
  }
  dialog::backdrop {
    background: #0b211e85;
  }
  .line,
  .media {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .line {
    justify-content: space-between;
  }
  .media > div {
    flex: 1;
    min-width: 0;
  }
  .pair {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 0 12px;
  }
  fieldset {
    margin: 0;
    padding: 0;
    border: 0;
    min-width: 0;
  }
  label {
    display: block;
    font-size: 13px;
    font-weight: 600;
    margin-top: 12px;
    color: var(--sub);
  }
  input,
  textarea,
  select {
    display: block;
    margin-top: 4px;
    padding: 9px;
    width: 100%;
    min-width: 0;
    border: 1px solid var(--line);
    border-radius: 7px;
    background: white;
    color: var(--green);
    line-height: 1.45;
    font-family: inherit;
    font-weight: 400;
    font-size: 15px;
  }
  textarea {
    resize: vertical;
    line-height: 1.45;
  }
  img {
    width: 24%;
    aspect-ratio: 3/4;
    object-fit: cover;
    border-radius: 6px;
  }
  .media button {
    font-size: 13px;
    padding: 5px;
    margin-top: 6px;
  }
  .actions {
    margin-top: 20px;
    justify-content: flex-end;
    flex-wrap: wrap;
  }
  .remove {
    margin-right: auto;
    color: #8b311d;
  }
  @media (max-width: 480px) {
    dialog {
      padding: 14px;
    }
    button {
      padding: 8px;
      font-size: 14px;
    }
    input,
    textarea,
    select {
      font-size: 16px;
    }
  }
</style>
