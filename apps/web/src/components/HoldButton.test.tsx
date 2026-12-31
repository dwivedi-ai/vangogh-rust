import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { HOLD_MS, HoldButton, holdFill, READ_MS } from "./HoldButton";

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

function setup() {
  const onConfirm = vi.fn();
  const onEarlyRelease = vi.fn();
  render(
    <HoldButton label="Hold to accept: Deletes 12 layers" onConfirm={onConfirm} onEarlyRelease={onEarlyRelease}>
      Hold to accept
    </HoldButton>,
  );
  const button = screen.getByRole("button", { name: "Hold to accept" });
  return { button, onConfirm, onEarlyRelease };
}

const arm = () => act(() => vi.advanceTimersByTime(READ_MS));

describe("HoldButton (Decision Kit: destructive = hold to confirm)", () => {
  it("confirms only after a full hold, from the keyboard too", () => {
    const { button, onConfirm } = setup();
    arm();
    fireEvent.keyDown(button, { key: " " });
    expect(screen.getByText("Keep holding…")).toBeTruthy();
    act(() => vi.advanceTimersByTime(HOLD_MS - 1));
    expect(onConfirm).not.toHaveBeenCalled();
    act(() => vi.advanceTimersByTime(1));
    expect(onConfirm).toHaveBeenCalledOnce();
    expect(button.dataset.state).toBe("done");
  });

  it("can retry a hold when the live review refused the first decision", () => {
    const { button, onConfirm } = setup();
    onConfirm.mockReturnValueOnce(false).mockReturnValueOnce(true);
    arm();
    for (const state of ["armed", "done"]) {
      fireEvent.keyDown(button, { key: "Enter" });
      act(() => vi.advanceTimersByTime(HOLD_MS));
      fireEvent.keyUp(button, { key: "Enter" });
      expect(button.dataset.state).toBe(state);
    }
    expect(onConfirm).toHaveBeenCalledTimes(2);
  });

  it("cancels a hold when the proposal changes or verification disables it", () => {
    const confirm = vi.fn();
    const view = (label: string, disabled = false) =>
      <HoldButton label={label} disabled={disabled} onConfirm={confirm}>{label}</HoldButton>;
    const { rerender } = render(view("Delete two"));
    const button = screen.getByRole("button");
    arm();
    fireEvent.keyDown(button, { key: "Enter" });
    rerender(view("Delete three"));
    act(() => vi.advanceTimersByTime(HOLD_MS));
    fireEvent.keyDown(button, { key: "Enter" });
    rerender(view("Delete three", true));
    act(() => vi.advanceTimersByTime(HOLD_MS));
    expect(confirm).not.toHaveBeenCalled();
  });

  it("releasing early does nothing, and says so", () => {
    const { button, onConfirm, onEarlyRelease } = setup();
    arm();
    fireEvent.pointerDown(button, { button: 0, pointerId: 1 });
    act(() => vi.advanceTimersByTime(600));
    fireEvent.pointerUp(button, { pointerId: 1 });
    act(() => vi.advanceTimersByTime(HOLD_MS));
    expect(onConfirm).not.toHaveBeenCalled();
    expect(onEarlyRelease).toHaveBeenCalledWith("early");
    expect(button.dataset.state).toBe("armed");
  });

  it("a plain click is never a confirmation", () => {
    const { button, onConfirm, onEarlyRelease } = setup();
    arm();
    fireEvent.click(button); // assistive tech's default action: no press first
    act(() => vi.advanceTimersByTime(HOLD_MS * 2));
    expect(onConfirm).not.toHaveBeenCalled();
    expect(onEarlyRelease).toHaveBeenCalledWith("click");
  });

  it("arms only after the change was on screen long enough to read", () => {
    const { button, onConfirm, onEarlyRelease } = setup();
    expect(button.dataset.state).toBe("reading");
    fireEvent.keyDown(button, { key: "Enter" });
    act(() => vi.advanceTimersByTime(HOLD_MS + READ_MS));
    expect(onConfirm).not.toHaveBeenCalled();
    expect(onEarlyRelease).toHaveBeenCalledWith("reading");
  });

  it("ignores a key still held from before (auto-repeat), and blur cancels", () => {
    const { button, onConfirm } = setup();
    arm();
    fireEvent.keyDown(button, { key: "Enter", repeat: true });
    act(() => vi.advanceTimersByTime(HOLD_MS));
    expect(onConfirm).not.toHaveBeenCalled();
    fireEvent.keyDown(button, { key: "Enter" });
    act(() => vi.advanceTimersByTime(HOLD_MS / 2));
    fireEvent.blur(button);
    act(() => vi.advanceTimersByTime(HOLD_MS));
    expect(onConfirm).not.toHaveBeenCalled();
  });

  it("fills slowly at first; reduced motion steps in quarters", () => {
    expect(holdFill(0.5, false)).toBeCloseTo(0.5 ** 1.7);
    expect(holdFill(0.5, false)).toBeLessThan(0.5);
    expect([0.1, 0.3, 0.6, 0.99, 1].map((p) => holdFill(p, true))).toEqual([0, 0.25, 0.5, 0.75, 1]);
  });
});
