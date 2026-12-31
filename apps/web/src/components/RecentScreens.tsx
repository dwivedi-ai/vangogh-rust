import { thumbnailUrl } from "../api/thumbnail";
import { useNavigate } from "../navigation";
import { IconDesktop, IconFrame, IconPhone, IconTablet } from "@vangogh/ui/icons";
import { useState } from "react";
import { useRecentScreens } from "../api/queries";
import type { RecentScreen } from "../api";

const ICON: Record<RecentScreen["device"], typeof IconFrame> = { desktop: IconDesktop, tablet: IconTablet, phone: IconPhone, custom: IconFrame };
const LABEL: Record<RecentScreen["device"], string> = { desktop: "Desktop", tablet: "Tablet", phone: "Phone", custom: "Custom" };

/** The screen's picture from the server (`/thumbnail?node=`, P1.7.3b), its device icon until then. */
function ScreenThumb({ screen: s }: { screen: RecentScreen }) {
  const [state, setState] = useState<"loading" | "ready" | "failed">("loading");
  const Icon = ICON[s.device];
  return (
    <span className="recent-screen__thumb" data-state={state} aria-hidden="true">
      {state !== "ready" ? <Icon /> : null}
      {state !== "failed" ? (
        <img
          src={thumbnailUrl(s.fileId, s.id)}
          alt=""
          draggable={false}
          loading="lazy"
          decoding="async"
          onLoad={() => setState("ready")}
          onError={() => setState("failed")}
        />
      ) : null}
    </span>
  );
}

/** Home: screens of recently opened files, with their device (docs/15 § 1). Opens the file zoomed to the screen. */
export function RecentScreens() {
  const screens = useRecentScreens();
  const navigate = useNavigate();
  if (!screens.data?.length) return null;
  return (
    <section className="recent-screens" aria-label="Recent screens">
      <h2 className="recent-screens__title">Recent screens</h2>
      <div className="recent-screens__list">
        {screens.data.map((s) => {
          return (
            <button
              key={`${s.fileId}:${s.id}`}
              type="button"
              className="recent-screen tile"
              title={`${s.name} · ${s.fileName} (${s.projectName})`}
              onClick={() => void navigate({ to: "/files/$fileId", params: { fileId: s.fileId }, search: { screen: s.id } })}
            >
              <ScreenThumb screen={s} />
              <span className="recent-screen__name u-truncate">{s.name}</span>
              <span className="recent-screen__meta u-truncate">
                {LABEL[s.device]} · {s.fileName}
              </span>
            </button>
          );
        })}
      </div>
    </section>
  );
}
