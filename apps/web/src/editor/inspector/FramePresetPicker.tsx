import { ScrollArea, Section } from "@vangogh/ui";
import { run, runAsOneStep } from "../doc/actions";
import { DEVICE_PRESETS } from "./devices";
import { docSnapshot, useDoc } from "../doc/useFileSync";
import { FRAME_PRESETS, neighbourFrameCommand, presetFrameCommand, type FramePreset } from "./framePresets";
import { useEditor } from "../store";
import { revealSelection } from "../canvas/viewport";

/*
 * The right sidebar while the Frame tool is active (Figma): frame presets by category. A device
 * preset adds a screen of that device (with its header); the others add a plain top-level frame of
 * that size. The new frame goes to the right of the page's content, selected and scrolled into
 * view, and the tool returns to Move. With frames selected, a preset resizes them instead (Figma):
 * a screen and a device preset switch the screen's device (it reflows), anything else is resized.
 */

/** The selected frames a preset would resize (none: it adds a frame). */
function selectedFrames(): string[] {
  const doc = docSnapshot().doc;
  return doc ? useEditor.getState().selection.filter((id) => doc.get(id)?.kind === "frame") : [];
}

async function applyPreset(preset: FramePreset): Promise<void> {
  const doc = docSnapshot().doc;
  const frames = selectedFrames();
  if (!doc || !frames.length) return addPresetFrame(preset);
  const device = preset.presetId ? DEVICE_PRESETS.find((d) => d.id === preset.presetId) : undefined;
  await runAsOneStep(
    frames.map((id) =>
      device && doc.get(id)!.screen
        ? { command: "screen.setDevice", args: { id, device: device.device, presetId: device.id } }
        : { command: "node.resize", args: { ids: [id], w: preset.w, h: preset.h } },
    ),
  );
}

async function addPresetFrame(preset: FramePreset): Promise<void> {
  const s = useEditor.getState();
  const page = s.pageId;
  if (!page || !docSnapshot().doc) return;
  s.setTool("move");
  s.setLastFrameSize({ w: preset.w, h: preset.h });
  if (await run(presetFrameCommand(page, preset), { select: true })) requestAnimationFrame(() => revealSelection());
}

/**
 * The "+" beside a top-level frame: a new empty frame of the same size (and device) next to it,
 * selected. One made from a preset continues its numbering ("iPhone 16 - 2" after "- 1").
 */
export async function addNeighbourFrame(id: string): Promise<void> {
  const n = docSnapshot().doc?.get(id);
  if (n && await run(neighbourFrameCommand(n), { select: true })) requestAnimationFrame(() => revealSelection());
}

export function FramePresets() {
  // Re-render when the selection or the document changes (the hint says what a click does).
  const selection = useEditor((s) => s.selection);
  useDoc((s) => s.version);
  const resizing = selection.length > 0 && selectedFrames().length > 0;
  return (
    <aside className="right-panel" aria-label="Frame presets">
      <ScrollArea className="right-panel__scroll">
        <div className="frame-presets">
          <p className="frame-presets__hint">
            {resizing ? "Pick a size to resize the selected frame, or draw a new one on the canvas." : "Click or drag on the canvas to draw a frame, or pick a size."}
          </p>
          {FRAME_PRESETS.map((cat) => (
            <Section key={cat.id} title={cat.label} collapsible defaultCollapsed>
              <ul className="frame-presets__list" aria-label={`${cat.label} presets`}>
                {cat.presets.map((p) => (
                  <li key={p.presetId ?? p.name}>
                    <button type="button" className="frame-presets__item" onClick={() => void applyPreset(p)}>
                      <span className="u-truncate">{p.name}</span>
                      <span className="frame-presets__size u-num">
                        {Math.round(p.w)} × {Math.round(p.h)}
                      </span>
                    </button>
                  </li>
                ))}
              </ul>
            </Section>
          ))}
        </div>
      </ScrollArea>
    </aside>
  );
}
