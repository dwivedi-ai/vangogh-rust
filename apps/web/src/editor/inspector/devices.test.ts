import type { Device, ScreenMeta } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import fixtures from "../../../../../crates/vangogh-schema/tests/fixtures/display-device.json";
import { displayDevice } from "./devices";

type Case = { name: string; screen: ScreenMeta | null; width: number; device: Device };

// The same cases as `vangogh_schema::display_device` (crates/vangogh-schema/tests/integration/devices.rs; H1 D4).
describe("displayDevice", () => {
  for (const c of fixtures as Case[]) {
    it(c.name, () => {
      expect(displayDevice({ screen: c.screen ?? undefined, size: { w: c.width, h: 100 } })).toBe(c.device);
    });
  }
});
