import type { PersonalChoice, PersonalDefaults } from "@vangogh/engine";

// The editor origin and browser profile are the owner. Read on send so a
// second tab cannot continue using a preference the designer just revoked.
const key = "vangogh.personalDefaults";

function validate(choices: PersonalChoice[]) {
  let remaining = 2000;
  for (const { text, reason } of choices) {
    if (typeof text !== "string" || !text.trim() || (reason !== undefined && typeof reason !== "string")) {
      throw new Error("Check the wording of your personal defaults.");
    }
    remaining -= [...text].length + [...(reason ?? "")].length;
  }
  // Reserve space for the host's delimiters and explanation.
  const wire = JSON.stringify(choices).replace(/[<>]/g, "\\u003c");
  if (remaining < 0 || new TextEncoder().encode(wire).length > 7900) {
    throw new Error("Shorten your personal defaults. Keep them within 2,000 characters total, including reasons.");
  }
}

function current(): PersonalDefaults | undefined {
  const raw = localStorage.getItem(key);
  if (raw === null) return;
  const record = JSON.parse(raw) as PersonalDefaults;
  if (!/^[a-f0-9-]{36}$/i.test(record.revision) || !Array.isArray(record.choices) || !record.choices.length) {
    throw new Error("Check your personal defaults.");
  }
  const choices = record.choices.map(({ text, reason }) => ({ text, reason }));
  validate(choices);
  return { revision: record.revision, choices };
}

export function personalDefaults() {
  try {
    return current();
  } catch {
    // Blocked or invalid storage must never prevent design work or opt anyone in.
    return undefined;
  }
}

export async function saveDefaults(expected: string | undefined, choices: PersonalChoice[]) {
  function write() {
    if (current()?.revision !== expected) {
      throw new Error("Personal defaults changed in another tab. Reopen to review the latest version.");
    }
    validate(choices);
    if (choices.length) localStorage.setItem(key, JSON.stringify({ revision: crypto.randomUUID(), choices }));
    else localStorage.removeItem(key);
  }
  if (navigator.locks) await navigator.locks.request(key, write);
  else write();
}
