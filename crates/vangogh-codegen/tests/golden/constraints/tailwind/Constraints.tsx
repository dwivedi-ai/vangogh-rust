export default function Constraints() {
  // Absolute layout: add auto layout to this frame in vanGogh for responsive code.
  return (
    <div className="relative w-[300px] h-[200px] bg-white">
      <div className="absolute left-2.5 top-2.5 w-10 h-5 bg-[#1473E6]" />
      <div className="absolute right-2.5 bottom-2.5 w-[50px] h-5 bg-[#1473E6]" />
      <div className="absolute left-[calc(50%_-_20px)] top-[calc(50%_-_10px)] w-10 h-5 bg-[#1473E6]" />
      <div className="absolute left-5 right-5 top-[140px] h-2.5 bg-[#1473E6]" />
      <div className="absolute left-[20%] top-[20%] w-[20%] h-[15%] bg-[#1473E6]" />
      <div className="absolute left-0 right-0 bottom-0 h-2.5 bg-[#1473E6]" />
      <div className="absolute left-40 top-2.5 flex w-[120px] flex-col gap-1 items-start p-1.5 bg-[#F5F5F7] border-[4px] border-[color:#D7373F]">
        <div className="h-3 shrink-0 self-stretch bg-[#2D9D78]" />
        <div className="w-[30px] h-3 shrink-0 bg-[#2D9D78]" />
        <div className="absolute right-1.5 top-[calc(50%_-_22px)] w-2.5 h-2.5 bg-[#F5A623] rounded-[50%]" />
      </div>
    </div>
  );
}
