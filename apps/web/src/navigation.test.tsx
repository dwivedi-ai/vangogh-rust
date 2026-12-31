import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { hrefFor, Link, matchPage, navigate, PageContext, useLocation } from "./navigation";

afterEach(() => history.replaceState(null, "", "/"));

it("keeps the mounted router connected to a reloaded navigation module", async () => {
  const fresh = await vi.importActual<typeof import("./navigation")>("./navigation.tsx?reload");
  expect(fresh.navigate).not.toBe(navigate);
  function Editor() {
    return <span>{fresh.useParams("fileId")} {new URL(useLocation()).hash}</span>;
  }
  render(<PageContext.Provider value={{ pathname: "/files/F", params: { fileId: "F" }, search: {} }}>
    <Editor />
  </PageContext.Provider>);
  act(() => fresh.navigate({ to: ".", hash: "review" }));
  expect(screen.getByText("F #review")).toBeTruthy();
});

it("keeps encoded IDs in one segment and rejects malformed or extra segments", () => {
  const fileId = "a b/100% #";
  const path = hrefFor({ to: "/files/$fileId/screens", params: { fileId } });
  expect(path).toBe("/files/a%20b%2F100%25%20%23/screens");
  expect(matchPage(path + "/")).toEqual({ route: "/files/$fileId/screens", params: { fileId } });
  for (const invalid of ["/files", "/files//screens", "/projects/bad%xy", "/settings/profile/extra"]) {
    expect(matchPage(invalid).route).toBeNull();
  }
  expect(() => hrefFor({ to: "/projects/$projectId", params: { projectId: ".." } })).toThrow();
});

it("consumes a review link once without losing the selection or creating another history entry", () => {
  navigate({ to: "/files/$fileId", params: { fileId: "payment" }, search: { version: "2", node: "12:4", session: "+1" } });
  const key = history.state.pageKey;
  const before = history.length;
  navigate({ to: ".", replace: true, search: current => ({ ...current, version: undefined }) });
  expect(Object.fromEntries(new URLSearchParams(location.search))).toEqual({ node: "12:4", session: "+1" });
  expect(history.state.pageKey).toBe(key);
  expect(history.length).toBe(before);
  expect(location.pathname).toBe("/files/payment");
});

it("keeps native links and follows browser back and forward", async () => {
  function Links() {
    const { pathname } = new URL(useLocation());
    return <PageContext.Provider value={{ pathname, params: {}, search: {} }}>
      <Link to="/">Home</Link>
      <Link to="/activity">Activity</Link>
      <Link to="/trash" onClick={event => event.preventDefault()}>Cancelled</Link>
    </PageContext.Provider>;
  }
  render(<Links />);
  const active = () => screen.getByRole("link", { current: "page" }).textContent;
  expect(active()).toBe("Home");
  fireEvent.click(screen.getByText("Cancelled"));
  expect(active()).toBe("Home");
  const link = screen.getByText("Activity");
  expect(link.getAttribute("href")).toBe("/activity");
  fireEvent.click(link);
  expect(active()).toBe("Activity");
  act(() => history.back());
  await waitFor(() => expect(active()).toBe("Home"));
  act(() => history.forward());
  await waitFor(() => expect(active()).toBe("Activity"));
});

it("preserves fragments during one-shot search updates and encodes project asset names", () => {
  const target = { to: "/projects/$projectId", params: { projectId: "cart" }, search: { asset: "mark #1.png" }, hash: "assets" } as const;
  expect(hrefFor(target)).toBe("/projects/cart?asset=mark+%231.png#assets");
  navigate(target);
  const key = history.state.pageKey;
  navigate({ to: ".", replace: true, search: () => ({}) });
  expect(location.hash).toBe("#assets");
  expect(history.state.pageKey).toBe(key);
  navigate({ to: ".", hash: "settings" });
  expect(history.state.pageKey).not.toBe(key);
  expect(location.hash).toBe("#settings");
  navigate({ to: ".", hash: "" });
  expect(location.hash).toBe("");
});

it("observes native hash changes without synthetic navigation", () => {
  function Hash() {
    return <span>{new URL(useLocation()).hash || "none"}</span>;
  }
  render(<Hash />);
  expect(screen.getByText("none")).toBeTruthy();
  act(() => {
    history.replaceState(null, "", "/projects/cart#assets");
    dispatchEvent(new HashChangeEvent("hashchange"));
  });
  expect(screen.getByText("#assets")).toBeTruthy();
});
