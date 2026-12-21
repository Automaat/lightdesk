<script lang="ts">
  import { onMount } from "svelte";
  import { request } from "./request";
  let { tests, portfolio }: { tests: () => void; portfolio: () => void } =
    $props();
  const metrics = {
    reach: "Zasięg",
    saves: "Zapisania",
    skip: "Pominięcia w 3 s",
    shares: "Udostępnienia",
    clicks: "Kliknięcia e-mail",
  };
  const names = {
    home: "Start",
    work: "Portfolio",
    trips: "Wyprawy",
    blog: "Blog",
    contact: "Kontakt",
    other: "Pozostałe",
  };
  const ideas = {
    opening:
      "Sprawdź otwarcie rolki. W trzech parach porównaj gotowy kadr na początku ze sceną przed zrobieniem zdjęcia. Po 24 h sprawdź pominięcia, po 7 dniach zasięg.",
    saves:
      "Sprawdź, co widzowie zapisują. Porównaj relację z podróży z praktyczną wskazówką z tego samego miejsca. Po 7 dniach oceń zapisy na 1000 kont.",
    baseline:
      "Zbierz punkt odniesienia. Porównaj trzy nowe rolki o podobnej długości po 7 dniach od publikacji.",
  };
  type Totals = {
    views: number;
    instagram_views: number;
    email_clicks: number;
    instagram_email_clicks: number;
  };
  type Report = {
    followers: number | null;
    change_7d: number | null;
    enquiries_28d: number;
    orders_28d: number;
    instagram: null | {
      year: number;
      last_post: string;
      experiment: keyof typeof ideas;
      skip_pct: number | null;
      skip_n: number;
      median_reach: number | null;
      reach_n: number;
      carousel_reach: number | null;
      carousel_n: number;
      promoted_excluded: number;
      unknown_promotion: number;
      top_three_save_pct: number | null;
      saves_n: number;
      after_top_three: null | {
        lower_n: number;
        higher_n: number;
        lower_reach: number;
        higher_reach: number;
        boundary_pct: number;
      };
    };
    researched: string | null;
    trends: {
      untrusted_title: string;
      untrusted_test: string;
      metric: keyof typeof metrics;
      source: string;
      published: string;
    }[];
    campaigns_28d: {
      slug: string;
      untrusted_title: string | null;
      views: number;
      email_clicks: number;
      enquiries: number;
      qualified: number;
      orders: number;
    }[];
    traffic: null | {
      campaigns_partial: boolean | null;
      as_of: string;
      totals: Totals;
      sections: Record<keyof typeof names, Totals>;
    };
    refreshed: string | null;
    traffic_failed: boolean;
  };
  let data = $state<Report>(),
    busy = $state(false),
    error = $state(false);
  const n = (x: number | null) =>
    x === null ? "—" : x.toLocaleString("pl-PL", { maximumFractionDigits: 1 });
  async function load(refresh = false) {
    if (busy) return;
    busy = true;
    error = false;
    try {
      if (refresh) await request("/api/traffic", {});
      data = await request("/api/growth");
    } catch {
      error = true;
    } finally {
      busy = false;
    }
  }
  onMount(() => {
    void load();
  });
</script>

<section class="growth" aria-label="Wzrost i ruch na stronie">
  {#if error}<p role="alert">
      Nie udało się odświeżyć raportu. <button onclick={() => load()}
        >Ponów</button
      >
    </p>{/if}
  {#if data}
    {@const ig = data.instagram}
    <div class="line">
      <h2>Co warto sprawdzić</h2>
      <span
        >{n(data.followers)} obserwujących · {data.change_7d === null
          ? "Brak porównania po 7 dniach"
          : (data.change_7d > 0 ? "+" : "") +
            n(data.change_7d) +
            " w 7 dni"}</span
      >
    </div>
    {#if ig}
      <p>
        {ideas[ig.experiment]}
        <button class="link" onclick={tests}>Strategia i eksperymenty →</button>
      </p>
      <details>
        <summary
          >Skąd ten wniosek · {ig.year} · ostatni post {ig.last_post}</summary
        >
        <p>
          Mediana zasięgu rolek {n(ig.median_reach)} ({ig.reach_n} pom.), karuzel
          {n(ig.carousel_reach)} ({ig.carousel_n} pom.). {#if ig.skip_pct !== null}Mediana
            pominięć w 3 s wyniosła {n(ig.skip_pct)}% ({ig.skip_n} pom.).{/if}
        </p>
        {#if ig.after_top_three}{@const s = ig.after_top_three}
          <p>
            Po wyłączeniu trzech rolek o największym zasięgu mediana zasięgu
            wynosiła {n(s.lower_reach)} przy pominięciach do {n(
              s.boundary_pct,
            )}% ({s.lower_n} rolek) i {n(s.higher_reach)} powyżej tej granicy ({s.higher_n}
            rolek).
          </p>{/if}
        {#if ig.top_three_save_pct !== null}<p>
            Trzy najczęściej zapisywane rolki zebrały {n(
              ig.top_three_save_pct,
            )}% zapisów wśród {ig.saves_n} rolek z pomiarem.
          </p>{/if}
        <p class="foot">
          Dane historyczne. Różny wiek publikacji i tematy wpływają na
          porównanie. Wykluczone promocje · {ig.promoted_excluded}. Nieznany
          status promocji · {ig.unknown_promotion}.
        </p>
      </details>
    {/if}
    <details>
      <summary
        >Radar trendów · {data.trends.length}
        {#if data.researched}
          · przegląd {data.researched}{/if}</summary
      >
      {#each data.trends as trend}<article>
          <strong>{trend.untrusted_title}</strong>
          <p>{trend.untrusted_test}</p>
          <small
            >{metrics[trend.metric]} ·
            <a target="_blank" rel="noopener noreferrer" href={trend.source}
              >Źródło z {trend.published} ↗</a
            ></small
          >
        </article>
      {:else}<p>
          Brak aktualnego przeglądu. Po 14 dniach propozycje wygasają.
        </p>{/each}
    </details>
    <details>
      <summary
        >Portfolio · {data.traffic
          ? n(data.traffic.totals.instagram_views) + " odsłon z Instagrama"
          : "oczekiwanie na dane"} · 28 dni</summary
      >
      {#if data.traffic}
        {@const total = data.traffic.totals}
        <p>
          {n(total.views)} odsłon, w tym {n(total.instagram_views)} z Instagrama.
          Kliknięcia w e-mail · {n(total.email_clicks)}, w tym {n(
            total.instagram_email_clicks,
          )} z Instagrama.
        </p>
        {#each Object.entries(data.traffic.sections) as [key, item]}
          <div class="line">
            <span>{names[key as keyof typeof names]}</span><span
              >{item.views} odsł. · {item.instagram_views} z IG · {item.email_clicks}
              klik. e-mail</span
            >
          </div>
        {/each}
        <p class="foot">
          Odczyt {new Date(data.refreshed!).toLocaleString("pl-PL")}. Liczymy
          odsłony od uruchomienia licznika. Link kampanii zachowuje źródło także
          przy bezpośrednim przejściu do kontaktu. Kliknięcie może nie zakończyć
          się wysłaniem wiadomości.
        </p>
        {#if data.campaigns_28d.length}
          <strong>Kampanie · do 5 z najlepszymi wynikami</strong>
          {#each data.campaigns_28d as campaign}
            <article>
              <strong>{campaign.slug}</strong>
              {#if campaign.untrusted_title}<p>
                  {campaign.untrusted_title}
                </p>{/if}
              <small
                >Odsłony {n(campaign.views)} · Kliknięcia e-mail {n(
                  campaign.email_clicks,
                )} · Zapytania {n(campaign.enquiries)} · Zakwalifikowane {n(
                  campaign.qualified,
                )} · Zamówienia {n(campaign.orders)}</small
              >
            </article>
          {/each}
        {:else if data.traffic.campaigns_partial === false}
          <p>
            Utwórz link kampanii dla wybranego posta. Po odświeżeniu ruchu
            zobaczysz tu jego wyniki.
          </p>
        {/if}
        {#if data.traffic.campaigns_partial}<p role="status">
            Osiągnięto dzienny limit kodów. Dane kampanii są częściowe.
          </p>{/if}
      {/if}
      {#if data.traffic_failed}<p role="status">
          Ostatni odczyt strony się nie powiódł. Sprawdź wdrożenie licznika i
          klucz.
        </p>{:else if !data.traffic}<p>Brak pierwszego pomiaru strony.</p>{/if}
      <p>
        Wpisy w Lightdesk ze wszystkich źródeł · zapytania {data.enquiries_28d} ·
        zamówienia {data.orders_28d}
      </p>
      <div class="line">
        <button disabled={busy} onclick={() => load(true)}
          >{busy ? "Pobieram…" : "Odśwież ruch"}</button
        ><button class="link" onclick={portfolio}>Kampanie i wyniki →</button>
      </div>
    </details>
  {:else if busy}<p>Wczytuję analizę…</p>
  {/if}
</section>

<style>
  .growth {
    margin: 0 0 24px;
    padding: 20px 24px;
    border: 1px solid var(--line);
    border-radius: 16px;
    background: #fffefa;
  }
  .line {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 8px;
    flex-wrap: wrap;
    font-size: 14px;
    color: var(--sub);
  }
  p {
    margin: 10px 0;
    max-width: 85ch;
  }
  details {
    border-top: 1px solid var(--line);
    margin: 0;
    padding: 10px 0;
  }
  summary {
    cursor: pointer;
    font-size: 15px;
    font-weight: 550;
    color: var(--green);
  }
  article {
    padding: 12px 0;
  }
  article + article {
    border-top: 1px dashed var(--line);
  }
  small {
    letter-spacing: 0.04em;
  }
  .link {
    padding: 0;
    border: 0;
    text-decoration: underline;
    text-underline-offset: 3px;
  }
</style>
