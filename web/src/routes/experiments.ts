export const factors = {
  opening: "Pierwszy kadr",
  exif: "Dane EXIF",
  series: "Seria",
  presence: "Fotograf w kadrze",
  timing: "Pora publikacji",
};
export const metrics = {
  saves: "Zapisy / 1000",
  shares: "Udostępnienia / 1000",
  follows: "Obserwacje / 1000",
  watch: "Sekundy oglądania / odbiorcę",
};
export const formats = {
  image: "Zdjęcie",
  carousel: "Karuzela",
  reel: "Rolka",
  video: "Film",
};
export type Design = {
  factor: keyof typeof factors;
  format: keyof typeof formats;
  metric: keyof typeof metrics;
  hypothesis: string;
  variants: [string, string];
};
export type Hint = Pick<Design, "factor" | "format" | "metric"> & {
  id: string;
  variant: string;
  median: number;
  other: number;
  n: number;
  otherN: number;
};
const number = new Intl.NumberFormat("pl-PL", { maximumFractionDigits: 2 });
export const format = (n: number | null) =>
  n === null ? "—" : number.format(n);
