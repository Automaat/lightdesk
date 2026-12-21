<script module lang="ts">
  type Publication = {
    reference: string;
    untrusted_title: string | null;
    published_at: string | null;
  };
  type Pair = {
    video_ref: string;
    post_ref: string;
    reasons: string[];
    source: "manual" | "automatic" | "suggested";
  };
  export type Board = {
    revision: string;
    shorts: Publication[];
    posts: Publication[];
    confirmed: Pair[];
    suggested: Pair[];
  };
</script>

<script lang="ts">
  let {
    board,
    busy,
    save,
  }: { board: Board; busy: boolean; save: (body: object) => Promise<void> } =
    $props();
  const reasons: Record<string, string> = {
    same_title: "zgodne słowa tytułu",
    shared_words: "wspólne słowa w tytule",
    within_24h: "publikacje w odstępie do 24 godzin",
    weak_title: "mało charakterystyczny tytuł",
    alternatives: "kilka możliwych par",
    partial_history: "niepełna historia",
    operator: "decyzja użytkownika",
  };
  const labels = {
    automatic: "Automatycznie",
    manual: "Ręcznie",
    suggested: "Do sprawdzenia",
  };
  const posts = $derived(new Map(board.posts.map((p) => [p.reference, p])));
  const shorts = $derived(new Map(board.shorts.map((p) => [p.reference, p])));
  let video = $state(""),
    post = $state("");
  let editor: HTMLSelectElement | undefined = $state();
  let pages = $state([0, 0]);
  const current = $derived(board.confirmed.find((p) => p.video_ref === video));
  const taken = $derived(
    new Set(
      board.confirmed
        .filter((p) => p.video_ref !== video)
        .map((p) => p.post_ref),
    ),
  );
  const describe = (p?: Publication) =>
    p
      ? [
          p.untrusted_title || "Bez tytułu",
          p.published_at
            ? new Date(p.published_at).toLocaleString("pl-PL")
            : "brak daty",
          p.reference.slice(0, 7),
        ].join(" · ")
      : "Niedostępne";
  function decide(video_ref: string, post_ref: string, reject = false) {
    return save({ revision: board.revision, video_ref, post_ref, reject });
  }
</script>

<section>
  <h2>Powiązania w Lightdesk</h2>
  <p>
    Cała dostępna historia rolek i Shorts. Końcowe oznaczenia są lokalne. Wyniki
    platform pozostają osobne. Odrzucenie ukrywa tę parę. Możesz połączyć ją
    ponownie ręcznie.
  </p>
  {#each [board.suggested, board.confirmed] as pairs, i}
    <h3>{i === 0 ? "Propozycje" : "Potwierdzone"} ({pairs.length})</h3>
    {#each pairs.slice(pages[i], pages[i] + 5) as pair}
      <article>
        <strong>Short · {describe(shorts.get(pair.video_ref))}</strong>
        <span>Instagram · {describe(posts.get(pair.post_ref))}</span>
        <small
          >{labels[pair.source]} · {pair.reasons
            .map((r) => reasons[r])
            .join(", ")}</small
        >
        <div>
          {#if pair.source !== "manual"}
            <button
              disabled={busy}
              onclick={() => decide(pair.video_ref, pair.post_ref)}
              >{i === 0 ? "Potwierdź" : "Zatwierdź ręcznie"}</button
            >
          {/if}
          <button
            disabled={busy}
            onclick={() => decide(pair.video_ref, pair.post_ref, true)}
            >{i === 0 ? "Odrzuć" : "Usuń i odrzuć"}</button
          >
          <button
            disabled={busy}
            onclick={() => {
              video = pair.video_ref;
              post = "";
              editor?.focus();
            }}>Popraw</button
          >
        </div>
      </article>
    {:else}
      <p>{i === 0 ? "Brak nowych propozycji." : "Brak potwierdzonych par."}</p>
    {/each}
    {#if pairs.length > 5}
      <div>
        <button disabled={pages[i] === 0} onclick={() => (pages[i] -= 5)}
          >Poprzednie</button
        >
        <span
          >{pages[i] + 1}–{Math.min(pages[i] + 5, pairs.length)} z {pairs.length}</span
        >
        <button
          disabled={pages[i] + 5 >= pairs.length}
          onclick={() => (pages[i] += 5)}>Następne</button
        >
      </div>
    {/if}
  {/each}
  {#if board.shorts.length && board.posts.length}
    <h3>Powiąż ręcznie lub popraw parę</h3>
    <label
      >Short
      <select bind:value={video} onchange={() => (post = "")}>
        <option value="">Wybierz film</option>
        {#each board.shorts as s}<option value={s.reference}
            >{describe(s)}</option
          >{/each}
      </select>
    </label>
    {#if current}<p>
        Obecnie · {describe(posts.get(current.post_ref))}. Zmiana odrzuci
        poprzednią parę.
      </p>{/if}
    <label
      >Instagram
      <select bind:this={editor} bind:value={post}>
        <option value="">Wybierz publikację</option>
        {#each board.posts as p}<option
            value={p.reference}
            disabled={taken.has(p.reference)}
            >{describe(p)}{taken.has(p.reference)
              ? " · już powiązano"
              : ""}</option
          >{/each}
      </select>
    </label>
    <div>
      <button
        disabled={busy ||
          !video ||
          !post ||
          taken.has(post) ||
          current?.post_ref === post}
        onclick={() => decide(video, post)}
        >{current ? "Zastąp powiązanie" : "Powiąż lokalnie"}</button
      >
    </div>
  {:else}
    <p>
      Potrzebujesz własnej publikacji z Instagrama i filmu oznaczonego przez
      YouTube jako Short. Sprawdź zakres danych w historii kanału.
    </p>
  {/if}
</section>

<style>
  section,
  article,
  label {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 10px;
    overflow-wrap: anywhere;
  }
  section {
    border: 1px solid var(--line);
    border-radius: 14px;
    background: #fffefa;
    padding: clamp(16px, 3vw, 30px);
    margin: 20px 0;
  }
  article {
    border-left: 3px solid var(--line);
    padding: 6px 14px;
  }
  div {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    align-items: center;
  }
  select {
    width: 100%;
    padding: 10px;
  }
  h3 {
    margin: 12px 0 0;
  }
  p {
    margin: 0;
  }
</style>
