import { describe, expect, it } from "vitest";
import { detailsLabel, operationDetail, operationLabel, runPresentation } from "./runView";

describe("runPresentation", () => {
  it("leads an applied or staged run with its recorded result and keeps the narration aside", () => {
    expect(runPresentation("applied", "I'll check the layers first.", "Made Pay 52 px tall.", null))
      .toEqual({ answer: "Made Pay 52 px tall.", narration: "I'll check the layers first." });
    expect(runPresentation("awaitingReview", "Same", "Same", null)).toEqual({ answer: "Same", narration: null });
    expect(runPresentation("applied", "Only text", null, null)).toEqual({ answer: "Only text", narration: null });
  });

  it("answers a question with its text and shows the latest text while running", () => {
    expect(runPresentation("completed", "Pay is 44 px tall.", "Answered", null).answer).toBe("Pay is 44 px tall.");
    expect(runPresentation("running", "Reading the layers", null, null).answer).toBe("Reading the layers");
    expect(runPresentation("running", "", null, null).answer).toBeNull();
  });

  it("leads a failure with its error", () => {
    expect(runPresentation("failed", "Started", null, "The connection closed.")).toEqual({ answer: "The connection closed.", narration: "Started" });
    expect(runPresentation("failed", "", null, null).answer).toBe("The run failed.");
  });
});

describe("detailsLabel", () => {
  it("joins steps, time and usage, and names a run without steps Details", () => {
    expect(detailsLabel(3, "3s", { usage: { inputTokens: 5000, outputTokens: 200 } } as never)).toBe("3 steps · 3s · 5.2k tokens");
    expect(detailsLabel(0, null, { usage: null } as never)).toBe("Details");
  });
});

describe("operationLabel (A-09b)", () => {
  it("names vanGogh's tools and registry commands in words, keeping unknown names truthfully", () => {
    expect(operationLabel("get_outline")).toBe("Read the layers");
    expect(operationLabel("run_lint")).toBe("Run the design check");
    expect(operationLabel("node_setFill")).toBe("Set fill");
    expect(operationLabel("text_create")).toBe("Create text");
    expect(operationLabel("node_delete")).toBe("Delete layer");
    expect(operationLabel("finish", true)).toBe("Submit for review");
    expect(operationLabel("finish")).toBe("Finish");
    expect(operationLabel("markup_apply")).toBe("Apply markup");
    expect(operationLabel("unknown_draw")).toBe("unknown_draw");
  });

  it("keeps a failure's diagnostic without its protocol prefix", () => {
    expect(operationDetail("error: Pay is locked")).toBe("Pay is locked");
    expect(operationDetail("finish refused: Increase contrast")).toBe("Increase contrast");
    expect(operationDetail("ok: ")).toBeNull();
  });
});
