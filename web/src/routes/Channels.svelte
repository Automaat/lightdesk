<script lang="ts">
  import { request } from "./request";
  const settings = {
    youtube: {
      name: "YouTube Shorts",
      target: "Kanał",
      max: 100,
      limit: 4500,
      ratio: "Film i okładka 9:16",
    },
    tiktok: {
      name: "TikTok",
      target: "Konto bez @",
      max: 90,
      limit: 1700,
      ratio: "Film i okładka 9:16",
    },
    pinterest: {
      name: "Pinterest",
      target: "Tablica",
      max: 100,
      limit: 360,
      ratio: "Pin 2:3",
    },
    newsletter: {
      name: "Newsletter",
      target: "Nazwa listy bez adresów",
      max: 120,
      limit: 8000,
      ratio: "Zdjęcie 16:9 i HTML",
    },
  };
  type Channel = keyof typeof settings;
  type Draft = {
    title: string;
    body: string;
    alt: string;
    slide: number;
    credit: string;
    focus: number;
    destination: string;
    target: string;
  };
  type Preview = {
    proof: string;
    image: string;
    manifest: {
      title: string;
      body: string;
      credit: string;
      alt: string;
      link: string | null;
      image: { width: number; height: number };
      video: { aspect: string } | null;
    };
  };
  let {
    week,
    expected,
    text,
    base,
    feed,
  }: {
    week: string;
    expected: string;
    text: { hook: string; caption: string; cta: string; alt: string[] };
    base: string;
    feed: boolean;
  } = $props();
  let channel = $state<Channel>("pinterest"),
    opened = $state(false),
    loading = $state(false),
    error = $state(""),
    notice = $state("");
  let destinations = $state<{ key: string; url: string }[]>([]);
  let drafts = $state<Partial<Record<Channel, Draft>>>({});
  let draft = $derived(drafts[channel]);
  let preview = $state<Preview>(),
    rights = $state(false),
    consent = $state(false),
    subscribers = $state(false);
  let config = $derived(settings[channel]);
  let video = $derived(channel === "youtube" || channel === "tiktok");
  function choose(value: Channel) {
    channel = value;
    preview = undefined;
    error = notice = "";
    drafts[value] ??= {
      title: text.hook || text.caption.split(/[.!?\n]/)[0],
      body: [text.caption, text.cta].filter(Boolean).join("\n\n"),
      alt: feed ? (text.alt[0] ?? "") : "",
      slide: 1,
      credit: "",
      focus: 50,
      destination: "",
      target: "",
    };
  }
  async function start() {
    if (opened) return;
    opened = true;
    choose(feed ? "pinterest" : "youtube");
    try {
      destinations = (await request("/api/portfolio")).destinations;
    } catch {
      error = "Adresy portfolio są niedostępne. Możesz pominąć link.";
    }
  }
  async function prepare() {
    if (!draft || loading) return;
    loading = true;
    error = notice = "";
    const prior = preview;
    const variant = {
      ...draft,
      expected,
      channel,
      destination: draft.destination || null,
    };
    const url = "/api/plan/" + week + "/channels";
    try {
      if (!prior) {
        preview = await request(url, { action: "preview", variant });
      } else {
        if (!rights || !consent || (channel === "newsletter" && !subscribers))
          return;
        const response = await fetch(url, {
          method: "POST",
          headers: { "X-Lightdesk": "1", "Content-Type": "application/json" },
          body: JSON.stringify({
            action: "export",
            variant,
            proof: prior.proof,
            rights,
            consent,
            subscribers,
          }),
        });
        if (!response.ok) throw Error(await response.text());
        if (response.headers.get("content-type") !== "application/zip")
          throw Error("Nie otrzymano pliku ZIP.");
        const link = document.createElement("a");
        const href = URL.createObjectURL(await response.blob());
        link.href = href;
        link.download = "lightdesk-" + channel + ".zip";
        link.click();
        setTimeout(() => URL.revokeObjectURL(href), 30000);
        preview = undefined;
        notice =
          "Rozpoczęto pobieranie ZIP · " +
          config.name +
          ". Niczego nie opublikowano.";
      }
    } catch (e) {
      preview = undefined;
      error = e instanceof Error ? e.message : "Błąd połączenia.";
    } finally {
      loading = rights = consent = subscribers = false;
    }
  }
</script>

<details
  ontoggle={(e) => {
    if (e.currentTarget.open) void start();
  }}
>
  <summary>Eksport na inne kanały</summary>
  {#if draft}
    <p>
      Każdy kanał zatwierdzasz osobno. Pobierzesz lokalny ZIP. Publikacja i
      wysyłka pozostają ręczne.
    </p>
    {#if error}<p role="alert" class="error">{error}</p>{/if}
    {#if notice}<p role="status">{notice}</p>{/if}
    <form
      onsubmit={(e) => {
        e.preventDefault();
        void prepare();
      }}
    >
      <fieldset disabled={loading}>
        {#if !preview}
          <div class="grid">
            <label
              >Kanał docelowy<select
                value={channel}
                onchange={(e) => choose(e.currentTarget.value as Channel)}
              >
                {#each Object.entries(settings) as [key, item]}<option
                    value={key}>{item.name}</option
                  >{/each}
              </select></label
            >
            <label
              >{config.target}<input
                bind:value={draft.target}
                required
                maxlength="80"
                pattern="[^@]+"
                placeholder="Prywatna etykieta celu"
              /></label
            >
          </div>
          <p>{config.ratio} · etykieta celu pozostaje poza paczką.</p>
          <label
            >{channel === "newsletter" ? "Temat wiadomości" : "Tytuł"} · {draft
              .title.length}/{config.max}
            <input bind:value={draft.title} required />
          </label>
          <label
            >Treść · {draft.body.length}/{config.limit}<textarea
              rows="4"
              required
              bind:value={draft.body}
            ></textarea></label
          >
          <div class="grid">
            <label
              >Podpis i autorstwo<input
                bind:value={draft.credit}
                required
                maxlength="120"
                placeholder="Fot. Studio"
              /></label
            >
            <label
              >Link do portfolio<select bind:value={draft.destination}>
                <option value="">Bez linku</option
                >{#each destinations as d}<option value={d.key}
                    >{d.key} · {d.url}</option
                  >{/each}
              </select></label
            >
          </div>
          {#if feed && text.alt.length > 1}
            <label
              >{video ? "Slajd na okładkę" : "Slajd do eksportu"}
              <select
                value={draft.slide}
                onchange={(e) => {
                  if (draft) {
                    draft.slide = Number(e.currentTarget.value);
                    draft.alt = text.alt[draft.slide - 1] ?? "";
                  }
                }}
              >
                {#each text.alt as _, i}<option value={i + 1}>{i + 1}</option
                  >{/each}
              </select>
            </label>
          {/if}
          {#if !video || feed}
            <label
              >Pozycja kadru · {draft.focus}% {channel === "newsletter" || !feed
                ? "od góry"
                : "od lewej"}
              <input
                type="range"
                min="0"
                max="100"
                step="1"
                bind:value={draft.focus}
              />
            </label>
          {/if}
          <label
            >Opis alternatywny {video ? "okładki" : "zdjęcia"}<input
              required
              maxlength="500"
              bind:value={draft.alt}
            /></label
          >
          {#if draft.title.length > config.max || draft.body.length > config.limit}
            <p class="banner">
              Skróć tekst dla tego kanału. Zachowaliśmy pełną treść ze źródła.
            </p>
          {/if}
          <button
            class="primary"
            disabled={draft.title.length > config.max ||
              draft.body.length > config.limit}>Sprawdź paczkę</button
          >
        {:else}
          {@const m = preview.manifest}
          <h3>{config.name} · {draft.target}</h3>
          <div class="media">
            <img alt={m.alt} src={"data:image/jpeg;base64," + preview.image} />
            {#if m.video}<video
                controls
                muted={feed}
                playsinline
                preload="metadata"
                aria-label="Film do eksportu"
                src={base + (feed ? "preview.mp4" : "final.mp4")}
              ></video>{/if}
          </div>
          <p>
            {video ? "Okładka" : "Zdjęcie"} · {m.image.width} × {m.image.height} px
            · {m.alt}
          </p>
          <strong>{m.title}</strong>
          <p class="copy">{m.body}</p>
          <p>{m.credit}</p>
          {#if m.link}<p>{m.link}</p>{/if}
          {#if video}<p>
              {feed
                ? "Niemy pokaz slajdów."
                : "Film końcowy z wybranym dźwiękiem lub ciszą."} Sprawdź kadry i
              prawa dla tego kanału.
            </p>{/if}
          {#if channel === "newsletter"}<p>
              HTML odwołuje się do lokalnego zdjęcia. Przed wysyłką wgraj je u
              dostawcy i sprawdź stopkę oraz wypis z listy.
            </p>
            <label class="check"
              ><input
                type="checkbox"
                required
                bind:checked={subscribers}
              />Lista obejmuje tylko osoby zapisane na ten newsletter.</label
            >
          {/if}
          <label class="check"
            ><input required type="checkbox" bind:checked={rights} />Mam prawa i
            zgody na wykorzystanie materiałów w tym kanale. Sprawdziłem podpis i
            oznaczenia reklamowe.</label
          >
          <label class="check"
            ><input
              required
              type="checkbox"
              bind:checked={consent}
            />Zatwierdzam tę wersję dla {config.name} · {draft.target}.</label
          >
          <div class="actions">
            <button
              class="primary"
              disabled={!rights ||
                !consent ||
                (channel === "newsletter" && !subscribers)}
              >Zatwierdź i pobierz ZIP</button
            >
            <button type="button" onclick={() => (preview = undefined)}
              >Popraw</button
            >
          </div>
        {/if}
      </fieldset>
    </form>
  {/if}
</details>

<style>
  details {
    border-block: 1px solid var(--line);
    margin: 14px 0;
    padding: 12px 0;
    overflow-wrap: anywhere;
  }
  summary {
    cursor: pointer;
    font-weight: 600;
    color: var(--green);
  }
  fieldset {
    padding: 0;
    margin: 0;
    border: 0;
    min-width: 0;
  }
  .grid,
  .media {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(210px, 100%), 1fr));
    gap: 0 12px;
  }
  .media {
    gap: 12px;
  }
  .media img,
  video {
    display: block;
    width: 100%;
    object-fit: contain;
    max-height: 400px;
    border-radius: 10px;
    background: #eeeae0;
  }
  label {
    display: grid;
    gap: 4px;
    margin: 10px 0;
    min-width: 0;
  }
  input,
  select,
  textarea {
    width: 100%;
    min-width: 0;
    border: 1px solid var(--line);
    border-radius: 8px;
    font: inherit;
    font-size: 16px;
    padding: 10px;
    color: inherit;
    background: white;
    accent-color: var(--green);
  }
  .check,
  .actions {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .actions {
    flex-wrap: wrap;
  }
  input[type="checkbox"] {
    width: 20px;
    min-width: 20px;
    height: 20px;
  }
  .copy {
    white-space: pre-wrap;
  }
  p {
    font-size: 14px;
    margin: 10px 0;
  }
</style>
