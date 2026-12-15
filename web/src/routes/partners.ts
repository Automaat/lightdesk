export const stages = {
  qualified: "Zakwalifikowane",
  proposal: "Oferta",
  negotiation: "Negocjacje",
  won: "Wygrane",
  lost: "Zamknięte bez umowy",
};
export type Details = {
  organization: string;
  fit: string;
  offer: string;
  rights: string;
  stage: keyof typeof stages;
  follow_up: string | null;
  deadline: string | null;
};
export type Lead = {
  id: string;
  version: string;
  details: Details;
  draft: string;
  due: boolean;
  enquiry: string | null;
  last_approval: string | null;
};
export type Desk = {
  today: string;
  leads: Lead[];
  sources: { event: string; day: string; campaign: string | null }[];
  metrics: null | {
    days: number;
    start: string;
    end: string;
    median: number;
    followers: number | null;
    measured: string | null;
  };
};
export const closed = (lead: Lead) =>
  ["won", "lost"].includes(lead.details.stage);
export type Preview = {
  content: string;
  fingerprint: string;
  format: "txt" | "html";
  date: string;
  approved: boolean;
};
