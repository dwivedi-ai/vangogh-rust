import { Link, useNavigate, useParams } from "../navigation";
import { Button, IconButton, Input, Kbd, NumberInput, Select, Skeleton, formatShortcut, useCommitField } from "@vangogh/ui";
import { IconDesktop, IconDevices, IconFiles, IconFolder, IconFrame, IconHome, IconInstance, IconKeyboard, IconLayers, IconPalette, IconPhone, IconPlus, IconReset, IconSearch, IconServer, IconStar, IconTablet, IconText, IconTool, IconUser } from "@vangogh/ui/icons";
import { useEffect, useState, type ReactNode } from "react";
import { errorMessage, useFonts, useRescanFonts, useProfile, useUpdateProfile } from "../api/queries";
import { plural } from "../lib/text";
import { PersonalSettings } from "../components/PersonalDefaults";
import { AgentSettings } from "../components/AgentSettings";
import { useApp, type AiMode, type Theme, type Density } from "../state/app";
import { DEVICE_PRESETS } from "../editor/inspector/devices";
import { SHORTCUTS, type ShortcutInfo } from "../lib/shortcuts";
import { TOOLS } from "../toolbar/tools";
import { chordFromEvent, effectiveChord, normalizeChord, shortcutId, useKeymap } from "../lib/keymap";
import { ToolbarSettings } from "../components/ToolbarSettings";
import { WorkspaceSettings } from "../components/WorkspaceSettings";
import { SettingsGroup as Group, SettingsRow } from "../components/SettingsRow";
import { ChoiceSamples } from "../components/ChoiceSamples";
import { SectionMenu, type Section } from "../components/SectionMenu";

/* C-02 §4: each destination carries its neutral 16 px object glyph (I-01 user, palette, companion, tool,
   devices, keyboard, text, server). */
const SECTIONS: Section[] = [
  { id: "profile", label: "Profile", icon: <IconUser /> },
  { id: "appearance", label: "Appearance", icon: <IconPalette /> },
  { id: "ai", label: "AI", icon: <span className="pixel-companion" /> },
  { id: "toolbar", label: "Toolbar", icon: <IconTool /> },
  { id: "devices", label: "Devices", icon: <IconDevices /> },
  { id: "keyboard", label: "Keyboard", icon: <IconKeyboard /> },
  { id: "fonts", label: "Fonts", icon: <IconText /> },
  { id: "workspace", label: "Workspace & storage", icon: <IconServer /> },
];

function ModeSelect() {
  const mode = useApp((s) => s.aiMode);
  const setMode = useApp((s) => s.setAiMode);
  return (
    <Select<AiMode>
      ariaLabel="Default mode"
      value={mode ?? "suggest"}
      onChange={setMode}
      options={[
        { value: "suggest", label: "Suggest" },
        { value: "apply", label: "Apply" },
      ]}
    />
  );
}

/** The workspace stores the name used to sign new comments. */
function ProfileName() {
  const profile = useProfile();
  const update = useUpdateProfile();
  const [draft, setDraft] = useState("");
  useEffect(() => {
    if (profile.data) setDraft(profile.data.name);
  }, [profile.data]);
  const save = () => {
    const name = draft.trim();
    if (!name) setDraft(profile.data?.name ?? "");
    else if (name !== profile.data?.name) update.mutate(name);
  };
  const field = useCommitField({ commit: save, cancel: () => setDraft(profile.data?.name ?? "") });
  if (profile.isPending) return <Skeleton width="var(--ui-size-200)" height="var(--ui-size-28)" />;
  return (
    <Input
      aria-label="Your name"
      value={draft}
      maxLength={64}
      placeholder="Your name"
      wrapperClassName="set-input"
      onChange={(e) => setDraft(e.target.value)}
      {...field}
    />
  );
}

/** Settings → Keyboard: every shortcut, filterable; most can be changed (keyboard customization). */
function ShortcutList({ before }: { before?: ReactNode }) {
  const [q, setQ] = useState("");
  const custom = useKeymap((s) => s.custom);
  const resetAll = useKeymap((s) => s.resetAll);
  const [recording, setRecording] = useState<string | null>(null);
  const needle = q.trim().toLowerCase();
  const list = needle ? SHORTCUTS.filter((s) => `${s.label} ${s.group} ${s.keys} ${effectiveChord(s.keys)}`.toLowerCase().includes(needle)) : SHORTCUTS;
  const groups = Object.entries(
    list.reduce<Record<string, typeof SHORTCUTS>>((acc, s) => {
      (acc[s.group] ??= []).push(s);
      return acc;
    }, {}),
  );
  const changed = Object.keys(custom).length;
  return (
    <>
      <div className="set-keys-head">
        <Input type="search" icon={<IconSearch />} aria-label="Search shortcuts" placeholder="Search shortcuts" value={q} onChange={(e) => setQ(e.target.value)} wrapperClassName="set-search" />
        {changed ? (
          <Button size="sm" variant="ghost" onClick={resetAll}>
            Reset all ({changed})
          </Button>
        ) : null}
      </div>
      {needle ? null : before}
      {groups.length === 0 ? (
        <div className="set-empty">
          <p>No shortcuts match “{q.trim()}”.</p>
          <Button variant="secondary" onClick={() => setQ("")}>Clear search</Button>
        </div>
      ) : null}
      {groups.map(([group, items]) => (
        <Group key={group} title={group}>
          {items.map((s) => (
            <SettingsRow key={`${s.group}:${s.label}`} label={s.label}>
              <ShortcutField info={s} recording={recording === s.keys + s.label} onRecord={(on) => setRecording(on ? s.keys + s.label : null)} />
            </SettingsRow>
          ))}
        </Group>
      ))}
      <p className="set-note">Click a shortcut to change it, then press the new keys. Esc cancels. Shortcuts are saved in this browser.</p>
    </>
  );
}

/** The other shortcut (listed, or any tool's) already using `chord`, if any. */
function conflictWith(chord: string, self: ShortcutInfo): { label: string } | undefined {
  const n = normalizeChord(chord);
  const mine = normalizeChord(self.keys);
  const tools = Object.values(TOOLS).flatMap((t) => (t.shortcut ? [{ label: t.label, keys: t.shortcut }] : []));
  return [...SHORTCUTS, ...tools].find((o) => o !== self && !("fixed" in o && o.fixed) && normalizeChord(o.keys) !== mine && normalizeChord(effectiveChord(o.keys)) === n);
}

function ShortcutField({ info, recording, onRecord }: { info: ShortcutInfo; recording: boolean; onRecord: (on: boolean) => void }) {
  const custom = useKeymap((s) => s.custom[shortcutId(info)]);
  const assign = useKeymap((s) => s.assign);
  const reset = useKeymap((s) => s.reset);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    if (!recording) return;
    setProblem(null);
    const onKey = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.key === "Escape" && !e.metaKey && !e.ctrlKey && !e.altKey && !e.shiftKey) return onRecord(false);
      const chord = chordFromEvent(e);
      if (!chord) return; // modifiers alone: wait for the key
      const other = conflictWith(chord, info);
      if (other) {
        setProblem(`${formatShortcut(chord).join(" ")} is already “${other.label}”.`);
        return;
      }
      assign(info, chord);
      onRecord(false);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [recording]);

  if (info.fixed) return <Kbd shortcut={info.keys} boxed fixed />;
  return (
    <div className="set-key">
      {problem ? (
        <span className="set-key__problem" role="alert">
          {problem}
        </span>
      ) : null}
      <button type="button" className="set-key__btn" data-recording={recording || undefined} aria-label={`${info.label}: ${effectiveChord(info.keys)}${recording ? " (press the new keys)" : ""}`} onClick={() => onRecord(!recording)}>
        {recording ? <span className="set-key__rec">Press keys…</span> : <Kbd shortcut={info.keys} boxed />}
      </button>
      {custom && !recording ? (
        <IconButton label={`Reset to ${formatShortcut(info.keys).join(" ")}`} icon={<IconReset />} size="sm" onClick={() => reset(info)} />
      ) : null}
    </div>
  );
}

const isLinux = typeof navigator !== "undefined" && /Linux/.test(navigator.platform || navigator.userAgent) && !/Android/.test(navigator.userAgent);

/** Figma's Nudge amount: how far the arrow keys move layers, and with ⇧ (also ⇧↑/↓ in number fields). */
function NudgeSettings() {
  const nudge = useApp((s) => s.nudge);
  const setNudge = useApp((s) => s.setNudge);
  return (
    <div className="set-inline" role="group" aria-label="Nudge amount">
      <label className="set-inline__field">
        <span aria-hidden="true">Arrow keys</span>
        <NumberInput ariaLabel="Small nudge" label="px" min={0.01} max={1000} value={nudge.small} onChange={(v) => v > 0 && setNudge({ small: v })} />
      </label>
      <label className="set-inline__field">
        <span aria-hidden="true">Shift + arrows</span>
        <NumberInput ariaLabel="Big nudge" label="px" min={0.01} max={1000} value={nudge.big} onChange={(v) => v > 0 && setNudge({ big: v })} />
      </label>
    </div>
  );
}

/** A small Home in the theme it names: the sample keeps its own colours in any interface theme. */
function ThemeSample({ mode }: { mode: Theme }) {
  return (
    <span className="theme-sample" data-theme={mode}>
      <span className="theme-sample__rail">
        <IconHome />
        <IconFiles />
        <IconStar />
      </span>
      <span className="theme-sample__main">
        <span className="theme-sample__head">
          Home
          <span className="theme-sample__add"><IconPlus /></span>
        </span>
        <span className="theme-sample__row"><IconFolder />Checkout</span>
      </span>
    </span>
  );
}

/** Layer rows at a density, in the current theme: the same three rows in both, so density is judged directly. */
function DensitySample({ compact, theme }: { compact: boolean; theme: Theme }) {
  return (
    <span className="density-sample" data-theme={compact ? `${theme} compact` : theme}>
      {/* C-02 891:1: a frame, the selected layer on the filled row, and an instance in its component colour. */}
      <span className="density-sample__row"><IconFrame /><span className="density-sample__name">Payment</span></span>
      <span className="density-sample__row" data-selected><IconLayers /><span className="density-sample__name">Card number</span></span>
      <span className="density-sample__row" data-instance><IconInstance /><span className="density-sample__name">Pay now</span></span>
    </span>
  );
}

function SectionBody({ id }: { id: string }) {
  const { density, theme, setDensity, setTheme, keepToolSelected, setKeepToolSelected, highlightOnHover, setHighlightOnHover } = useApp();
  switch (id) {
    case "profile":
      return (
        <Group title="Your name" hideTitle>
          <SettingsRow label="Your name" desc="Signs your comments and activity in this workspace.">
            <ProfileName />
          </SettingsRow>
        </Group>
      );
    case "appearance":
      return (
        <>
          <Group title="Theme">
            <p className="set-group__note">Changes the interface. Your design colours stay as they are.</p>
            <ChoiceSamples<Theme>
              label="Theme"
              value={theme}
              onChange={setTheme}
              className="choice-samples--theme"
              choices={[
                { value: "dark", label: "Dark", sample: <ThemeSample mode="dark" /> },
                { value: "dark-high-contrast", label: "Dark high contrast", sample: <ThemeSample mode="dark-high-contrast" /> },
                { value: "light", label: "Light", sample: <ThemeSample mode="light" /> },
              ]}
            />
          </Group>
          <Group title="Density">
            <ChoiceSamples<Density>
              label="Density"
              value={density}
              onChange={setDensity}
              className="choice-samples--density"
              choices={[
                { value: "comfortable", label: "Default", sample: <DensitySample compact={false} theme={theme} /> },
                { value: "compact", label: "Compact", sample: <DensitySample compact theme={theme} /> },
              ]}
            />
          </Group>
          <Group title="Canvas">
            <SettingsRow label="Keep tool selected after use" desc="Stay on a shape, frame, line or text tool after drawing, instead of returning to Move.">
              <input className="settings-check" type="checkbox" aria-label="Keep tool selected after use" checked={keepToolSelected} onChange={(e) => setKeepToolSelected(e.target.checked)} />
            </SettingsRow>
            <SettingsRow label="Highlight layers on hover" desc="Outline the layer under the pointer on the canvas.">
              <input className="settings-check" type="checkbox" aria-label="Highlight layers on hover" checked={highlightOnHover} onChange={(e) => setHighlightOnHover(e.target.checked)} />
            </SettingsRow>
          </Group>
        </>
      );
    case "ai":
      return (
        <>
          <Group title="Connections">
            <AgentSettings />
          </Group>
          <Group title="Design preferences">
            <PersonalSettings />
          </Group>
          <Group title="Access & review">
            <SettingsRow label="Default mode" desc="Suggest stages canvas edits for review. Apply commits them when a run ends. Large deletions still need confirmation. Native actions use the agent’s own permissions.">
              <ModeSelect />
            </SettingsRow>
          </Group>
        </>
      );
    case "toolbar":
      return <ToolbarSettings />;
    case "devices":
      return (
        <Group title="Device presets" hideTitle>
          <p className="set-group__note">The sizes the screen header's device menu offers.</p>
          <table className="set-table">
            <thead>
              <tr>
                <th>Type</th>
                <th>Default</th>
                <th>Alternatives</th>
              </tr>
            </thead>
            <tbody>
              {(["desktop", "tablet", "phone"] as const).map((d) => {
                const presets = DEVICE_PRESETS.filter((p) => p.device === d);
                const icon = d === "desktop" ? <IconDesktop /> : d === "tablet" ? <IconTablet /> : <IconPhone />;
                return (
                  <tr key={d}>
                    <td>
                      <span className="set-table__type">{icon}{d[0]!.toUpperCase() + d.slice(1)}</span>
                    </td>
                    <td className="u-num">{presets[0]!.name} · {presets[0]!.w} × {presets[0]!.h}</td>
                    <td className="u-muted u-num">{presets.slice(1).map((p) => `${p.w} × ${p.h}`).join(", ")}</td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </Group>
      );
    case "keyboard":
      return (
        <>
          <ShortcutList before={<NudgeSettings />} />
          {isLinux ? (
            <p className="set-note" role="note">
              On Linux, Alt-drag (duplicate) and Alt-resize (from the centre) need your desktop to move windows with Super, not Alt.
              GNOME does by default; elsewhere change the window manager's modifier key to Super.
            </p>
          ) : null}
        </>
      );
    case "fonts":
      return <FontSettings />;
    case "workspace":
      return <WorkspaceSettings />;
    default:
      return null;
  }
}

export function settingsSection(section: string) {
  return SECTIONS.find((s) => s.id === (section === "storage" ? "workspace" : section)) ?? SECTIONS[1]!;
}

/**
 * Settings (S-13b): one hierarchy. A stable list of the eight sections, the section's title, then
 * its aligned rows. On a phone the list becomes a current-section menu under a fixed heading.
 */
export function SettingsPage() {
  const current = settingsSection(useParams("section"));
  const navigate = useNavigate();
  return (
    <div className="page settings">
      <div className="settings__aside">
        <h1 className="settings__title">Settings</h1>
        <nav className="settings__nav" aria-label="Settings sections">
          {SECTIONS.map((s) => (
            <Link key={s.id} to="/settings/$section" params={{ section: s.id }} className="side-item">
              <span className="side-item__glyph" aria-hidden="true">{s.icon}</span>
              <span className="u-truncate">{s.label}</span>
            </Link>
          ))}
        </nav>
        <SectionMenu
          label="Settings section"
          className="settings__menu"
          sections={SECTIONS}
          current={current.id}
          onSelect={(section) => void navigate({ to: "/settings/$section", params: { section } })}
        />
      </div>
      <div className="settings__content">
        <h2 className="settings__heading">{current.label}</h2>
        <SectionBody id={current.id} />
      </div>
    </div>
  );
}

function FontSettings() {
  const fonts = useFonts();
  const rescan = useRescanFonts();
  const failure = rescan.error ?? fonts.error;
  return (
    <div className="set-group__body">
      <SettingsRow label="Local fonts" desc={
        <span role="status">
          {failure ? errorMessage(failure) : fonts.data
            ? plural(fonts.data.families.length, "font family", "font families") + " available on this computer"
            : "Looking for fonts…"}
        </span>
      }>
        <Button loading={rescan.isPending} onClick={() => rescan.mutate()}>Rescan fonts</Button>
      </SettingsRow>
    </div>
  );
}
