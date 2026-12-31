export type ListRowProps = {
  className2?: string;
  default?: string;
  showIcon?: boolean;
  styles?: boolean;
  switch?: boolean;
  showIcon2?: boolean;
  className?: string;
};

export function ListRow({ className2 = "", default: default_ = "Row", showIcon = false, styles: styles_ = true, switch: switch_ = false, showIcon2 = false, className }: ListRowProps) {
  return (
    <div className={["flex w-max gap-2 items-start p-2 bg-white overflow-hidden [font-optical-sizing:none]", className].filter(Boolean).join(" ")}>
      <p className="shrink-0 font-['Geist',sans-serif] text-[16px] leading-[19px] whitespace-nowrap text-[#111111]">{default_}</p>
      {switch_ && (
        <div className="w-8 h-5 shrink-0 bg-[#34C759]" />
      )}
      {styles_ && (
        <div className="w-2 h-2 shrink-0 bg-[#DC2626]" />
      )}
    </div>
  );
}
