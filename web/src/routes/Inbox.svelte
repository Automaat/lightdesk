<script lang="ts">
  import { onMount } from "svelte";
  const labels = {
    lead: "Zapytanie o ofertę",
    question: "Pytanie",
    other: "Pozostałe",
  };
  type Thread = {
    id: string;
    version: string;
    channel: "message" | "comment";
    category: keyof typeof labels;
    urgent: boolean;
    count: number;
    messages: { actor: string; text: string; media?: string; at: string }[];
    drafts: { pl: string; en: string };
  };
  type Inbox = {
    open: number;
    urgent: number;
    configured: boolean;
    active: boolean;
    days: number;
    comments: boolean;
    messages: boolean;
    threads: Thread[];
    more: boolean;
    sample?: boolean;
  };
  let { urgent, oncount }: { urgent?: number; oncount: (n: number) => void } =
    $props();
  let data = $state<Inbox>(),
    busy = $state(false),
    error = $state(""),
    notice = $state("");
  let filter = $state("");
  let page = $state(0),
    done = $state(false),
    days = $state(30);
  let drafts = $state<Record<string, string>>({});
  const plurals = new Intl.PluralRules("pl-PL");
  function entries(n: number) {
    const form = plurals.select(n);
    return (
      n + " " + (form === "one" ? "wpis" : form === "few" ? "wpisy" : "wpisów")
    );
  }
  const time = (v: string) =>
    new Date(v).toLocaleString("pl-PL", {
      dateStyle: "medium",
      timeStyle: "short",
    });
  async function load(
    closed = false,
    next = 0,
    sample = false,
    change?: object,
    category = filter,
  ) {
    if (busy) return;
    busy = true;
    error = notice = "";
    try {
      if (change) {
        if (data?.sample) throw Error("Przykład jest tylko do odczytu.");
        const r = await fetch("/api/inbox", {
          method: "POST",
          headers: { "X-Lightdesk": "1", "Content-Type": "application/json" },
          body: JSON.stringify(change),
        });
        if (!r.ok) throw Error(await r.text());
        data = undefined;
        notice = "Zapisano zmiany na tym komputerze.";
      }
      const res = await fetch(
        "/api/inbox?" +
          new URLSearchParams({
            done: String(closed),
            category,
            page: String(next),
            sample: String(sample),
          }),
      );
      if (!res.ok) throw Error(await res.text());
      const value: Inbox = await res.json();
      const keep: Record<string, string> = {};
      for (const thread of value.threads)
        keep[thread.id] = drafts[thread.id] ?? thread.drafts.pl;
      drafts = keep;
      data = value;
      filter = category;
      page = next;
      done = closed;
      if (!sample) {
        days = value.days;
        oncount(value.urgent);
      }
    } catch (e) {
      error =
        e instanceof Error ? e.message : "Nie udało się odczytać skrzynki.";
    } finally {
      busy = false;
    }
  }
  onMount(() => {
    void load();
  });
  function update(t: Thread, action: "delete" | "resolve" | "reopen") {
    if (
      action === "delete" &&
      !confirm(
        "Usunąć cały wątek z tego komputera? Rozmowa na Instagramie pozostanie bez zmian.",
      )
    )
      return;
    void load(done, 0, false, { action, id: t.id, version: t.version });
  }
  async function copy(text: string) {
    try {
      await navigator.clipboard.writeText(text);
      notice =
        "Skopiowano szkic. Wklej go po sprawdzeniu rozmowy na Instagramie.";
    } catch {
      notice = "Zaznacz i skopiuj tekst ręcznie.";
    }
  }
</script>

<section aria-label="Wiadomości i komentarze">
  <div class="line top">
    <strong
      >{data?.sample ? "Przykładowe rozmowy" : "Do sprawdzenia"} · {data?.open ??
        "—"}</strong
    >
    <div class="line">
      {#if !data?.sample}
        <button disabled={busy} onclick={() => load(!done)}
          >{done ? "Pokaż otwarte" : "Zamknięte"}</button
        >
        <button disabled={busy} onclick={() => load(done, page)}>Odśwież</button
        >
      {/if}
      <button disabled={busy} onclick={() => load(false, 0, !data?.sample)}
        >{data?.sample ? "Wróć do skrzynki" : "Zobacz przykład"}</button
      >
    </div>
  </div>
  {#if data?.sample}
    <p class="banner">
      Dane demonstracyjne. Tutaj możesz wypróbować szkice odpowiedzi.
    </p>
  {:else if data && !data.active}
    <p class="banner">
      {data.configured
        ? "Odbiór wstrzymany. Sprawdź uprawnienia i ponownie połącz konto."
        : "Odbiór jest wyłączony. Włącz wybrane kanały na Macu i połącz konto."}
      <a
        href="https://github.com/Automaat/lightdesk#private-inbox"
        target="_blank"
        rel="noreferrer">Instrukcja konfiguracji</a
      >
    </p>
  {:else if data}
    <p class="foot">
      Dostęp przyznany · {[
        data.comments ? "Komentarze" : "",
        data.messages ? "Wiadomości" : "",
      ]
        .filter(Boolean)
        .join(" i ")}. Dostarczanie zależy od subskrypcji Meta.
    </p>
  {/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <p role="status">{busy ? "Aktualizuję…" : notice}</p>
  {#if data}
    {#if !data.sample && urgent !== undefined && urgent !== data.urgent}
      <p class="banner">
        Liczba pilnych rozmów się zmieniła. <button
          disabled={busy}
          onclick={() => load(false, 0, false, undefined, "")}
          >Sprawdź otwarte</button
        >
      </p>
    {/if}
    {#if done}<h2>Zamknięte rozmowy</h2>{/if}
    {#if !data.sample}
      <label class="line"
        >Rodzaj rozmowy
        <select
          value={filter}
          disabled={busy}
          onchange={(e) =>
            load(done, 0, false, undefined, e.currentTarget.value)}
        >
          <option value="">Wszystkie</option>
          {#each Object.entries(labels) as [key, title]}<option value={key}
              >{title}</option
            >{/each}
        </select>
      </label>
    {/if}
    <p class="foot">
      Lightdesk podpowiada odpowiedzi na podstawie słów w rozmowie. Sprawdź
      kontekst i odpowiedz samodzielnie na Instagramie. Szkice są tymczasowe.
    </p>
    {#each data.threads as t (t.id)}
      {@const last = t.messages[t.messages.length - 1]}
      <details class="thread" class:priority={t.urgent}>
        <summary>
          <span class="line">
            {#if t.urgent}<strong>Pilne</strong>{/if}
            <small>{labels[t.category]}</small>
            <span class="foot"
              >{t.channel === "message" ? "Wiadomość" : "Komentarz"} · {time(
                last.at,
              )} · {entries(t.count)}</span
            >
          </span>
          <span class="preview">{last.text}</span>
        </summary>
        {#if t.count > t.messages.length}<p class="foot">
            Ostatnie {t.messages.length} wpisów z {t.count}. Działania dotyczą
            całej rozmowy.
          </p>{/if}
        {#each t.messages as item}
          <div class="item">
            <div class="foot">
              {t.channel === "message" ? "ID nadawcy" : "Autor"} · {item.actor} ·
              {time(item.at)}{item.media ? " · Post #" + item.media : ""}
            </div>
            <p dir="auto">{item.text}</p>
          </div>
        {/each}
        {#if !done}
          <div class="line top">
            <label for={"draft-" + t.id}>Szkic odpowiedzi</label>
            <div class="line">
              <button onclick={() => (drafts[t.id] = t.drafts.pl)}
                >Wzór PL</button
              >
              <button onclick={() => (drafts[t.id] = t.drafts.en)}
                >Wzór EN</button
              >
            </div>
          </div>
          <textarea id={"draft-" + t.id} rows="4" bind:value={drafts[t.id]}
          ></textarea>
          <button
            class="primary"
            disabled={!drafts[t.id]?.trim()}
            onclick={() => copy(drafts[t.id])}>Kopiuj szkic</button
          >
        {/if}
        {#if !data.sample}
          <div class="line top actions">
            <button
              disabled={busy}
              onclick={() => update(t, done ? "reopen" : "resolve")}
              >{done ? "Otwórz ponownie" : "Oznacz jako załatwione"}</button
            >
            <button
              class="danger"
              disabled={busy}
              onclick={() => update(t, "delete")}>Usuń lokalnie</button
            >
          </div>
        {/if}
      </details>
    {:else}
      <p class="empty">
        {page
          ? "Koniec listy."
          : filter && !data.sample
            ? "Brak rozmów w tej kategorii."
            : done
              ? "Brak zamkniętych rozmów."
              : "Brak rozmów do sprawdzenia."}
      </p>
    {/each}
    <div class="line">
      {#if page}<button disabled={busy} onclick={() => load(done, page - 1)}
          >Poprzednie</button
        >{/if}
      {#if data.more}<button
          disabled={busy}
          onclick={() => load(done, page + 1)}>Następne</button
        >{/if}
    </div>
    {#if !data.sample}
      <details class="settings">
        <summary
          >Przechowywanie · {data.days}
          {data.days === 1 ? "dzień" : "dni"}</summary
        >
        <p>
          Okres liczymy od daty wpisu. Skrócenie go usuwa starsze wpisy z
          komputera, także z otwartych rozmów.
        </p>
        <div class="line">
          <select
            aria-label="Okres przechowywania"
            bind:value={days}
            disabled={busy}
          >
            {#each [1, 7, 30, 90] as n}<option value={n}
                >{n} {n === 1 ? "dzień" : "dni"}</option
              >{/each}
          </select>
          <button
            disabled={busy || data.days === days}
            onclick={() => {
              if (
                data &&
                (days > data.days ||
                  confirm("Usunąć starsze wpisy z tego komputera?"))
              )
                void load(done, 0, false, {
                  action: "retention",
                  days,
                  previous: data.days,
                });
            }}>Zapisz okres</button
          >
        </div>
      </details>
    {/if}
  {/if}
</section>

<style>
  section {
    max-width: 820px;
    margin: auto;
    overflow-wrap: anywhere;
  }
  .line {
    display: flex;
    gap: 8px;
    align-items: center;
    flex-wrap: wrap;
  }
  .top {
    justify-content: space-between;
    margin: 14px 0;
  }
  .thread,
  .settings {
    padding: 0 18px;
    background: #fffefa;
    border: 1px solid var(--line);
    border-radius: 14px;
    margin: 12px 0;
  }
  details[open] {
    padding-bottom: 16px;
  }
  summary {
    cursor: pointer;
    padding: 14px 0;
  }
  .thread summary::after {
    content: "Rozwiń rozmowę ↓";
    font-size: 13px;
    color: var(--green);
  }
  .thread[open] summary::after {
    content: "Zwiń ↑";
  }
  .thread summary {
    list-style: none;
  }
  .thread summary::-webkit-details-marker {
    display: none;
  }
  .preview {
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
    font-size: 17px;
    margin-top: 8px;
  }
  .priority {
    border-color: #d5b17d;
  }
  .priority strong {
    color: #7a400c;
    background: #f4e7cd;
    padding: 3px 8px;
    border-radius: 8px;
  }
  .foot {
    font-size: 14px;
    color: var(--sub);
  }
  .item {
    border-top: 1px solid var(--line);
    padding: 10px 0;
    white-space: pre-wrap;
  }
  textarea,
  select {
    border: 1px solid var(--line);
    border-radius: 10px;
    font: inherit;
    font-size: 16px;
    background: white;
    color: inherit;
    padding: 12px;
  }
  textarea {
    width: 100%;
    margin-bottom: 8px;
    resize: vertical;
  }
  .actions {
    border-top: 1px solid var(--line);
    padding-top: 14px;
    margin-bottom: 0;
  }
  .danger {
    color: #8b311d;
  }
  p {
    margin: 10px 0;
  }
  .empty {
    padding: 22px;
    text-align: center;
  }
  .settings {
    background: transparent;
  }
  @media (max-width: 520px) {
    button {
      padding: 10px;
      font-size: 14px;
    }
    .thread,
    .settings {
      padding-inline: 12px;
    }
  }
</style>
