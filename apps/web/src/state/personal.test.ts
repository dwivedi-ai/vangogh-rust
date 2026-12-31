import { afterEach, expect, it, vi } from "vitest";
import { personalDefaults, saveDefaults } from "./personal";

const key = "vangogh.personalDefaults";
const choice = { text: "Preserve line breaks", reason: "Poetry" };

afterEach(() => {
  vi.restoreAllMocks();
  localStorage.removeItem(key);
});

it("keeps only reviewed choices, rejects stale edits and permits revocation", async () => {
  expect(personalDefaults()).toBeUndefined();
  await saveDefaults(undefined, [choice]);
  const first = personalDefaults()!;
  expect(first.choices).toEqual([choice]);
  await saveDefaults(first.revision, [{ text: "Keep verse breaks" }]);
  const revised = personalDefaults()!;
  expect(revised.revision).not.toBe(first.revision);
  await expect(saveDefaults(first.revision, [])).rejects.toThrow(/another tab/);
  expect(personalDefaults()).toEqual(revised);
  await saveDefaults(revised.revision, []);
  expect(localStorage.getItem(key)).toBeNull();
  await expect(saveDefaults(revised.revision, [choice])).rejects.toThrow(/another tab/);
});

it("fails closed on malformed, empty or inaccessible records without overwriting them", async () => {
  for (const raw of ["{", JSON.stringify({ revision: crypto.randomUUID(), choices: [] }),
    JSON.stringify({ revision: crypto.randomUUID(), choices: [{ text: "  " }] })]) {
    localStorage.setItem(key, raw);
    expect(personalDefaults()).toBeUndefined();
    await expect(saveDefaults(undefined, [choice])).rejects.toThrow();
    expect(localStorage.getItem(key)).toBe(raw);
  }
  vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => { throw new Error("Blocked"); });
  expect(personalDefaults()).toBeUndefined();
  await expect(saveDefaults(undefined, [choice])).rejects.toThrow("Blocked");
});

it("checks Unicode length, reasons and escaped bytes before writing", async () => {
  const wide = { text: "絵".repeat(2000) };
  await saveDefaults(undefined, [wide]);
  const saved = personalDefaults()!;
  for (const invalid of [[{ ...wide, reason: "a" }], [{ text: "<".repeat(1500) }], [{ text: " " }]]) {
    await expect(saveDefaults(saved.revision, invalid)).rejects.toThrow();
    expect(personalDefaults()).toEqual(saved);
  }
});
