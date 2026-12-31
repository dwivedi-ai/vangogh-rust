import { Card as LinkedCard } from "@/ui/card";
import { Icon } from "@/ui/icon";
import { Icon2 } from "./Icon2";
import { ListRow } from "./ListRow";

export default function Card() {
  return (
    <div className="flex w-[390px] h-[400px] flex-col gap-4 items-start p-4 bg-white overflow-hidden [font-optical-sizing:none]">
      <ListRow className="!w-max !shrink-0" className2="wide" default="Wi-Fi" showIcon styles={false} switch showIcon2={false} />
      <LinkedCard className="!w-40 !h-10 !shrink-0" />
      <Icon className="!w-40 !h-10 !shrink-0" />
      <Icon2 className="!w-40 !h-10 !shrink-0" />
      <div className="flex w-[358px] h-10 shrink-0 gap-1 items-start overflow-hidden">
        <div className="w-10 h-5 shrink-0 bg-[#E5E7EB]" role="switch" aria-checked="false" tabIndex={0} aria-label="A switch" />
        <div className="w-10 h-5 shrink-0 bg-[#E5E7EB]" role="checkbox" aria-checked="false" tabIndex={0} aria-label="A checkbox" />
        <div className="w-10 h-5 shrink-0 bg-[#E5E7EB]" role="radio" aria-checked="false" tabIndex={0} aria-label="A radio" />
        <div className="w-10 h-5 shrink-0 bg-[#E5E7EB]" role="tab" aria-selected="false" tabIndex={0} aria-label="A tab" />
        <div className="w-10 h-5 shrink-0 bg-[#E5E7EB]" role="menuitem" tabIndex={-1} aria-label="A menuItem" />
        <div className="w-10 h-5 shrink-0 bg-[#E5E7EB]" role="slider" aria-valuenow={0} tabIndex={0} aria-label="A slider" />
        <div className="w-10 h-5 shrink-0 bg-[#E5E7EB]" role="dialog" aria-label="A dialog" />
        <div className="w-10 h-5 shrink-0 bg-[#E5E7EB]" aria-hidden="true" />
      </div>
    </div>
  );
}
