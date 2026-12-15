<script lang="ts">
  import { request } from "./request";
  import PrintFrame from "./PrintFrame.svelte";
  import { type Offer, type Receipt, labels, master, money } from "./editions";
  let { offer, refresh }: { offer: Offer; refresh: () => Promise<void> } =
    $props();
  let design = $derived(offer.design),
    terms = $derived(design.terms),
    demo = $derived(offer.id === "demo");
  let proof = $state(false),
    commercial = $state(false),
    qty = $state<number | undefined>(1),
    busy = $state(false);
  let error = $state(""),
    receipt = $state<Receipt>(),
    copied = $state(false);
  let invalid = $derived(
    !qty ||
      !Number.isInteger(qty) ||
      qty < 1 ||
      qty > Math.min(100, offer.remaining ?? 100),
  );
  async function act(action: string) {
    if (busy) return;
    const quantity = qty;
    if (
      action === "record" &&
      !confirm(
        "Potwierdzić sprzedaż poza Lightdesk (" +
          quantity +
          " szt.)? Zmniejszy to dostępny nakład. Przychód dodaj osobno w wynikach kampanii.",
      )
    )
      return;
    if (action === "remove" && !confirm("Usunąć ofertę z Lightdesk?")) return;
    busy = true;
    error = "";
    receipt = undefined;
    copied = false;
    try {
      const payload = { action, id: offer.id, version: offer.version };
      const data = demo
        ? await request("/api/editions/example/" + quantity)
        : await request("/api/editions", {
            ...payload,
            ...(action === "approve"
              ? { proof, commercial }
              : action === "test"
                ? { quantity }
                : action === "record"
                  ? { quantity, confirmed: true }
                  : {}),
          });
      if (action === "test") receipt = demo ? data.receipt : data;
      else await refresh();
    } catch (e) {
      error = e instanceof Error ? e.message : "Błąd połączenia.";
    } finally {
      busy = false;
    }
  }
  async function copy() {
    if (!receipt) return;
    try {
      await navigator.clipboard.writeText(receipt.summary);
      copied = true;
    } catch {
      error = "Skopiuj tekst ręcznie.";
    }
  }
</script>

<article>
  <div>
    {#if offer.state !== "blocked"}
      <PrintFrame
        src={demo ? undefined : master(offer)}
        width={terms.kind === "print" ? terms.width_mm : offer.pixels[0]}
        height={terms.kind === "print" ? terms.height_mm : offer.pixels[1]}
      />
      <p class="foot">
        {offer.pixels.join(" × ")} px{offer.ppi
          ? " · " + offer.ppi + " ppi"
          : ""}
      </p>
    {/if}
    {#if !demo}<p class="foot">
        Wyjazd #{offer.trip} · Kadr #{offer.asset} · {offer.revision.slice(
          0,
          10,
        )}
      </p>{/if}
  </div>
  <div>
    <div class="line">
      <small
        >{demo ? "Przykład" : offer.destination} · {labels[offer.state]}</small
      ><strong>{money(design.price_gr)}</strong>
    </div>
    <h2>{design.title}</h2>
    {#if terms.kind === "print"}
      <p>
        {terms.width_mm} × {terms.height_mm} mm · {terms.paper} · {terms.checkout
          ? "Zakup"
          : "Wycena"}
      </p>
      <p>
        {terms.limit === null
          ? "Edycja otwarta"
          : "Pozostało " + offer.remaining + " z " + terms.limit} · Sprzedano {offer.sold}
      </p>
    {:else}
      <p>
        Licencja {terms.exclusive ? "wyłączna" : "niewyłączna"} · {terms.months} mies.
        · {terms.territory}
      </p>
      <p>{terms.usage}</p>
    {/if}
    {#if offer.url}<p class="foot">{offer.url}</p>{/if}
    {#if offer.approved}<p class="foot">
        Akceptacja · {new Date(offer.approved).toLocaleString("pl-PL")}
      </p>{/if}
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <fieldset disabled={busy}>
      {#if offer.state === "blocked"}
        <p class="banner">
          Sprawdź wersję zdjęcia, prawa i powiązanie z portfolio w Archiwum.
        </p>
      {:else if offer.state === "draft"}
        <label
          ><input type="checkbox" bind:checked={commercial} />Potwierdzam prawa
          do tego użycia komercyjnego.</label
        >
        <label
          ><input type="checkbox" bind:checked={proof} />{terms.kind === "print"
            ? "Akceptuję próbny wydruk tego pliku w podanym formacie i na tym papierze."
            : "Sprawdziłem zakres, wyłączność i warunki licencji."}</label
        >
        <button
          class="primary"
          disabled={!commercial || !proof}
          onclick={() => act("approve")}>Zatwierdź ofertę</button
        >
      {:else if offer.state === "paused"}
        <button onclick={() => act("resume")}>Wznów ofertę</button>
      {:else if offer.state === "ready"}
        <div class="line actions">
          {#if terms.kind === "print"}<label
              >Sztuki<input
                type="number"
                min="1"
                max={Math.min(100, offer.remaining ?? 100)}
                bind:value={qty}
                oninput={() => {
                  receipt = undefined;
                  copied = false;
                }}
              /></label
            >{/if}
          <button class="primary" disabled={invalid} onclick={() => act("test")}
            >{terms.kind === "print" && terms.checkout
              ? "Test zakupu"
              : "Przygotuj wycenę"}</button
          >
          {#if !demo}<button onclick={() => act("pause")}>Wstrzymaj</button
            >{/if}
        </div>
        {#if receipt}
          <div class="receipt" role="status">
            <strong
              >{receipt.mode === "checkout"
                ? "Symulacja zakupu"
                : "Szkic wyceny"} · {money(receipt.total_gr)}</strong
            >
            <p class="summary">{receipt.summary}</p>
            <p class="foot">Bez płatności, wysyłania i rezerwacji.</p>
            {#if !demo}<button onclick={copy}
                >{copied ? "Skopiowano" : "Kopiuj podsumowanie"}</button
              >{/if}
          </div>
        {/if}
        {#if !demo && terms.kind === "print"}
          <details>
            <summary>Sprzedaż poza Lightdesk</summary>
            <p>
              Wpisz wyżej liczbę sprzedanych sztuk. Po potwierdzeniu nie można
              cofnąć tej zmiany.
            </p>
            <button disabled={invalid} onclick={() => act("record")}
              >Zapisz sprzedaż ({qty ?? 0} szt.)</button
            >
          </details>
        {/if}
      {/if}
      {#if !demo && !offer.sold && (["paused", "draft"].includes(offer.state) || (offer.state === "blocked" && !offer.approved))}
        <button class="remove" onclick={() => act("remove")}>Usuń ofertę</button
        >
      {/if}
    </fieldset>
  </div>
</article>

<style>
  article {
    display: grid;
    grid-template-columns: minmax(0, 30%) minmax(0, 1fr);
    gap: 22px;
    padding: 20px;
    margin: 16px 0;
    background: #fffefa;
    border: 1px solid var(--line);
    border-radius: 16px;
    overflow-wrap: anywhere;
  }
  .line,
  label {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
  .line {
    justify-content: space-between;
  }
  .actions {
    justify-content: flex-start;
  }
  h2 {
    margin: 8px 0;
  }
  p,
  label {
    margin: 9px 0;
  }
  .foot {
    font-size: 13px;
    color: var(--sub);
  }
  fieldset {
    padding: 0;
    margin: 0;
    min-width: 0;
    border: 0;
  }
  input {
    accent-color: var(--green);
    font: inherit;
    font-size: 16px;
  }
  input[type="number"] {
    padding: 9px;
    width: 75px;
    border-radius: 8px;
    border: 1px solid var(--line);
  }
  input[type="checkbox"] {
    width: 20px;
    height: 20px;
    flex: none;
  }
  label {
    flex-wrap: nowrap;
  }
  summary {
    cursor: pointer;
    padding: 12px 0;
    color: var(--sub);
  }
  .receipt {
    padding: 14px;
    background: #e6efe7;
    border-radius: 10px;
  }
  .summary {
    white-space: pre-wrap;
  }
  .remove {
    color: #8b311d;
    margin-top: 8px;
  }
  @media (max-width: 620px) {
    article {
      grid-template-columns: minmax(0, 1fr);
      padding: 14px;
      gap: 8px;
    }
    article > div:first-child {
      max-width: 290px;
      width: 100%;
      margin: auto;
    }
  }
</style>
