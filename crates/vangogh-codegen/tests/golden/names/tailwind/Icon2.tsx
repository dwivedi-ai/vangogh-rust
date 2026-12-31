export type Icon2Props = {
  className?: string;
};

export function Icon2({ className }: Icon2Props) {
  return (
    <div className={["w-40 h-10 bg-[#2563EB] overflow-hidden", className].filter(Boolean).join(" ")} />
  );
}
