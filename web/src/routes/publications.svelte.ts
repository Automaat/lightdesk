export const phases = {
  queued: "W kolejce",
  processing: "Instagram przetwarza pliki",
  sending: "Potwierdzanie publikacji",
  published: "Opublikowano",
  uncertain: "Sprawdź na Instagramie przed kolejną próbą",
  blocked: "Wstrzymano zadanie",
  simulated: "Symulacja zakończona",
  cancelled: "Anulowano",
};
export const problems = {
  access: "Sprawdź konto i uprawnienia",
  quota: "Limit Instagrama",
  format: "Sprawdź format plików lub tekst",
  changed: "Zmieniono akceptację lub materiały",
  storage: "Sprawdź konfigurację dostarczania plików",
  network: "Problem z połączeniem",
  late: "Minęło ponad 15 minut od terminu",
  container: "Instagram odrzucił materiał",
  processing: "Oczekiwanie na przetworzenie",
  check: "Trwa sprawdzanie odpowiedzi Instagrama",
};
type Job = {
  id: string;
  approval: string;
  live: boolean;
  at: string;
  phase: keyof typeof phases;
  media: string | null;
  problem: keyof typeof problems | null;
  next: string;
  attempts: number;
};
type Status = { jobs: Job[]; paused: boolean; live: boolean };
export class Publications {
  data = $state<Status>();
  busy = $state(false);
  error = $state("");
  info = $state("");
  private serial = 0;
  async update(body?: object, week?: string) {
    if (this.busy) return;
    const generation = ++this.serial;
    if (body) {
      this.busy = true;
      this.info = "";
    }
    this.error = "";
    try {
      if (body) {
        const result = await fetch(
          week ? "/api/plan/" + week + "/queue" : "/api/publications",
          {
            method: "POST",
            headers: { "X-Lightdesk": "1", "Content-Type": "application/json" },
            body: JSON.stringify(body),
          },
        );
        if (!result.ok) throw Error(await result.text());
        this.info = week
          ? "Zapisano zadanie w kolejce."
          : "Zaktualizowano kolejkę.";
      }
      const result = await fetch("/api/publications");
      if (!result.ok) throw Error(await result.text());
      const status: Status = await result.json();
      if (this.serial === generation) this.data = status;
    } catch (e) {
      if (this.serial === generation)
        this.error =
          (e instanceof Error && e.message) || "Sprawdź stan kolejki.";
    } finally {
      if (body) this.busy = false;
    }
  }
  schedule(week: string, expected: string, live: boolean, description: string) {
    if (
      live &&
      !confirm(
        "Zaplanować rzeczywistą publikację na Instagramie? " +
          description +
          " Gotowe pliki trafią do R2 i Meta.",
      )
    )
      return;
    void this.update(
      { expected, live, confirm: live ? "PUBLISH" : null },
      week,
    );
  }
}
