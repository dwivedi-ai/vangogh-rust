import { overlayMetrics } from "../theme/metrics";
import { givingFocusBack } from "./focusReturn";
import { closingLabels, shouldRestoreFocus, useEscapeEndsFade } from "./Menu";
import * as RP from "@radix-ui/react-popover";
import { createContext, forwardRef, useCallback, useContext, useState, type ComponentPropsWithoutRef } from "react";

/** The root's open state, so its content knows it is closing (still playing its pop-out). */
const PopoverOpen = createContext<boolean | null>(null);

export function Popover({ open, defaultOpen, onOpenChange, ...rest }: ComponentPropsWithoutRef<typeof RP.Root>) {
  const [own, setOwn] = useState(defaultOpen ?? false);
  const shown = open ?? own;
  const change = useCallback(
    (next: boolean) => {
      if (open === undefined) setOwn(next);
      onOpenChange?.(next);
    },
    [open, onOpenChange],
  );
  return (
    <PopoverOpen.Provider value={shown}>
      <RP.Root {...rest} open={shown} onOpenChange={change} />
    </PopoverOpen.Provider>
  );
}
export const PopoverTrigger = RP.Trigger;
export const PopoverAnchor = RP.Anchor;
export const PopoverClose = RP.Close;

export const PopoverContent = forwardRef<HTMLDivElement, ComponentPropsWithoutRef<typeof RP.Content>>(function PopoverContent(
  { className, sideOffset = overlayMetrics.float, collisionPadding = overlayMetrics.edge, onCloseAutoFocus, ...rest },
  ref,
) {
  // While it plays its pop-out (--ui-dur-close) a closed popover is out of the way: no focus, no
  // keys, and out of the accessibility tree, so a new one opening meanwhile is the only one there.
  const closing = useContext(PopoverOpen) === false || undefined;
  const surface = useEscapeEndsFade(closing, ref);
  return (
    <RP.Portal>
      <RP.Content
        ref={surface}
        inert={closing}
        aria-hidden={closing}
        className={["bui-popover", className].filter(Boolean).join(" ")}
        sideOffset={sideOffset}
        collisionPadding={collisionPadding}
        onCloseAutoFocus={(e) => {
          onCloseAutoFocus?.(e);
          // This comes a moment after the close: what took focus meanwhile (a new text being typed) keeps it.
          if (!shouldRestoreFocus(e.currentTarget as Node | null, document.activeElement, false)) e.preventDefault();
          givingFocusBack();
        }}
        {...rest}
        {...closingLabels(closing)}
      />
    </RP.Portal>
  );
});
