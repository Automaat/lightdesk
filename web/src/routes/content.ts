export function reelCaption(value: string) {
  const line = value.split(/[\r\n]/, 1)[0].replace(/[\p{Cc}\p{Cs}]/gu, " ");
  const { read } = new TextEncoder().encodeInto(line, new Uint8Array(120));
  return line.slice(0, read);
}

export const formats = {
  reel: "Rolka",
  carousel: "Karuzela",
  image: "Zdjęcie",
  story: "Relacja",
};
export const stages = { draft: "Szkic", ready: "Gotowe", done: "Zrealizowane" };
export type Kind = keyof typeof formats;
export type HistoryItem = {
  id: string;
  kind: Kind | "video";
  title: string;
  at: string;
  cover: string | null;
  reach: number | null;
  skip: number | null;
  saves: number | null;
  shares: number | null;
};
export type Draft = {
  day: string;
  slot: string;
  kind: Kind;
  title: string;
  caption: string;
  source: string | null;
  stage: keyof typeof stages;
  jpeg?: string;
};
export type Entry = Draft & { id: string; revision: string; cover: boolean };
export type Group = {
  dimension: "topic" | "format" | "hook" | "skip";
  label: string;
  kind: HistoryItem["kind"];
  stats: {
    count: number;
    reach_n: number;
    reach: number | null;
    rate_n: number;
    rate: number | null;
    skip_n: number;
    skip: number | null;
    example: string | null;
  };
};
export type Board = {
  drafts: Entry[];
  history: HistoryItem[];
  analysis: {
    year: number | null;
    unknown: number;
    excluded: number;
    groups: Group[];
  };
};
export const kindName = (kind: HistoryItem["kind"]) =>
  kind === "video" ? "Film" : formats[kind];
export const num = (value: number | null) =>
  value === null
    ? "—"
    : value.toLocaleString("pl-PL", { maximumFractionDigits: 1 });
export const localDay = (d: Date) =>
  [
    d.getFullYear(),
    String(d.getMonth() + 1).padStart(2, "0"),
    String(d.getDate()).padStart(2, "0"),
  ].join("-");
export function shift(day: string, n: number) {
  const d = new Date(day + "T12:00:00");
  d.setDate(d.getDate() + n);
  return localDay(d);
}
export function monday(day: string) {
  return shift(day, -((new Date(day + "T12:00:00").getDay() + 6) % 7));
}
export function planned(drafts: Entry[], start: string, end: string) {
  return drafts
    .filter(
      (d) =>
        d.stage !== "done" &&
        d.kind !== "story" &&
        d.day >= start &&
        d.day <= end,
    )
    .sort((a, b) => (b.day + b.slot).localeCompare(a.day + a.slot));
}
export function cover(
  item: Entry | HistoryItem,
  history: HistoryItem[],
): string | null {
  if ("at" in item)
    return item.cover
      ? "/api/content/cover/post/" +
          item.id +
          "?v=" +
          encodeURIComponent(item.cover)
      : null;
  if (item.cover)
    return "/api/content/cover/draft/" + item.id + "?v=" + item.revision;
  const source = history.find((p) => p.id === item.source);
  return source ? cover(source, history) : null;
}
export function rank(groups: Group[], metric: "reach" | "rate" | "skip") {
  return [...groups].sort((a, b) => {
    const x = a.stats[metric],
      y = b.stats[metric];
    if (x === null || y === null)
      return Number(x === null) - Number(y === null);
    const sparse =
      Number(a.stats[(metric + "_n") as "reach_n" | "rate_n" | "skip_n"] < 3) -
      Number(b.stats[(metric + "_n") as "reach_n" | "rate_n" | "skip_n"] < 3);
    return sparse || (metric === "skip" ? x - y : y - x);
  });
}

export function proposeWeek(
  board: Board,
  week: string,
  today: string,
  reserved: string[] = [],
): Draft[] {
  const days = Array.from({ length: 7 }, (_, i) => shift(week, i)).filter(
    (day) =>
      day > today &&
      !reserved.includes(day) &&
      !board.drafts.some((d) => d.day === day),
  );
  const order =
    days.length >= 5
      ? [1, Math.floor(days.length / 2), days.length - 1]
      : days.map((_, i) => i);
  const recent = new Set(
    board.drafts
      .filter((d) => d.day >= shift(week, -28) && d.day < shift(week, 7))
      .map((d) => d.source),
  );
  const candidates = rank(
    board.analysis.groups.filter(
      (g) => g.dimension === "topic" && g.stats.example && g.stats.reach_n >= 3,
    ),
    "reach",
  );
  const pick = (kind: Kind) =>
    candidates.find((g) => g.kind === kind && !recent.has(g.stats.example));
  const reel = pick("reel"),
    carousel = pick("carousel");
  const items: Draft[] = [];
  const add = (
    kind: Kind,
    slot: string,
    title: string,
    caption: string,
    ref?: Group,
  ) => {
    const index = order[items.length];
    if (index === undefined) return;
    items.push({
      day: days[index],
      slot,
      kind,
      title: title.slice(0, 120),
      caption,
      source: ref?.stats.example ?? null,
      stage: "draft",
    });
  };
  add(
    "reel",
    "18:00",
    (reel?.label ?? "Za kulisami") + " · od zdjęcia do sceny",
    "Najpierw gotowe zdjęcie, potem szerszy plan i detal. Który z tych kadrów zatrzymał Cię na dłużej?",
    reel,
  );
  add(
    "story",
    "12:00",
    "Ankieta · wybór kadru",
    "Co pokazać w kolejnym poście?\nA · Szeroki plan\nB · Detale",
  );
  add(
    "carousel",
    "18:00",
    (carousel?.label ?? "Seria zdjęć") + " · trzy spojrzenia",
    "Jedno miejsce, trzy spojrzenia. Cała scena, detal i mój ulubiony kadr. Które zdjęcie wybierasz — 1, 2 czy 3?",
    carousel,
  );
  return items;
}
