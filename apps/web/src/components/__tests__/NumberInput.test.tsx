import { NumberInput, SCRUB_BAND, mixedEdit, parseNumberInput, scrubSpeed, setBigNudge, useCommitField } from "@vangogh/ui";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { describe, expect, it, vi } from "vitest";

describe("parseNumberInput", () => {
  it("parses plain numbers, math and relative edits", () => {
    expect(parseNumberInput("42", 10)).toBe(42);
    expect(parseNumberInput("100/4", 10)).toBe(25);
    expect(parseNumberInput("(8+4)*2", 0)).toBe(24);
    expect(parseNumberInput("+10", 5)).toBe(15);
    expect(parseNumberInput("*2", 7)).toBe(14);
    expect(parseNumberInput("/2", 7)).toBe(3.5);
    expect(parseNumberInput("-4", 10)).toBe(-4);
    expect(parseNumberInput("12px", 0)).toBe(12);
    expect(parseNumberInput("1,5", 0)).toBe(1.5);
  });
  it("rejects junk and never evaluates code", () => {
    expect(parseNumberInput("", 1)).toBeNull();
    expect(parseNumberInput("abc", 1)).toBeNull();
    expect(parseNumberInput("alert(1)", 1)).toBeNull();
    expect(parseNumberInput("2**3", 1)).toBeNull();
    expect(parseNumberInput("1/0", 1)).toBeNull();
  });
});

function Harness({ onChange, initial = 10 }: { onChange: (v: number) => void; initial?: number }) {
  const [v, setV] = useState(initial);
  return (
    <NumberInput
      ariaLabel="Width"
      label="W"
      value={v}
      min={0}
      max={100}
      onChange={(n) => {
        setV(n);
        onChange(n);
      }}
    />
  );
}

/** A plain text field on the shared primitive (hex fields, Settings name, export suffix). */
function TextHarness({ onCommit }: { onCommit: (v: string) => void }) {
  const [value, setValue] = useState("FF0000");
  const [draft, setDraft] = useState(value);
  const field = useCommitField({
    commit: () => {
      setValue(draft);
      onCommit(draft);
    },
    cancel: () => setDraft(value),
  });
  return <input aria-label="Hex" value={draft} onChange={(e) => setDraft(e.target.value)} {...field} />;
}

describe("useCommitField (H1 U1)", () => {
  it("commits on blur and Enter, and Escape cancels without committing", () => {
    const spy = vi.fn();
    const outer = vi.fn();
    render(
      <div onKeyDown={outer}>
        <TextHarness onCommit={spy} />
      </div>,
    );
    const input = screen.getByLabelText("Hex") as HTMLInputElement;
    act(() => input.focus());
    fireEvent.change(input, { target: { value: "00FF00" } });
    fireEvent.keyDown(input, { key: "Escape" });
    expect(spy).not.toHaveBeenCalled();
    expect(input.value).toBe("FF0000");
    expect(document.activeElement).not.toBe(input);
    expect(outer).not.toHaveBeenCalled(); // Esc belongs to the field (no deselect behind it)
    act(() => input.focus());
    fireEvent.change(input, { target: { value: "0000FF" } });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(spy).toHaveBeenCalledWith("0000FF");
  });
});

describe("<NumberInput> scrub pointer lock", () => {
  it("lets go of a lock that arrives after the scrub ended (else Esc only releases it)", async () => {
    render(<Harness onChange={() => {}} />);
    const label = document.querySelector(".bui-num__label") as HTMLElement;
    let grant: () => void = () => {};
    label.requestPointerLock = vi.fn(() => new Promise<void>((r) => (grant = r))) as unknown as typeof label.requestPointerLock;
    let locked: Element | null = null;
    Object.defineProperty(document, "pointerLockElement", { configurable: true, get: () => locked });
    const exit = vi.fn(() => (locked = null));
    document.exitPointerLock = exit;
    fireEvent.pointerDown(label, { button: 0, clientX: 100, clientY: 10, pointerId: 1 });
    fireEvent.pointerMove(label, { clientX: 112, clientY: 10, pointerId: 1 });
    expect(label.requestPointerLock).toHaveBeenCalled();
    fireEvent.pointerUp(label, { pointerId: 1 }); // released before the browser granted the lock
    expect(exit).not.toHaveBeenCalled();
    // The lock lands now: it's let go at once.
    locked = label;
    await act(async () => {
      document.dispatchEvent(new Event("pointerlockchange"));
      grant();
    });
    expect(exit).toHaveBeenCalled();
    expect(locked).toBeNull();
  });
});

describe("<NumberInput>", () => {
  it("commits on Enter and clamps to min/max", () => {
    const spy = vi.fn();
    render(<Harness onChange={spy} />);
    const input = screen.getByLabelText("Width") as HTMLInputElement;
    fireEvent.focus(input);
    fireEvent.change(input, { target: { value: "500" } });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(spy).toHaveBeenLastCalledWith(100);
    expect(input.value).toBe("100");
  });

  it("steps with arrow keys (×10 with Shift)", () => {
    const spy = vi.fn();
    render(<Harness onChange={spy} />);
    const input = screen.getByLabelText("Width");
    fireEvent.keyDown(input, { key: "ArrowUp" });
    expect(spy).toHaveBeenLastCalledWith(11);
    fireEvent.keyDown(input, { key: "ArrowDown", shiftKey: true });
    expect(spy).toHaveBeenLastCalledWith(1);
  });

  it("reverts invalid input on blur", () => {
    const spy = vi.fn();
    render(<Harness onChange={spy} />);
    const input = screen.getByLabelText("Width") as HTMLInputElement;
    act(() => input.focus());
    fireEvent.change(input, { target: { value: "nonsense" } });
    act(() => input.blur());
    expect(input.value).toBe("10");
    expect(spy).not.toHaveBeenCalled();
  });

  it("Escape cancels typing, with real focus: the blur it causes commits nothing (H1 U1)", () => {
    const spy = vi.fn();
    render(<Harness onChange={spy} />);
    const input = screen.getByLabelText("Width") as HTMLInputElement;
    act(() => input.focus());
    expect(document.activeElement).toBe(input);
    fireEvent.change(input, { target: { value: "55" } });
    fireEvent.keyDown(input, { key: "Escape" });
    expect(document.activeElement).not.toBe(input);
    expect(input.value).toBe("10");
    expect(spy).not.toHaveBeenCalled();
    // The next edit still commits on blur.
    act(() => input.focus());
    fireEvent.change(input, { target: { value: "42" } });
    act(() => input.blur());
    expect(spy).toHaveBeenCalledTimes(1);
    expect(spy).toHaveBeenLastCalledWith(42);
  });

  it("scrubbing without onPreview shows the value live and commits once on release (H1 U5)", () => {
    const spy = vi.fn();
    render(<Harness onChange={spy} />);
    const label = screen.getByTestId("num-label");
    const input = screen.getByLabelText("Width") as HTMLInputElement;
    act(() => {
      fireEvent.pointerDown(label, { button: 0, clientX: 100, pointerId: 1 });
      for (let x = 101; x <= 120; x++) fireEvent.pointerMove(label, { clientX: x, pointerId: 1 });
    });
    expect(input.value).toBe("30");
    expect(spy).not.toHaveBeenCalled();
    act(() => {
      fireEvent.pointerUp(label, { clientX: 120, pointerId: 1 });
    });
    expect(spy).toHaveBeenCalledTimes(1);
    expect(spy).toHaveBeenLastCalledWith(30);
  });

  it("with onPreview, scrubbing previews every move and commits once on release", () => {
    const change = vi.fn();
    const preview = vi.fn();
    render(<NumberInput ariaLabel="Width" label="W" value={10} onChange={change} onPreview={preview} />);
    const label = screen.getByTestId("num-label");
    act(() => {
      fireEvent.pointerDown(label, { button: 0, clientX: 100, pointerId: 1 });
      fireEvent.pointerMove(label, { clientX: 105, pointerId: 1 });
      fireEvent.pointerMove(label, { clientX: 112, pointerId: 1 });
      fireEvent.pointerMove(label, { clientX: 112, pointerId: 1 });
    });
    expect(preview.mock.calls).toEqual([[15], [22]]);
    expect(change).not.toHaveBeenCalled();
    act(() => {
      fireEvent.pointerUp(label, { clientX: 112, pointerId: 1 });
    });
    expect(preview).toHaveBeenLastCalledWith(null);
    expect(change).toHaveBeenCalledTimes(1);
    expect(change).toHaveBeenCalledWith(22);
  });

  it("a scrub that returns to the start value commits nothing", () => {
    const change = vi.fn();
    render(<NumberInput ariaLabel="Width" label="W" value={10} onChange={change} onPreview={() => {}} />);
    const label = screen.getByTestId("num-label");
    act(() => {
      fireEvent.pointerDown(label, { button: 0, clientX: 100, pointerId: 1 });
      fireEvent.pointerMove(label, { clientX: 110, pointerId: 1 });
      fireEvent.pointerMove(label, { clientX: 100, pointerId: 1 });
      fireEvent.pointerUp(label, { clientX: 100, pointerId: 1 });
    });
    expect(change).not.toHaveBeenCalled();
  });
});

describe("scrub model (UF2.26 P25: Figma's speed by vertical travel)", () => {
  it("speeds up going up and slows down going down: 2×, 1×, ½, ¼", () => {
    expect(scrubSpeed(-SCRUB_BAND - 1)).toBe(2);
    expect(scrubSpeed(0)).toBe(1);
    expect(scrubSpeed(SCRUB_BAND - 1)).toBe(1);
    expect(scrubSpeed(SCRUB_BAND)).toBe(0.5);
    expect(scrubSpeed(3 * SCRUB_BAND)).toBe(0.25);
  });

  it("a scrub below the field moves the value by a quarter; above it, by double", () => {
    const change = vi.fn();
    render(<NumberInput ariaLabel="Width" label="W" value={10} onChange={change} />);
    const label = screen.getByTestId("num-label");
    act(() => {
      fireEvent.pointerDown(label, { button: 0, clientX: 100, clientY: 100, pointerId: 1 });
      fireEvent.pointerMove(label, { clientX: 100, clientY: 100 + 2 * SCRUB_BAND, pointerId: 1 });
      fireEvent.pointerMove(label, { clientX: 140, clientY: 100 + 2 * SCRUB_BAND, pointerId: 1 });
      fireEvent.pointerUp(label, { pointerId: 1 });
    });
    expect(change).toHaveBeenLastCalledWith(20);
    act(() => {
      fireEvent.pointerDown(label, { button: 0, clientX: 100, clientY: 100, pointerId: 1 });
      fireEvent.pointerMove(label, { clientX: 100, clientY: 100 - SCRUB_BAND, pointerId: 1 });
      fireEvent.pointerMove(label, { clientX: 110, clientY: 100 - SCRUB_BAND, pointerId: 1 });
      fireEvent.pointerUp(label, { pointerId: 1 });
    });
    expect(change).toHaveBeenLastCalledWith(30);
  });

  it("⌥-drag on the field scrubs it without focusing it", () => {
    const change = vi.fn();
    render(<NumberInput ariaLabel="Width" label="W" value={10} onChange={change} />);
    const input = screen.getByLabelText("Width") as HTMLInputElement;
    act(() => {
      fireEvent.pointerMove(input, { altKey: true, clientX: 100, pointerId: 1 });
    });
    expect(input.dataset.altScrub).toBe("true");
    act(() => {
      fireEvent.pointerDown(input, { button: 0, altKey: true, clientX: 100, pointerId: 1 });
      fireEvent.pointerMove(input, { altKey: true, clientX: 115, pointerId: 1 });
      fireEvent.pointerUp(input, { altKey: true, pointerId: 1 });
    });
    // ⌥ here means "scrub", not the label's fine ×0.1.
    expect(change).toHaveBeenLastCalledWith(25);
    expect(document.activeElement).not.toBe(input);
  });
});

describe("mixedEdit (Figma's Mixed+100, UF2.7)", () => {
  it("maps each layer's own value for relative input", () => {
    expect(mixedEdit("+100")!(100)).toBe(200);
    expect(mixedEdit("Mixed+100")!(300)).toBe(400);
    expect(mixedEdit("mixed - 4")!(10)).toBe(6);
    expect(mixedEdit("*2")!(7)).toBe(14);
    expect(mixedEdit("Mixed/2")!(9)).toBe(4.5);
    expect(mixedEdit("+ (2*3)")!(1)).toBe(7);
  });

  it("is null for absolute input, which sets every layer", () => {
    expect(mixedEdit("50")).toBeNull();
    expect(mixedEdit("-4")).toBeNull(); // a negative number, not "minus 4"
    expect(mixedEdit("Mixed")).toBeNull();
    expect(mixedEdit("+abc")).toBeNull();
    expect(mixedEdit("+")).toBeNull();
  });
});

describe("NumberInput on Mixed values with per-layer edits (UF2.7)", () => {
  it("↑/↓ and a scrub change each layer from its own value; a plain number sets them all", () => {
    const change = vi.fn();
    const each = vi.fn();
    const previewEach = vi.fn();
    render(<NumberInput ariaLabel="X" label="X" value="mixed" min={0} onChange={change} onChangeEach={each} onPreviewEach={previewEach} />);
    const input = screen.getByRole("textbox", { name: "X" });
    fireEvent.keyDown(input, { key: "ArrowUp" });
    fireEvent.keyDown(input, { key: "ArrowDown", shiftKey: true });
    expect(each.mock.calls.map(([f]) => [f(100), f(300)])).toEqual([[101, 301], [90, 290]]);
    expect(each.mock.calls[1]![0](3)).toBe(0); // clamped like the field
    const label = screen.getByTestId("num-label");
    act(() => {
      fireEvent.pointerDown(label, { button: 0, clientX: 100, pointerId: 1 });
      fireEvent.pointerMove(label, { clientX: 112, pointerId: 1 });
    });
    expect(previewEach.mock.calls.at(-1)![0](50)).toBe(62);
    act(() => {
      fireEvent.pointerUp(label, { clientX: 112, pointerId: 1 });
    });
    expect(previewEach).toHaveBeenLastCalledWith(null);
    expect(each.mock.calls.at(-1)![0](50)).toBe(62);
    fireEvent.change(input, { target: { value: "50" } });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(change).toHaveBeenCalledWith(50);
    expect(each).toHaveBeenCalledTimes(3);
  });
});

describe("NumberInput with units (UF2.8: Figma's px / % line height and letter spacing)", () => {
  const UNITS = [
    { id: "px", suffix: "" },
    { id: "%", suffix: "%" },
  ];
  function UnitHarness({ onChange, initial }: { onChange: (v: number, u?: string) => void; initial: [number, string] }) {
    const [[v, u], set] = useState(initial);
    return (
      <NumberInput
        ariaLabel="Line height"
        label="LH"
        min={0}
        zeroLabel="Auto"
        units={UNITS}
        unit={u}
        value={v}
        onChange={(n, unit) => {
          onChange(n, unit);
          set([n, unit ?? "px"]);
        }}
      />
    );
  }
  const type = (input: HTMLElement, value: string) => {
    fireEvent.change(input, { target: { value } });
    fireEvent.keyDown(input, { key: "Enter" });
  };

  it("shows the unit, switches on a typed unit and keeps it for bare numbers, arrows and Auto", () => {
    const change = vi.fn();
    render(<UnitHarness onChange={change} initial={[0, "px"]} />);
    const input = screen.getByRole("textbox", { name: "Line height" }) as HTMLInputElement;
    expect(input.placeholder).toBe("Auto");
    type(input, "150%");
    expect(change).toHaveBeenLastCalledWith(150, "%");
    expect(input.value).toBe("150%");
    // A bare number stays in the current unit (never silently px).
    type(input, "120");
    expect(change).toHaveBeenLastCalledWith(120, "%");
    fireEvent.keyDown(input, { key: "ArrowUp" });
    expect(change).toHaveBeenLastCalledWith(121, "%");
    expect(input.value).toBe("121%");
    // Relative edits are in the current unit; a typed unit switches without the relative meaning.
    type(input, "+9");
    expect(change).toHaveBeenLastCalledWith(130, "%");
    type(input, "24px");
    expect(change).toHaveBeenLastCalledWith(24, "px");
    expect(input.value).toBe("24");
    type(input, "auto");
    expect(change).toHaveBeenLastCalledWith(0, "px");
    // An unknown unit is just ignored (the number in the current unit).
    type(input, "18em");
    expect(change).toHaveBeenLastCalledWith(18, "px");
  });

  it("fields without units keep their one-argument onChange", () => {
    const change = vi.fn();
    render(<NumberInput ariaLabel="W" label="W" value={10} onChange={change} />);
    type(screen.getByRole("textbox", { name: "W" }), "12%");
    expect(change.mock.calls).toEqual([[12]]);
  });
});

describe("big nudge (UF1.15: Settings → Keyboard)", () => {
  it("⇧↑ adds the big nudge in px-step fields and 10 steps in others", () => {
    setBigNudge(8);
    try {
      const px = vi.fn();
      const fine = vi.fn();
      render(<NumberInput ariaLabel="X" label="X" value={10} onChange={px} />);
      render(<NumberInput ariaLabel="Spacing" label="S" step={0.1} value={1} onChange={fine} />);
      fireEvent.keyDown(screen.getByRole("textbox", { name: "X" }), { key: "ArrowUp", shiftKey: true });
      fireEvent.keyDown(screen.getByRole("textbox", { name: "Spacing" }), { key: "ArrowUp", shiftKey: true });
      expect([px.mock.calls[0]![0], fine.mock.calls[0]![0]]).toEqual([18, 2]);
    } finally {
      setBigNudge(10);
    }
  });
});

describe("NumberInput bound to a variable", () => {
  it("shows the variable as a chip; Detach and ⌫ in the empty field detach it", async () => {
    const onDetach = vi.fn();
    const onChange = vi.fn();
    render(<NumberInput ariaLabel="Radius" label="R" value={12} token="radius/card" tokenTitle="radius/card" onDetach={onDetach} onApplyVariable={vi.fn()} onChange={onChange} />);
    expect(screen.getByRole("button", { name: "Radius: radius/card" })).toBeTruthy();
    expect(screen.queryByRole("textbox", { name: "Radius" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Detach variable from radius" }));
    expect(onDetach).toHaveBeenCalledTimes(1);
    // Clicking the chip edits: an empty Enter keeps the binding, ⌫ detaches, a number replaces it.
    fireEvent.click(screen.getByRole("button", { name: "Radius: radius/card" }));
    await act(() => new Promise((r) => requestAnimationFrame(() => r(null))));
    const input = screen.getByRole("textbox", { name: "Radius" }) as HTMLInputElement;
    fireEvent.focus(input);
    expect(input.value).toBe("");
    expect(input.placeholder).toBe("radius/card");
    fireEvent.keyDown(input, { key: "Enter" });
    expect(onChange).not.toHaveBeenCalled();
    fireEvent.keyDown(input, { key: "Backspace" });
    expect(onDetach).toHaveBeenCalledTimes(2);
  });

  it("opens the variable picker on = and from the hexagon", () => {
    const onApply = vi.fn();
    render(<NumberInput ariaLabel="Gap" label="G" value={8} onApplyVariable={onApply} onChange={vi.fn()} />);
    const input = screen.getByRole("textbox", { name: "Gap" }) as HTMLInputElement;
    fireEvent.focus(input);
    input.setSelectionRange(0, input.value.length);
    fireEvent.keyDown(input, { key: "=" });
    expect(onApply).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole("button", { name: "Apply variable to gap" }));
    expect(onApply).toHaveBeenCalledTimes(2);
  });

  it("a typed number replaces the binding (the app's command unbinds)", () => {
    const onChange = vi.fn();
    render(<NumberInput ariaLabel="Radius" label="R" value={12} token="card" onDetach={vi.fn()} onChange={onChange} />);
    fireEvent.click(screen.getByRole("button", { name: "Radius: card" }));
    const input = screen.getByRole("textbox", { name: "Radius" });
    fireEvent.focus(input);
    fireEvent.change(input, { target: { value: "20" } });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(onChange).toHaveBeenCalledWith(20);
  });
});
