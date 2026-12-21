// Driven by synthetic_monday_panel with a disposable database and a loopback router.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { join } from "node:path";
import { writeFile } from "node:fs/promises";
const [, , host, week, root] = process.argv;
assert.match(host, /^http:\/\/127\.0\.0\.1:\d+$/);
const { chromium } = createRequire(join(root, "package.json"))("playwright");
const browser = await chromium.launch({
  executablePath: process.env.LIGHTDESK_CHROMIUM,
});
const page = await browser.newPage({
  locale: "pl-PL",
  timezoneId: "UTC",
  viewport: { width: 1440, height: 1000 },
});
page.setDefaultTimeout(7500);
await page.route("**/*", (route) =>
  route
    .request()
    .url()
    .startsWith(host + "/")
    ? route.continue()
    : route.abort(),
);
const dialogs = [];
page.on("dialog", async (d) => {
  dialogs.push(d.message());
  await d.accept();
});
const pageErrors = [];
page.on("pageerror", (err) => pageErrors.push(err.message));
page.on("response", async (r) => {
  if (r.status() >= 400)
    console.error(r.status(), r.url(), await r.text().catch(() => ""));
});
const base = "/api/plan/" + week;
const api = async (path, body, expected = 200) => {
  const r = await fetch(
    host + path,
    body === undefined
      ? {}
      : {
          method: "POST",
          headers: { "X-Lightdesk": "1", "Content-Type": "application/json" },
          body: JSON.stringify(body),
        },
  );
  assert.equal(
    r.status,
    expected,
    path + " " + r.status + " " + (r.status === expected ? "" : await r.text()),
  );
  if (r.headers.get("content-type")?.includes("zip"))
    return Buffer.from(await r.arrayBuffer());
  if (r.headers.get("content-type")?.includes("json")) return r.json();
};
const button = (name, area = page) =>
  area.getByRole("button", { name, exact: true });
const shot = (name) =>
  page.screenshot({ path: join(root, name + ".png"), fullPage: true });
const log = (msg) => console.log(new Date().toISOString(), msg);
try {
  log("start");
  await page.clock.setFixedTime(new Date(week + "T08:00:00Z"));
  await page.goto(host);
  await button("Plan tygodnia").click();
  const articles = page.locator('article[id^="plan-day-"]');
  await articles.nth(2).waitFor();
  const plan = await api(base);
  assert.equal(plan.cards.length, 3);
  for (const c of plan.cards)
    assert(c.reason && c.slot.proposal.time && c.preview);
  await page.waitForFunction(
    () =>
      [...document.querySelectorAll('article[id^="plan-day-"] img')].filter(
        (i) => i.naturalWidth,
      ).length >= 3,
  );
  await shot("monday");
  const photo = plan.cards.find((c) => c.kind !== "video");
  const day = photo.slot.day;
  const area = page.locator("#plan-day-" + day);
  const other = plan.cards.filter((c) => c !== photo);
  await button("Akceptuj propozycję", area).click();
  await button("Cofnij akceptację propozycji", area).waitFor();
  const changed = page.locator("#plan-day-" + other[0].slot.day);
  const saved = page.waitForResponse(
    (r) => r.url() === host + base && r.request().method() === "POST",
  );
  await changed.locator('input[type="time"]').fill("16:45");
  assert.equal((await saved).status(), 200);
  await button(
    "Odrzuć",
    page.locator("#plan-day-" + other[1].slot.day),
  ).click();
  await articles.nth(2).waitFor({ state: "detached" });
  const edited = await api(base);
  assert.equal(
    edited.cards.find((c) => c.slot.day === other[0].slot.day).slot.proposal
      .time,
    "16:45",
  );
  await button("Akceptuj propozycję", changed).click();
  await button("Zatwierdź cały plan").click();
  await button("Przegląd postów").waitFor();
  const approved = await api(base);
  const refs = approved.choices
    .filter((c) => c.kind !== "video")
    .map(({ asset, revision }) => ({ asset, revision }));
  assert.equal(refs.length, 2);
  const render = async (kind, order, extra = {}, target = day) => {
    const { version } = await api(base + "/renders", {
      version: approved.version,
      day: target,
      kind,
      focus: 50,
      order,
      ...extra,
    });
    const current = (await api(base + "/renders")).versions.find(
      (v) => v.chosen && v.request.day === target,
    );
    await api(base + "/renders/" + version, {
      expected: current?.version ?? "",
    });
  };
  await render("carousel", refs);
  await button("Odśwież").click();
  await area.getByText("Tekst publikacji · PL / EN").click();
  await area
    .getByLabel("Opis", { exact: true })
    .fill("Kolor i światło nad jeziorem.");
  const alt = area.getByLabel(/Tekst alternatywny/);
  await alt.nth(0).fill("Czerwony kadr testowy");
  await alt.nth(1).fill("Niebieski kadr testowy");
  await button("Zatwierdź tekst", area).click();
  await area.getByText("Tekst zatwierdzony. Nic nie opublikowano.").waitFor();
  assert(dialogs.some((s) => s.includes("Potwierdzasz fakty")));
  await shot("caption");
  log("caption accepted");
  await button("Przegląd postów").click();
  const review = page.locator("#post-review-" + day);
  await button("Akceptuj", review).click();
  const download = page.waitForEvent("download");
  await review
    .getByRole("button", { name: /Pobierz do publikacji ręcznej/ })
    .click();
  await (await download).saveAs(join(root, "instagram.zip"));
  await page.getByText(/paczka pobrana/).waitFor();
  const results = () => api(base + "/results");
  assert.deepEqual((await results()).results, []);
  const card = async () =>
    (await api(base + "/review")).cards.find((c) => c.day === day);
  const { expected } = await card();
  const variant = {
    expected,
    channel: "youtube",
    target: "Test",
    title: "Światło",
    body: "Kolor",
    credit: "Autor",
    alt: "Czerwony kadr",
    slide: 1,
    focus: 50,
    destination: null,
  };
  const { proof } = await api(base + "/channels", {
    action: "preview",
    variant,
  });
  const shorts = await api(base + "/channels", {
    action: "export",
    variant,
    proof,
    consent: true,
    rights: true,
    subscribers: false,
  });
  assert(shorts.includes(Buffer.from("video.mp4")));
  await writeFile(join(root, "shorts.zip"), shorts);
  assert.deepEqual((await results()).results, []);
  const now = new Date().toISOString();
  await api("/api/import", [
    {
      account_id: "4242",
      media_id: "123",
      observed_at: now,
      published_at: now,
      title: "Kolor",
      format: "carousel",
      reach: 100,
    },
  ]);
  await button("Sprawdź ponownie").click();
  await page.getByRole("button", { name: /Potwierdź post 123/ }).click();
  await page.getByText(/24 h · Oczekuje/).waitFor();
  assert.equal((await results()).results.length, 1);
  await shot("confirmed");
  log("manual Instagram and Shorts, confirmed");
  const copy = base + "/copy/" + day + "?language=pl";
  const approveCopy = async (caption, path = copy) => {
    const { binding, version, facts } = await api(path);
    await api(path, {
      approve: true,
      binding,
      expected: version,
      content: {
        notes: {
          voice: "",
          visual: facts.map(() => ""),
          technical: false,
          location: false,
        },
        text: {
          caption,
          alt: facts.map((f) => "Kadr " + f.asset),
          cta: "",
          hook: "",
        },
      },
    });
  };
  const story = other[0];
  const storyDay = story.slot.day;
  const orderForStory = [
    refs[0],
    ...approved.choices
      .filter((c) => c.asset === story.slot.asset && c.asset !== refs[0].asset)
      .map(({ asset, revision }) => ({ asset, revision })),
  ];
  await render("story", orderForStory, { audio: { mode: "silent" } }, storyDay);
  await approveCopy("Relacja", base + "/copy/" + storyDay + "?language=pl");
  const storyCard = async () =>
    (await api(base + "/review")).cards.find((c) => c.day === storyDay);
  await api(base + "/review", {
    action: "approve",
    day: storyDay,
    expected: (await storyCard()).expected,
    at: story.date + "T16:45:00Z",
  });
  const storyToken = (await storyCard()).expected;
  await api(base + "/manual", { action: "export", expected: storyToken });
  const published = new Date().toISOString().slice(0, 19);
  const receipt = (await results()).exports.find(
    (e) => e.day === storyDay,
  ).receipt;
  for (const offset of [-120000, 120000]) {
    await api(
      base + "/manual",
      {
        action: "confirm",
        expected: storyToken,
        receipt,
        media: "234",
        published: new Date(Date.now() + offset).toISOString(),
      },
      422,
    );
  }
  await button("Sprawdź ponownie").click();
  await page.getByLabel("ID relacji").fill("234");
  const clock = page.getByLabel("Czas publikacji", { exact: true });
  await clock.fill(published);
  assert(await clock.evaluate((i) => i.checkValidity() && i.step === "1"));
  const confirmed = page.waitForResponse(
    (r) => r.url() === host + base + "/manual",
  );
  await button("Potwierdź relację").click();
  assert.equal((await confirmed).status(), 200);
  const savedStory = (await results()).results.find((r) => r.day === storyDay);
  assert.equal(
    Date.parse(savedStory.published_at),
    Date.parse(published + "Z"),
  );
  log("Story confirmed to the second, earlier and future times rejected");
  const queue = base + "/queue";
  const stale = async (name, change) => {
    await approveCopy("Podróż " + name);
    const at = photo.date + "T18:00:00Z";
    await api(base + "/review", {
      expected: (await card()).expected,
      day,
      at,
      action: "approve",
    });
    const old = await card();
    assert.equal(old.state, "approve");
    const body = { expected: old.expected };
    const job = await api(queue, body);
    assert.deepEqual(await api(queue, body), job);
    await change(old);
    await api(queue, body, 409);
    await api(base + "/manual", { action: "export", ...body }, 409);
    await api("/simulate", at);
    const status = (await api("/api/publications")).jobs.find(
      (j) => j.id === job.id,
    );
    assert.equal(status.phase, "blocked", JSON.stringify(status));
    assert.equal(status.problem, "changed");
    log("blocked " + name);
  };
  await stale("caption", () => approveCopy("Opis po korekcie"));
  await stale("time", (old) =>
    api(base + "/review", {
      action: "approve",
      day,
      expected: old.expected,
      at: photo.date + "T19:00:00Z",
    }),
  );
  await stale("order", () => render("carousel", [...refs].reverse()));
  const silent = { mode: "silent" };
  const reel = (order, cover, audio = silent) =>
    render("reel", order, { cover, audio });
  await reel(refs, 0);
  await stale("cover", () => reel(refs, 1));
  const video = approved.choices.find((c) => c.kind === "video");
  const order = [
    refs.find((c) => c.asset === photo.slot.asset),
    { asset: video.asset, revision: video.revision },
  ];
  await stale("assets", () => reel(order, 1));
  const tone = execFileSync(join(process.env.LIGHTDESK_TEST_TOOLS, "ffmpeg"), [
    "-v",
    "error",
    "-f",
    "lavfi",
    "-i",
    "sine=frequency=440:duration=12",
    "-f",
    "mp3",
    "pipe:1",
  ]);
  await stale("music", () =>
    reel(order, 1, {
      mode: "music",
      licensed_sha256: createHash("sha256").update(tone).digest("hex"),
      mp3: tone.toString("base64"),
    }),
  );
  await stale("rights", () =>
    api("/api/archive/1/review", {
      action: "rights",
      asset: photo.slot.asset,
      revision: photo.slot.revision,
      expected: "allowed",
      target: "blocked",
    }),
  );
  assert.deepEqual(pageErrors, []);
  log("finished");
} catch (e) {
  console.error(
    "Panel failure",
    e.message,
    (await page.locator("body").innerText()).slice(-650),
  );
  await shot("failure");
  throw e;
} finally {
  await browser.close();
}
