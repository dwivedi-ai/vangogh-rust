import "@vangogh/ui/theme.css";
import "./styles/app.css";
import "./styles/editor.css";
import "./styles/design-system.css";
import "./styles/workspace.css";
import "./styles/studio.css";
import "./styles/ai.css";
import "./adapters/marks.css";
import { installAppearance } from "./state/appearance";
import { QueryClientProvider } from "@tanstack/react-query";
import { Toaster, TooltipProvider } from "@vangogh/ui";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { queryClient } from "./api/client";
import { ServerGate } from "./components/ServerGate";
import { WorkspaceGate } from "./components/WorkspaceGate";
import { appUpdate } from "./lib/appUpdate";
import { Router } from "./router";

const disposeAppearance = installAppearance();
const stopUpdateCheck = appUpdate.start();
if (import.meta.hot) import.meta.hot.dispose(() => { disposeAppearance(); stopUpdateCheck(); });

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <QueryClientProvider client={queryClient}>
      <TooltipProvider>
        <ServerGate>
          <WorkspaceGate><Router /></WorkspaceGate>
        </ServerGate>
        <Toaster />
      </TooltipProvider>
    </QueryClientProvider>
  </StrictMode>,
);
