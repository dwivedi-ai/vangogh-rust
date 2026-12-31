import type { Device, DevicePreset, Node } from "@vangogh/engine";
import constants from "../../../../../packages/engine/contracts/constants.json";

export type DeviceType = Device;
export type ScreenDeviceType = Exclude<Device, "custom">;

/**
 * `vangogh_schema::DEVICE_PRESETS`, generated (`pnpm gen:contracts` → contracts/constants.json):
 * `screen.setDevice` and `frame.create` take these ids. The first preset per device is its default.
 */
export const DEVICE_PRESETS = constants.devicePresets as readonly DevicePreset[];

export const SCREEN_DEVICES: readonly ScreenDeviceType[] = ["desktop", "tablet", "phone"];

export const DEVICE_LABEL: Record<DeviceType, string> = { desktop: "Desktop", tablet: "Tablet", phone: "Phone", custom: "Custom" };

export const defaultPreset = (d: ScreenDeviceType): DevicePreset => DEVICE_PRESETS.find((p) => p.device === d)!;
const presetById = (id: string | undefined): DevicePreset | undefined => DEVICE_PRESETS.find((p) => p.id === id);

/**
 * A screen's device as the header shows it: "custom" once its size no longer matches the preset.
 * `vangogh_schema::display_device`'s rule; both run crates/vangogh-schema/tests/fixtures/display-device.json.
 */
export function displayDevice(n: Pick<Node, "screen" | "size">): DeviceType {
  const s = n.screen;
  if (!s || s.device === "custom") return "custom";
  const preset = presetById(s.presetId) ?? defaultPreset(s.device);
  return Math.round(preset.w) === Math.round(n.size.w) ? s.device : "custom";
}
