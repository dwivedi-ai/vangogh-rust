import { Button } from "./Button";

export default function Checkout() {
  return (
    <div className="flex w-[390px] h-[300px] flex-col gap-4 items-start p-4 bg-white overflow-hidden [font-optical-sizing:none]">
      <Button className="!w-max !shrink-0" label="Pay now" showIcon variant="primary" />
      <Button className="!w-max !shrink-0" label="Cancel" variant="secondary" />
      <div className="flex w-max shrink-0 gap-2 items-center py-3 px-4 bg-[#DC2626] rounded-lg overflow-hidden" data-component="Button">
        <p className="shrink-0 font-['Geist',sans-serif] text-[16px] leading-[19px] whitespace-nowrap text-white">Button</p>
      </div>
    </div>
  );
}
