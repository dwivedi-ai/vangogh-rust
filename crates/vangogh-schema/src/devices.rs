use crate::node::{Device, ScreenMeta};
use schemars::JsonSchema;
use serde::Serialize;
use ts_rs::TS;

/// A screen size preset, chosen from the screen header's device dropdown.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DevicePreset {
    pub id: &'static str,
    pub device: Device,
    pub name: &'static str,
    pub w: f64,
    pub h: f64,
}

/// Built-in presets. The first preset of each device is its default.
pub const DEVICE_PRESETS: &[DevicePreset] = &[
    DevicePreset { id: "desktop", device: Device::Desktop, name: "Desktop", w: 1440.0, h: 1024.0 },
    DevicePreset { id: "desktop-1280", device: Device::Desktop, name: "Desktop 1280", w: 1280.0, h: 832.0 },
    DevicePreset { id: "desktop-1920", device: Device::Desktop, name: "Desktop HD", w: 1920.0, h: 1080.0 },
    DevicePreset { id: "ipad-pro-11", device: Device::Tablet, name: "iPad Pro 11\"", w: 834.0, h: 1194.0 },
    DevicePreset { id: "tablet-768", device: Device::Tablet, name: "Tablet 768", w: 768.0, h: 1024.0 },
    DevicePreset { id: "ipad-pro-13", device: Device::Tablet, name: "iPad Pro 13\"", w: 1024.0, h: 1366.0 },
    DevicePreset { id: "android-tablet", device: Device::Tablet, name: "Android Tablet", w: 800.0, h: 1280.0 },
    DevicePreset { id: "iphone-16", device: Device::Phone, name: "iPhone 16", w: 393.0, h: 852.0 },
    DevicePreset { id: "iphone-14", device: Device::Phone, name: "iPhone 14", w: 390.0, h: 844.0 },
    DevicePreset { id: "iphone-13-mini", device: Device::Phone, name: "iPhone 13 mini", w: 375.0, h: 812.0 },
    DevicePreset { id: "android-compact", device: Device::Phone, name: "Android Compact", w: 360.0, h: 800.0 },
];

pub fn preset_by_id(id: &str) -> Option<&'static DevicePreset> {
    DEVICE_PRESETS.iter().find(|p| p.id == id)
}

/// The preset of `device` that is exactly `width` wide (rounded), if any: what a screen made at a
/// known width (a Lens capture at 768 or 390) is, so it shows as Tablet or Phone, not Custom.
pub fn preset_for_width(device: Device, width: f64) -> Option<&'static DevicePreset> {
    DEVICE_PRESETS.iter().find(|p| p.device == device && p.w.round() == width.round())
}

/// Default preset for a device; `None` for [`Device::Custom`].
pub fn default_preset(device: Device) -> Option<&'static DevicePreset> {
    DEVICE_PRESETS.iter().find(|p| p.device == device)
}

/// A screen's device as people see it, the one rule for the screen header, the Screens page,
/// Home's recent screens and lint: the stored device until the screen's width no longer matches
/// its preset (or, without one, the device's default preset), then `Custom`. The web's
/// `displayDevice` (`apps/web/src/editor/inspector/devices.ts`) runs the same cases
/// (`tests/fixtures/display-device.json`).
pub fn display_device(screen: Option<&ScreenMeta>, width: f64) -> Device {
    let Some(s) = screen.filter(|s| s.device != Device::Custom) else { return Device::Custom };
    let preset = s.preset_id.as_deref().and_then(preset_by_id).or_else(|| default_preset(s.device));
    match preset {
        Some(p) if p.w.round() == width.round() => s.device,
        _ => Device::Custom,
    }
}
