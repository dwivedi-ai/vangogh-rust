/** The one button: primary for the main action. */
export type ButtonProps = {
  label?: string;
  showIcon?: boolean;
  variant?: "primary" | "secondary";
  className?: string;
};

export function Button({ label = "Button", showIcon = false, variant = "primary", className }: ButtonProps) {
  if (variant === "secondary") {
    return (
      <div className={["flex w-max gap-2 items-center py-3 px-4 bg-[#E5E7EB] rounded-lg overflow-hidden [font-optical-sizing:none]", className].filter(Boolean).join(" ")}>
        {showIcon && (
          <div className="w-4 h-4 shrink-0 bg-[#111827]" />
        )}
        <p className="shrink-0 font-['Geist',sans-serif] text-[16px] leading-[19px] whitespace-nowrap text-[#111827]">{label}</p>
      </div>
    );
  }
  return (
    <div className={["flex w-max gap-2 items-center py-3 px-4 bg-[#2563EB] rounded-lg overflow-hidden [font-optical-sizing:none]", className].filter(Boolean).join(" ")}>
      {showIcon && (
        <div className="w-4 h-4 shrink-0 bg-white" />
      )}
      <p className="shrink-0 font-['Geist',sans-serif] text-[16px] leading-[19px] whitespace-nowrap text-white">{label}</p>
    </div>
  );
}
