import * as RTabs from "@radix-ui/react-tabs";
import { forwardRef, type ComponentPropsWithoutRef } from "react";

export const Tabs = RTabs.Root;

export const TabsList = forwardRef<HTMLDivElement, ComponentPropsWithoutRef<typeof RTabs.List> & { variant?: "panel" | "page" }>(function TabsList(
  { className, variant = "panel", ...rest },
  ref,
) {
  return <RTabs.List ref={ref} className={["bui-tabs__list", className].filter(Boolean).join(" ")} data-variant={variant} {...rest} />;
});

/**
 * Radix focuses a trigger from script on mousedown, which browsers treat as keyboard-visible focus, so a
 * clicked tab kept the keyboard ring. Focus it here without that flag; Radix's focus handler (automatic
 * activation) still selects it, and the keyboard keeps the ring.
 */
export const TabsTrigger = forwardRef<HTMLButtonElement, ComponentPropsWithoutRef<typeof RTabs.Trigger>>(function TabsTrigger({ className, onMouseDown, ...rest }, ref) {
  return (
    <RTabs.Trigger
      ref={ref}
      className={["bui-tabs__trigger", className].filter(Boolean).join(" ")}
      onMouseDown={(e) => {
        onMouseDown?.(e);
        if (e.defaultPrevented || rest.disabled || e.button !== 0 || e.ctrlKey) return;
        e.preventDefault();
        e.currentTarget.focus({ focusVisible: false } as FocusOptions);
      }}
      {...rest}
    />
  );
});

export const TabsContent = forwardRef<HTMLDivElement, ComponentPropsWithoutRef<typeof RTabs.Content>>(function TabsContent({ className, ...rest }, ref) {
  return <RTabs.Content ref={ref} className={["bui-tabs__content", className].filter(Boolean).join(" ")} {...rest} />;
});
