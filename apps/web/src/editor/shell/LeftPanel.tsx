import { Kbd } from "@vangogh/ui";
import { IconKeyboard } from "@vangogh/ui/icons";
import { useEditor } from "../store";
import { LayersSection } from "../layers/LayersSection";
import { AssetsSection } from "../designSystem/AssetsSection";
import { SkillsSection } from "../ai/SkillsSection";
import { ErrorBoundary } from "../../components/ErrorBoundary";
import { FileNotifications } from "../libraries/FileNotifications";
import { useLibraryStatus } from "../libraries/status";
import { CHORDS } from "../../lib/shortcuts";
import { LeftRail } from "./LeftRail";
import { PanelResize } from "./StudioLayout";
import { useShortcutsPanel } from "./ShortcutsPanel";

export function LeftPanel() {
  const section = useEditor(s => s.leftSection);
  const status = useLibraryStatus();
  return (
    <aside className="left-panel" aria-label="Left panel">
      <LeftRail />
      <ErrorBoundary label={section} resetKeys={[section]} className="render-error--panel">
        {section === "layers" ? <LayersSection /> : section === "components" ? <AssetsSection /> : <SkillsSection />}
      </ErrorBoundary>
      <footer className="panel-footer">
        <button type="button" onClick={() => useShortcutsPanel.getState().toggle()}><IconKeyboard /> Shortcuts <Kbd shortcut={CHORDS.shortcutsPanel} /></button>
        <FileNotifications status={status} />
      </footer>
      <PanelResize side="left" />
    </aside>
  );
}
