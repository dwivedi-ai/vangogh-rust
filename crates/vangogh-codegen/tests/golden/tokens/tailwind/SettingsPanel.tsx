import { Switch } from "@/components/Switch";

export default function SettingsPanel() {
  return (
    <div className="flex w-80 flex-col gap-[calc(var(--space-md)*1px)] items-start p-[calc(var(--space-lg)*1px)] bg-[var(--color-bg-surface)] rounded-[calc(var(--radius-lg)*1px)] [font-optical-sizing:none]">
      <p className="shrink-0 font-['Geist',sans-serif] text-[length:calc(var(--font-size-title)*1px)] font-semibold leading-[20px] whitespace-nowrap text-[color:var(--color-text-primary)]">Notifications</p>
      <button className="h-11 shrink-0 self-stretch bg-[var(--color-action-primary)] rounded-[calc(var(--radius-md)*1px)] outline outline-[1px] outline-[color:var(--color-action-primary-pressed)] outline-offset-[-1px] shadow-[0_2px_6px_0_var(--shadow-focus)]" type="button" aria-label="Save settings" />
      <Switch className="!w-[52px] !h-8 !shrink-0" checked label="Email alerts" size="md" />
    </div>
  );
}
