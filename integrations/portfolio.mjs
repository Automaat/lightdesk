// Optional adapter for a portfolio form that uses new FormData(form).
const opaque = /^[a-f0-9]{32}$/;

function tag(url) {
  const params = new URL(url).searchParams;
  const one = (key) =>
    params.getAll(key).length === 1 ? params.get(key) : null;
  const content = one("utm_content");
  if (
    one("utm_source") !== "instagram" ||
    one("utm_medium") !== "social" ||
    !/^[a-z][a-z0-9_-]{0,79}$/.test(one("utm_campaign") ?? "") ||
    !opaque.test(content ?? "")
  )
    return null;
  return content;
}

export function connectPortfolioForm(form) {
  let eventId;
  form.addEventListener("reset", () => {
    eventId = undefined;
  });
  form.addEventListener("formdata", ({ formData }) => {
    formData.delete("ld_event");
    formData.delete("ld_content");
    const consent = formData.getAll("ld_consent");
    if (consent.length !== 1 || consent[0] !== "yes") return;
    // Keep retries of one submission together until the form resets.
    eventId ??= crypto.randomUUID().replaceAll("-", "");
    formData.set("ld_event", eventId);
    const content = tag(window.location.href);
    if (content) formData.set("ld_content", content);
  });
}

// Run privately against confirmed submissions. Only these fields cross into Lightdesk.
export function enquiry(fields, day, qualified) {
  if (
    fields.ld_consent !== "yes" ||
    typeof fields.ld_event !== "string" ||
    !opaque.test(fields.ld_event) ||
    typeof day !== "string" ||
    !/^\d{4}-\d{2}-\d{2}$/.test(day) ||
    typeof qualified !== "boolean"
  )
    return null;
  const content = fields.ld_content;
  return {
    event_id: fields.ld_event,
    day,
    kind: "enquiry",
    qualified,
    utm_content:
      typeof content === "string" && opaque.test(content) ? content : null,
  };
}
