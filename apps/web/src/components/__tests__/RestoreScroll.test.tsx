import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { expect, it } from "vitest";
import { RestoreScroll } from "../RestoreScroll";

const ui = (pageKey: string, long: boolean) => <main id="main">
  {long && <div>Full file list</div>}
  <RestoreScroll pageKey={pageKey} />
</main>;

function mount(key: string) {
  const view = render(ui(key, true));
  const main = screen.getByRole("main");
  let top = 0;
  // jsdom doesn't clamp to content height. Simulate the browser while the
  // file list is still waiting for data, then when it becomes scrollable.
  Object.defineProperty(main, "scrollTop", {
    set: (value: number) => { top = main.firstElementChild ? value : 0; },
    get: () => top,
  });
  main.scrollTop = 730;
  fireEvent.scroll(main);
  view.rerender(ui("other", false));
  expect(main.scrollTop).toBe(0);
  view.rerender(ui(key, false));
  return { main, view };
}

it("restores a visit after the delayed list becomes scrollable", async () => {
  const { main, view } = mount("list");
  view.rerender(ui("list", true));
  await waitFor(() => expect(main.scrollTop).toBe(730));
});

it("gives up deferred restoration on manual input", async () => {
  const { main, view } = mount("user");
  fireEvent.wheel(main);
  view.rerender(ui("user", true));
  await Promise.resolve();
  expect(main.scrollTop).toBe(0);
});
