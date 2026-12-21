export const metrics = {
  reach: "Zasięg",
  saves: "Zapisania",
  skip: "Pominięcia w 3 s",
  shares: "Udostępnienia",
  clicks: "Kliknięcia e-mail",
};

const states = {
  empty: "Brak przeglądu. Możesz planować testy na podstawie historii.",
  stale: "Przegląd wygasł. Poproś o aktualne źródła.",
  invalid: "Nie można potwierdzić źródeł. Prześlij poprawiony przegląd.",
  partial: "Część źródeł wygasła. Pokazujemy tylko aktualne.",
  fresh: "Aktualny przegląd",
};

export type Update = {
  researched: string | null;
  radar_status: keyof typeof states;
};

export type Trend = {
  untrusted_title: string;
  untrusted_test: string;
  metric: keyof typeof metrics;
  source: string;
  published: string;
  age_days: number;
  focus?: "photography" | "travel";
};

export function status(data: Update) {
  return (
    states[data.radar_status] +
    (data.researched ? " · " + data.researched + " UTC" : "")
  );
}
