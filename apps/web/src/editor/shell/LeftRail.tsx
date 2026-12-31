import { IconAssets, IconLayers, IconLibrary, IconVariable } from "@vangogh/ui/icons";
import { useVariablesView } from "../designSystem/viewState";
import { useEditor } from "../store";
import { useLibrariesModal } from "../libraries/state";
import { useLibraryStatus } from "../libraries/status";

export function LeftRail() {
  const section = useEditor(s => s.leftSection);
  const variables = useVariablesView(s => s.open);
  const libraries = useLibrariesModal(s => s.open);
  const status = useLibraryStatus();
  function show(id: "layers" | "components") {
    if (variables) useVariablesView.getState().close();
    useEditor.getState().setLeftSection(id);
  }
  return (
    <nav className="rail" aria-label="Panels">
      <button type="button" className="bui-iconbtn" aria-pressed={section === "layers" && !variables && !libraries} onClick={() => show("layers")}><IconLayers />Layers</button>
      <button type="button" className="bui-iconbtn" aria-pressed={section === "components" && !variables && !libraries} onClick={() => show("components")}><IconAssets />Assets</button>
      <button type="button" className="bui-iconbtn" aria-pressed={libraries} onClick={() => useLibrariesModal.getState().show(status.changed ? "updates" : undefined)}>
        <IconLibrary />Libraries
        {status.changed || status.unpublished ? <span className="rail__badge rail__badge--info" aria-hidden /> : null}
      </button>
      <button type="button" className="bui-iconbtn" aria-pressed={variables} onClick={() => useVariablesView.getState().toggle()}><IconVariable />Variables</button>
    </nav>
  );
}
