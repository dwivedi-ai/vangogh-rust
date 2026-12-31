import { IconComponentSet, IconNumber } from "@vangogh/ui/icons";
import type { ComposerModel } from "./useComposer";
import { MENTION_GROUPS } from "./mentions";
import type { ContextChip } from "./chips";

const chipIcon = (kind: ContextChip["kind"]) => (kind === "token" ? <IconNumber /> : kind === "screen" ? <span className="chip-glyph">▢</span> : <span className="chip-glyph">◇</span>);

/** `@` layer results and `/` skills, above the composer box. */
export function ComposerLists({ c }: { c: ComposerModel }) {
  const { mention, layers, chosenLayer, setPick, attach, slash, skills, chosen, complete } = c;
  return <>
    {mention ? (
      <div className="slash" role="listbox" aria-label="Layers">
        {layers.length ? (
          MENTION_GROUPS.map((group) => {
            const items = layers.filter((m) => m.group === group);
            return items.length ? (
              <div key={group} role="group" aria-label={group} className="slash__group">
                <span className="slash__heading" aria-hidden>{group}</span>
                {items.map((m) => (
                  <button
                    key={m.id}
                    type="button"
                    role="option"
                    aria-selected={m === chosenLayer}
                    className="slash__item"
                    onMouseEnter={() => setPick(layers.indexOf(m))}
                    onMouseDown={(e) => e.preventDefault()}
                    onClick={() => attach(m)}
                  >
                    <span className="slash__glyph">{m.group === "Components" ? <IconComponentSet /> : chipIcon(m.isScreen ? "screen" : "element")}</span>
                    <span className="u-truncate">{m.name}</span>
                    <span className="slash__where u-truncate">{m.where}</span>
                  </button>
                ))}
              </div>
            ) : null;
          })
        ) : (
          <p className="slash__empty">No layers match “{mention.query}”</p>
        )}
      </div>
    ) : null}
    {slash && skills.length ? (
      <div className="slash" role="listbox" aria-label="Skills">
        {skills.map((s) => (
          <button
            key={s.name}
            type="button"
            role="option"
            aria-selected={s === chosen}
            data-active={s === chosen || undefined}
            className="slash__item"
            onMouseDown={(e) => e.preventDefault()}
            onMouseEnter={() => setPick(skills.indexOf(s))}
            onClick={() => complete(s.name)}
          >
            <span className="u-mono">/{s.name}</span>
            <span className="u-muted u-truncate">{s.description}</span>
            {s.source !== "builtin" ? <span className="slash__source">{s.source}</span> : null}
          </button>
        ))}
      </div>
    ) : null}
  </>;
}
