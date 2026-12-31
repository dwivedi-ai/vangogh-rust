export default function Dashboard() {
  return (
    <div className="flex w-[393px] h-[600px] flex-col gap-3 items-start p-4 bg-[#F7F7F8] [font-optical-sizing:none]">
      <div className="flex h-10 shrink-0 self-stretch justify-between items-center">
        <div className="w-8 h-8 shrink-0 bg-[#1473E6]" />
        <p className="shrink-0 font-['Geist',sans-serif] text-[18px] font-semibold leading-[22px] whitespace-nowrap text-[#111111]">Overview</p>
        <div className="w-8 h-8 shrink-0 bg-[#F5A623] rounded-[50%]" />
      </div>
      <div className="relative flex shrink-0 self-stretch gap-2 items-start">
        <div className="h-20 flex-1 min-w-[0] bg-white rounded-xl" />
        <div className="h-20 flex-1 min-w-[0] bg-[#EEF4FF] rounded-xl" />
        <div className="w-[100px] shrink-0 self-stretch bg-white rounded-xl" />
        <div className="absolute right-1 -top-1.5 w-3 h-3 bg-[#D7373F] rounded-[50%]" />
      </div>
      <div className="flex shrink-0 self-stretch flex-wrap gap-2 items-start content-start">
        <div className="w-[90px] h-7 shrink-0 bg-[#E8E8ED] rounded-[14px]" />
        <div className="w-[120px] h-7 shrink-0 bg-[#E8E8ED] rounded-[14px]" />
        <div className="w-[70px] h-7 shrink-0 bg-[#E8E8ED] rounded-[14px]" />
        <div className="w-[110px] h-7 shrink-0 bg-[#E8E8ED] rounded-[14px]" />
        <div className="w-[100px] h-7 shrink-0 bg-[#E8E8ED] rounded-[14px]" />
      </div>
      <div className="flex max-w-[400px] flex-1 min-h-[0] self-stretch flex-col gap-1 justify-end items-center py-3 px-4 bg-white">
        <p className="shrink-0 font-['Geist',sans-serif] text-[13px] leading-[16px] whitespace-nowrap text-[#6B6B6B]">Last sync</p>
        <p className="shrink-0 font-['Geist',sans-serif] text-[15px] font-medium leading-[18px] whitespace-nowrap text-[#111111]">2 minutes ago</p>
      </div>
    </div>
  );
}
