import test from "node:test";
import assert from "node:assert/strict";
import {
  monday,
  shift,
  cover,
  planned,
  rank,
  proposeWeek,
  reelCaption,
} from "../web/src/routes/content.ts";

test("Reel captions fit 120 UTF-8 bytes without splitting characters", () => {
  assert.equal(reelCaption("ą".repeat(61)), "ą".repeat(60));
  assert.equal(reelCaption("a".repeat(119) + "😀x"), "a".repeat(119));
  assert.equal(reelCaption("😀".repeat(31)), "😀".repeat(30));
  assert.equal(reelCaption("Świt\r\nNoc"), "Świt");
  assert.equal(reelCaption("Świt\t☀"), "Świt ☀");
  assert.equal(reelCaption(""), "");
});

test("calendar dates cross DST, year and week boundaries", () => {
  assert.equal(monday("2027-01-03"), "2026-12-28");
  assert.equal(shift("2027-03-28", 1), "2027-03-29");
  assert.equal(shift("2027-10-31", 1), "2027-11-01");
});
test("projected profile excludes stories, completed and out-of-window entries", () => {
  const a = { day: "2027-01-01", slot: "09:00", kind: "image", stage: "ready" };
  const b = { ...a, slot: "11:00" };
  const other = [
    { ...a, stage: "done" },
    { ...a, kind: "story" },
    { ...a, day: "2026-12-31" },
    { ...a, day: "2027-01-04" },
  ];
  assert.deepEqual(planned([a, ...other, b], "2027-01-01", "2027-01-03"), [
    b,
    a,
  ]);
  const history = [{ id: "2", at: "2025", cover: "x" }];
  assert.equal(
    cover({ ...a, source: "2" }, history),
    "/api/content/cover/post/2?v=x",
  );
  assert.equal(
    cover({ ...a, source: "2", id: "4", cover: true, revision: "3" }, history),
    "/api/content/cover/draft/4?v=3",
  );
});
test("week proposals respect occupied days, sparse topics and recent usage", () => {
  const group = (id, n, reach) => ({
    dimension: "topic",
    kind: "reel",
    label: "Coast",
    stats: { reach_n: n, reach, example: id },
  });
  const groups = [group("1", 1, 5000), group("2", 4, 900), group("3", 3, 350)];
  const board = {
    drafts: [{ day: "2027-01-04", source: "2" }, { day: "2027-01-06" }],
    analysis: { groups },
  };
  const week = proposeWeek(board, "2027-01-04", "2027-01-04");
  assert.deepEqual(
    week.map((p) => p.kind),
    ["reel", "story", "carousel"],
  );
  assert.equal(week[0].source, "3");
  assert.equal(new Set(week.map((p) => p.day)).size, 3);
  assert.ok(
    week.every(
      (p) =>
        p.day > "2027-01-04" && p.day !== "2027-01-06" && p.stage === "draft",
    ),
  );
  assert.deepEqual(proposeWeek(board, "2027-01-04", "2027-01-10"), []);
  assert.equal(rank(groups, "reach")[0].stats.example, "2");
});
