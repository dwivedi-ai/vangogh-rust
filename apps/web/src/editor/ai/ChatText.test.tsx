import { render } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { ChatText } from "./ChatText";

const html = (text: string) => render(<p>{<ChatText text={text} />}</p>).container.firstElementChild!.innerHTML;

describe("ChatText", () => {
  it("shows Markdown emphasis as emphasis, without its marks", () => {
    expect(html("I'll use **Ready for review** on Home and *keep* the arrows.")).toBe(
      "I'll use <strong>Ready for review</strong> on Home and <em>keep</em> the arrows.",
    );
    expect(html("Rename `Active AI sessions` now")).toBe("Rename Active AI sessions now");
    expect(html("## Summary\nDone.")).toBe("<strong>Summary</strong>\nDone.");
  });

  it("keeps paragraphs, ordinary punctuation and HTML as text", () => {
    expect(html("a * b * c, snake_case_name, 2*3")).toBe("a * b * c, snake_case_name, 2*3");
    expect(html("One.\n\nTwo <b>x</b>")).toBe("One.\n\nTwo &lt;b&gt;x&lt;/b&gt;");
    expect(html("**bold with *em* inside**")).toBe("<strong>bold with <em>em</em> inside</strong>");
  });
});
