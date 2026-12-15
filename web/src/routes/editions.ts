export type Source = {
  trip: string;
  asset: string;
  revision: string;
  destination: string;
  url: string;
  kind: "product" | "gallery" | "contact";
  width: number | null;
  height: number | null;
};
export type Terms =
  | {
      kind: "print";
      width_mm: number;
      height_mm: number;
      paper: string;
      limit: number | null;
      checkout: boolean;
    }
  | {
      kind: "license";
      usage: string;
      territory: string;
      months: number;
      exclusive: boolean;
    };
export const labels = {
  draft: "Do akceptacji",
  ready: "Dostępna",
  paused: "Wstrzymana",
  blocked: "Zablokowana",
  sold: "Wyprzedana",
};
export type Offer = Pick<
  Source,
  "asset" | "trip" | "revision" | "destination"
> & {
  id: string;
  version: string;
  state: keyof typeof labels;
  approved: string | null;
  remaining: number | null;
  sold: number;
  url: string | null;
  ppi: number | null;
  pixels: [number, number];
  design: { title: string; price_gr: number; terms: Terms };
};
export type Receipt = {
  mode: "checkout" | "quote";
  quantity: number;
  summary: string;
  total_gr: number;
};
export const master = (s: Pick<Source, "asset" | "trip" | "revision">) =>
  "/api/editions/master/" + s.trip + "/" + s.asset + "/" + s.revision;
const currency = new Intl.NumberFormat("pl-PL", {
  style: "currency",
  currency: "PLN",
});
export const money = (gr: number) => currency.format(gr / 100);
export async function request(url: string, body?: object | File) {
  const res = await fetch(
    url,
    body
      ? {
          method: "POST",
          headers: {
            "X-Lightdesk": "1",
            "Content-Type":
              body instanceof File ? "image/jpeg" : "application/json",
          },
          body: body instanceof File ? body : JSON.stringify(body),
        }
      : {},
  );
  if (!res.ok) throw Error(await res.text());
  return res.json();
}
