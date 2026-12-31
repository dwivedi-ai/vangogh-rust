import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { NoteBody } from "../../components/NoteBody";

const NOTE = `---
id: R-001
title: Reading measure
status: current
---
## Answer
Keep 17 px; narrow posts to about 70 characters.

## Findings
| # | Finding | Grade | Source | So what here |
|---|---|---|---|---|
| 1 | 55 cpl balanced speed \\| comprehension | B [S] | Dyson 2001 | Upper bound |

## Open questions
- Phone share?
- Devanagari fallback?
`;

describe("research note reader (S4.6c)", () => {
  it("exposes the affected design and asset revision without fetching remote evidence", () => {
    const id = "01K00000000000000000000000";
    const other = "01K00000000000000000000001";
    const hash = "a".repeat(64);
    const md = `---\napplies_to: [Checkout, File ${id} · Layers 1:2, 1:3, File ${other} · Layers 1:4]\n---\n- asset:${id}@${hash}\n- ![link](https://outside.invalid)\n<img src=x>`;
    const { container } = render(<NoteBody projectId={id} markdown={md} />);
    expect(screen.getByRole("link", { name: "Layer 1:2" }).getAttribute("href")).toBe(`/files/${id}?node=1%3A2`);
    expect(screen.getByRole("link", { name: "Layer 1:3" }).getAttribute("href")).toBe(`/files/${id}?node=1%3A3`);
    expect(screen.getByRole("link", { name: "Layer 1:4" }).getAttribute("href")).toBe(`/files/${other}?node=1%3A4`);
    expect(screen.getByRole("link", { name: /View asset/ }).getAttribute("href")).toContain(`/projects/${id}?asset=`);
    expect(container.querySelector("img, a[href^='http']")).toBeNull();
  });

  it("renders the note body without its frontmatter: headings, tables, lists", () => {
    const { container } = render(<NoteBody markdown={NOTE} />);
    expect(container.textContent).not.toContain("id: R-001");
    expect(screen.getByRole("heading", { name: "Findings" })).toBeTruthy();
    const cells = [...container.querySelectorAll("tbody td")].map((td) => td.textContent);
    expect(cells).toEqual(["1", "55 cpl balanced speed | comprehension", "B [S]", "Dyson 2001", "Upper bound"]);
    expect([...container.querySelectorAll("th")].map((th) => th.textContent)).toEqual(["#", "Finding", "Grade", "Source", "So what here"]);
    expect([...container.querySelectorAll("li")].map((li) => li.textContent)).toEqual(["Phone share?", "Devanagari fallback?"]);
    expect(screen.getByText("Keep 17 px; narrow posts to about 70 characters.")).toBeTruthy();
  });
});
