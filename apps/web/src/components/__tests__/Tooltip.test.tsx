import { Popover, PopoverContent, PopoverTrigger, Tooltip, TooltipProvider } from "@vangogh/ui";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";

const shown = () => document.querySelector(".bui-tooltip");

describe("Tooltip", () => {
  it("opens when focus moves to its control", async () => {
    render(<TooltipProvider><button>before</button><Tooltip content="Apply styles"><button>styles</button></Tooltip></TooltipProvider>);
    act(() => screen.getByText("before").focus());
    act(() => screen.getByText("styles").focus());
    await waitFor(() => expect(shown()).not.toBeNull());
  });

  it("opens for the first control a keyboard or screen reader reaches", async () => {
    render(<TooltipProvider><Tooltip content="Apply styles"><button>styles</button></Tooltip></TooltipProvider>);
    act(() => screen.getByText("styles").focus());
    await waitFor(() => expect(shown()).not.toBeNull());
  });

  it("stays closed when a closing picker hands focus back", async () => {
    render(
      <TooltipProvider>
        <Popover>
          <Tooltip content="Apply styles"><PopoverTrigger>styles</PopoverTrigger></Tooltip>
          <PopoverContent><button>card</button></PopoverContent>
        </Popover>
      </TooltipProvider>,
    );
    const trigger = screen.getByText("styles");
    fireEvent.click(trigger);
    const card = await screen.findByText("card");
    act(() => card.focus());
    fireEvent.keyDown(card, { key: "Escape" });
    await waitFor(() => expect(document.activeElement).toBe(trigger));
    expect(shown()).toBeNull(); // was: open over the field beside it, taking its clicks
  });
});
