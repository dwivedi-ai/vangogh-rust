export default function ProductCard() {
  // A spread shadow's corners grow round by the spread here; the canvas spreads with a square filter, which keeps their radius.
  return (
    <div className="flex w-80 flex-col gap-4 items-start p-6 bg-white rounded-2xl shadow-[0_8px_24px_-4px_rgba(0,0,0,0.12)] overflow-hidden [font-optical-sizing:none]">
      <div className="h-40 shrink-0 self-stretch bg-[linear-gradient(120.47deg,#7B61FF_14.64%,#1473E6_85.36%)] rounded-xl" />
      <h2 className="shrink-0 self-stretch font-['Geist',sans-serif] text-[24px] font-bold leading-[29px] break-words text-[#111111]">vanGogh Pro</h2>
      <p className="shrink-0 self-stretch font-['Geist',sans-serif] text-[14px] leading-[20px] break-words text-[#555555]">Design with an AI that edits through the same commands you do.</p>
      <div className="flex shrink-0 self-stretch gap-3 items-center">
        <p className="shrink-0 font-['Geist',sans-serif] text-[20px] font-semibold leading-[24px] whitespace-nowrap text-[#111111]">$12/mo</p>
        <button className="flex flex-1 min-w-[0] justify-center items-center py-3 px-5 bg-[#1473E6] rounded-lg" type="button">
          <span className="block shrink-0 font-['Geist',sans-serif] text-[15px] font-semibold leading-[18px] whitespace-nowrap text-white">Get started</span>
        </button>
      </div>
    </div>
  );
}
