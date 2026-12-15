<script lang="ts">
  import { onMount, type Snippet } from "svelte";
  let { children, recovered }: { children: Snippet; recovered: () => void } =
    $props();
  type Time = string | null;
  type Snapshot = {
    backup: Time;
    sync: {
      enabled: boolean;
      last: Time;
      next: Time;
      failures: number;
      problem: string | null;
    };
    jobs: {
      paused: boolean;
      queued: number;
      processing: number;
      blocked: number;
      uncertain: number;
      next: Time;
      live: number;
    };
    archive: {
      configured: number;
      offline: number;
      cached: number;
      oldest: Time;
    };
    model: {
      calls: number;
      failed: number;
      pending: number;
      unpriced: number;
      estimate: number | null;
      last: boolean | null;
    };
  };
  const causes: Record<string, string> = {
    access: "Sprawdź połączenie z kontem",
    temporary: "Błąd połączenia",
    quota: "Limit Meta",
    invalid: "Błąd danych",
  };
  let open = $state(false),
    loading = $state(false),
    offline = $state(false),
    remote = $state(false);
  let snapshot = $state<Snapshot>(),
    checked = $state<Date>();
  let notify = $state(false),
    permissionError = $state(false);
  let previous = "";
  const time = (value: Time) =>
    value
      ? new Date(value).toLocaleString("pl-PL", {
          dateStyle: "short",
          timeStyle: "short",
        })
      : "—";
  function alerts(s: Snapshot) {
    return [
      s.jobs.uncertain &&
        "Sprawdź publikacje na Instagramie przed ponowną próbą",
      s.jobs.blocked && "Zablokowane publikacje",
      s.sync.problem && (causes[s.sync.problem] || "Sprawdź synchronizację"),
      s.archive.offline && "Brak dostępu do wyjazdu",
      s.model.last === false && "Ostatnia próba użycia modelu nie powiodła się",
      (!s.backup || Date.now() - Date.parse(s.backup) > 7 * 86400000) &&
        "Wykonaj kopię bazy",
    ]
      .filter(Boolean)
      .join(" · ");
  }
  let warning = $state("");
  function announce(key: string) {
    if (notify && key !== previous && (key || previous)) {
      try {
        new Notification("Lightdesk", {
          body: key
            ? "Sprawdź stan usług w panelu."
            : "Usługi działają prawidłowo.",
          tag: "lightdesk-status",
        });
      } catch {
        notify = false;
        permissionError = true;
      }
    }
    previous = key;
  }
  async function toggleNotifications() {
    if (notify) {
      notify = false;
      return;
    }
    try {
      notify =
        "Notification" in window &&
        (await Notification.requestPermission()) === "granted";
    } catch {
      notify = false;
    }
    permissionError = !notify;
    if (notify) {
      previous = "";
      announce(offline ? "offline" : warning);
    }
  }
  async function refresh() {
    if (loading) return;
    loading = true;
    try {
      const res = await fetch("/api/operations", {
        signal: AbortSignal.timeout(6000),
      });
      if (!res.ok) throw Error();
      const data: Snapshot = await res.json();
      warning = alerts(data);
      snapshot = data;
      checked = new Date();
      const reconnect = offline;
      offline = false;
      announce(warning);
      if (reconnect) recovered();
    } catch {
      offline = true;
      announce("offline");
    } finally {
      loading = false;
    }
  }
  onMount(() => {
    remote = location.hostname.endsWith(".ts.net");
    void refresh();
    const timer = setInterval(refresh, 60000);
    window.addEventListener("online", refresh);
    return () => {
      clearInterval(timer);
      window.removeEventListener("online", refresh);
    };
  });
</script>

<header>
  <div class="wrap bar">
    {@render children()}
    <button
      class="local"
      class:issue={offline || !!warning}
      aria-expanded={open}
      aria-controls="operations"
      onclick={() => {
        open = !open;
        if (open) void refresh();
      }}
    >
      <i></i>{offline
        ? "Brak połączenia"
        : warning
          ? "Wymaga uwagi"
          : remote
            ? "Tailscale"
            : "Stan usług"}
      <span aria-hidden="true">{open ? "−" : "+"}</span>
    </button>
  </div>
  {#if offline}<p class="wrap notice" role="alert">
      Brak połączenia z Lightdesk lub bazą danych. Ponawiam odczyt co minutę.
    </p>{/if}
  <section class="wrap" id="operations" hidden={!open} aria-label="Stan usług">
    <div class="bar info">
      <strong>Stan usług · {remote ? "Tailscale" : "Na tym Macu"}</strong>
      <span
        >{checked
          ? "Odczyt " + time(checked.toISOString())
          : "Oczekiwanie na dane"}</span
      >
    </div>
    {#if warning && !offline}<p class="notice" role="status">{warning}</p>{/if}
    {#if snapshot && !offline}
      {@const s = snapshot}
      <div class="stats">
        <div>
          <small>Baza danych</small>
          <strong>Połączono</strong>
          <p>Ostatnia kopia · {time(s.backup)}</p>
          <p>Na Macu uruchom <code>lightdesk backup</code></p>
        </div>
        <div>
          <small>Statystyki Meta</small>
          <strong
            >{s.sync.enabled ? "Codziennie" : "Harmonogram wyłączony"}</strong
          >
          <p>Ostatni pomiar · {time(s.sync.last)}</p>
          <p>Kolejny · {time(s.sync.next)} · Błędy {s.sync.failures}</p>
        </div>
        <div>
          <small>Archiwum Cinebase</small>
          <strong
            >Wyjazdy w bazie · {s.archive.cached} z {s.archive
              .configured}</strong
          >
          <p>Niedostępne · {s.archive.offline}</p>
          <p>Najstarszy odczyt · {time(s.archive.oldest)}</p>
        </div>
        <div>
          <small>Publikacje</small>
          <strong
            >{s.jobs.paused ? "Wstrzymano · " : ""}Czeka {s.jobs.queued} · W toku
            {s.jobs.processing}</strong
          >
          <p>Do wysłania na Instagram · {s.jobs.live}</p>
          <p>Blokady {s.jobs.blocked} · Niepewne {s.jobs.uncertain}</p>
          {#if s.jobs.next && !s.jobs.paused}<p>
              Następna próba · {time(s.jobs.next)}
            </p>{/if}
        </div>
        <div>
          <small>Model tekstowy · 30 dni</small>
          <strong>Próby {s.model.calls} · Błędy {s.model.failed}</strong>
          <p>Bez wyniku · {s.model.pending}</p>
          <p>
            Szacunek · {s.model.estimate === null
              ? "brak wyceny"
              : (s.model.estimate / 100).toLocaleString("pl-PL", {
                  style: "currency",
                  currency: "PLN",
                })} · Bez stawki {s.model.unpriced}
          </p>
        </div>
      </div>
    {/if}
    <div class="actions">
      <button disabled={loading} onclick={refresh}
        >{loading ? "Sprawdzam…" : "Odśwież stan"}</button
      >
      <button onclick={toggleNotifications}
        >{notify ? "Wyłącz powiadomienia" : "Powiadamiaj w tej karcie"}</button
      >
      {#if permissionError}<p role="status">
          Powiadomienia niedostępne. Alerty nadal widać w panelu.
        </p>{/if}
    </div>
  </section>
</header>

<style>
  .local {
    background: transparent;
    padding: 8px 10px;
    white-space: nowrap;
  }
  .issue,
  .notice {
    color: #8e3915;
  }
  .issue i {
    background: #b55320;
  }
  .info,
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
  }
  .info span,
  .stats p,
  .actions p {
    color: var(--sub);
    font-size: 13px;
  }
  .stats {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 185px), 1fr));
    gap: 18px;
    margin: 18px 0;
  }
  .stats div {
    border-top: 1px solid var(--line);
    padding-top: 12px;
  }
  .stats strong {
    display: block;
    margin: 4px 0;
    font-size: 15px;
  }
  .notice,
  .actions {
    padding: 10px 0 16px;
  }
  .actions button {
    font-size: 13px;
  }
  @media (max-width: 390px) {
    .local {
      font-size: 12px;
      padding: 6px;
      gap: 4px;
    }
  }
</style>
