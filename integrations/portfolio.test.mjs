import assert from "node:assert/strict";
import test from "node:test";
import { connectPortfolioForm, enquiry } from "./portfolio.mjs";

test("only consented form events can be projected into local results", () => {
  const tag = "d".repeat(32);
  const url =
    "https://example.org/pl/contact?utm_source=instagram&utm_medium=social&utm_campaign=winter&utm_content=" +
    tag;
  const form = new EventTarget();
  connectPortfolioForm(form);
  function collect(href, consent) {
    globalThis.window = { location: { href } };
    const formData = new FormData();
    formData.set("email", "test@example.invalid");
    formData.set("message", "private text");
    formData.set("ld_event", "stale");
    formData.set("ld_content", "stale");
    if (consent) formData.set("ld_consent", "yes");
    form.dispatchEvent(Object.assign(new Event("formdata"), { formData }));
    return Object.fromEntries(formData);
  }
  try {
    const off = collect(url, false);
    assert.equal(off.ld_event, undefined);
    assert.equal(off.ld_content, undefined);
    assert.equal(enquiry(off, "2026-01-01", false), null);
    const row = collect(url, true);
    assert.match(row.ld_event, /^[0-9a-f]{32}$/);
    assert.equal(row.ld_event, collect(url, true).ld_event);
    assert.equal(row.email, "test@example.invalid");
    assert.deepEqual(enquiry(row, "2026-01-01", true), {
      event_id: row.ld_event,
      day: "2026-01-01",
      kind: "enquiry",
      qualified: true,
      utm_content: tag,
    });
    form.dispatchEvent(new Event("reset"));
    const next = collect(url + "&utm_content=" + tag, true);
    assert.notEqual(next.ld_event, row.ld_event);
    assert.equal(enquiry(next, "2026-01-02", false).utm_content, null);
    assert.equal(
      collect(url.replace("instagram", "other"), true).ld_content,
      undefined,
    );
    assert.equal(collect(url.replace(tag, "bad"), true).ld_content, undefined);
    assert.equal(
      enquiry({ ...row, ld_event: ["a".repeat(32)] }, "2026-01-02", false),
      null,
    );
  } finally {
    delete globalThis.window;
  }
});
