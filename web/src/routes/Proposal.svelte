<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { request } from "./request";
  import { master, type Source } from "./editions";
  import type { Lead, Desk, Preview } from "./partners";
  let {
    lead,
    metrics,
    back,
    done,
  }: {
    lead: Lead;
    metrics: Desk["metrics"];
    back: () => void;
    done: () => void;
  } = $props();
  let message = $state(untrack(() => lead.draft)),
    handle = $state(""),
    include = $state(false);
  let photos = $state<Source[]>(),
    selected = $state<string[]>([]),
    busy = $state(false),
    error = $state("");
  let preview = $state<Preview>(),
    confirmed = $state(false),
    commercial = $state(false);
  onMount(() => {
    if (!metrics) return;
    request("/api/editions")
      .then(({ sources }: { sources: Source[] }) => {
        const unique = new Map(
          sources
            .filter((s) => s.width && s.height)
            .map((s) => [s.revision, s]),
        );
        photos = [...unique.values()];
      })
      .catch(() => {
        error = "Nie udało się odczytać zdjęć. Możesz przygotować sam tekst.";
      });
  });
  function proposal() {
    const images = (photos ?? [])
      .filter((s) => selected.includes(s.revision))
      .map(({ trip, asset, revision, destination }) => ({
        trip,
        asset,
        revision,
        destination,
      }));
    return {
      id: lead.id,
      version: lead.version,
      message,
      kit: include ? { handle, images } : null,
    };
  }
  async function inspect() {
    if (busy) return;
    error = "";
    busy = true;
    confirmed = commercial = false;
    try {
      preview = await request("/api/partners", {
        action: "preview",
        proposal: proposal(),
      });
    } catch (e) {
      error = e instanceof Error ? e.message : "Błąd połączenia.";
    } finally {
      busy = false;
    }
  }
  async function approve() {
    if (!preview || !confirmed || !commercial || busy) return;
    busy = true;
    error = "";
    try {
      const result: Preview = await request("/api/partners", {
        action: "approve",
        proposal: proposal(),
        expected: preview.fingerprint,
        confirmed,
        commercial,
      });
      if (
        !result.approved ||
        result.content !== preview.content ||
        result.format !== preview.format
      )
        throw Error("Plik zmienił się. Sprawdź propozycję ponownie.");
      const url = URL.createObjectURL(
        new Blob([result.content], {
          type:
            result.format === "html"
              ? "text/html;charset=utf-8"
              : "text/plain;charset=utf-8",
        }),
      );
      const link = document.createElement("a");
      link.download = "lightdesk-" + result.date + "." + result.format;
      link.href = url;
      link.click();
      setTimeout(() => URL.revokeObjectURL(url), 30000);
      done();
    } catch (e) {
      confirmed = commercial = false;
      preview = undefined;
      error = e instanceof Error ? e.message : "Błąd połączenia.";
    } finally {
      busy = false;
    }
  }
</script>

<article>
  <small>Propozycja współpracy</small>
  <h2>{lead.details.organization}</h2>
  {#if error}<p role="alert" class="error">{error}</p>{/if}
  {#if preview}
    {#if preview.format === "html"}
      <iframe sandbox="" title="Podgląd media kitu" srcdoc={preview.content}
      ></iframe>
    {:else}<p class="message">{preview.content}</p>{/if}
    <fieldset disabled={busy}>
      <label class="check"
        ><input type="checkbox" bind:checked={commercial} />Sprawdziłem zakres
        praw komercyjnych i zgodę na pokazanie wybranych materiałów tej firmie.</label
      >
      <label class="check"
        ><input type="checkbox" bind:checked={confirmed} />Zatwierdzam tę wersję
        dla {lead.details.organization}{include
          ? ", w tym nazwę konta, pomiary i zdjęcia"
          : ""}.</label
      >
      <div class="actions">
        <button
          class="primary"
          disabled={!confirmed || !commercial}
          onclick={approve}
          >Zatwierdź i pobierz {preview.format.toUpperCase()}</button
        >
        <button
          onclick={() => {
            preview = undefined;
          }}>Popraw</button
        >
      </div>
    </fieldset>
    <p>
      Plik zapiszesz lokalnie. Wiadomość wyślesz samodzielnie. Pobranych kopii
      Lightdesk nie może wycofać.
    </p>
  {:else}
    <form
      onsubmit={(e) => {
        e.preventDefault();
        void inspect();
      }}
    >
      <fieldset disabled={busy}>
        <label
          >Treść propozycji<textarea
            rows="11"
            required
            maxlength="2500"
            bind:value={message}
          ></textarea></label
        >
        <p>
          Szkic powstał z danych współpracy. Zmiany tekstu pozostaną tylko do
          zamknięcia tego widoku.
        </p>
        {#if !metrics}
          <p class="banner">
            Do media kitu potrzebne są pomiary dziennego zasięgu z Meta z
            ostatnich 28 dni. Możesz pobrać propozycję jako TXT.
          </p>
        {:else if photos?.length}
          <label class="check"
            ><input type="checkbox" bind:checked={include} />Dołącz media kit z
            Instagrama i zdjęcia</label
          >
          {#if include}
            <p>
              Mediana dziennego zasięgu · {metrics.median.toLocaleString(
                "pl-PL",
              )} · {metrics.days} z 28 dni do {metrics.end} UTC
            </p>
            <label
              >Publiczna nazwa konta Instagram bez @<input
                required
                maxlength="30"
                pattern="[a-zA-Z0-9._]+"
                bind:value={handle}
              /></label
            >
            <p>
              Wybierz od jednego do trzech zdjęć. Do pliku HTML trafią miniatury
              bez oryginalnych metadanych.
            </p>
            <div class="photos">
              {#each photos as photo (photo.revision)}
                <label class="photo">
                  <img
                    loading="lazy"
                    src={master(photo)}
                    alt={"Kadr " + photo.asset}
                  />
                  <span
                    ><input
                      type="checkbox"
                      bind:group={selected}
                      value={photo.revision}
                      disabled={selected.length >= 3 &&
                        !selected.includes(photo.revision)}
                    />{photo.destination} · #{photo.asset}</span
                  >
                </label>
              {/each}
            </div>
          {/if}
        {:else if photos}
          <p class="banner">
            Do media kitu potrzebny jest sprawdzony JPEG z Lightrooma. Dodaj go
            w sekcji „Wydruki i licencje”.
          </p>
        {:else if !error}<p>Sprawdzam dostępne zdjęcia…</p>{/if}
        <div class="actions">
          <button
            class="primary"
            disabled={!message.trim() || (include && !selected.length)}
            >Pokaż podgląd</button
          >
          <button type="button" onclick={back}>Anuluj</button>
        </div>
      </fieldset>
    </form>
  {/if}
</article>

<style>
  h2 {
    margin-top: 8px;
  }
  .message {
    white-space: pre-wrap;
    background: #f7f6f1;
    padding: 20px;
    border-radius: 8px;
    color: inherit;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  input[type="checkbox"] {
    min-width: 20px;
    height: 20px;
    vertical-align: middle;
    accent-color: var(--green);
  }
  .photos {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(150px, 100%), 1fr));
    gap: 10px;
    max-height: 430px;
    overflow: auto;
    margin: 15px 0;
  }
  .photo {
    padding: 10px;
    border: 1px solid var(--line);
    border-radius: 8px;
    cursor: pointer;
    margin: 0;
  }
  .photo:has(:checked) {
    background: #e5ebe5;
    border-color: var(--green);
  }
  img {
    width: 100%;
    height: 130px;
    object-fit: contain;
  }
</style>
