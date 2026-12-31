export default function Gallery() {
  return (
    <div className="grid w-[360px] grid-cols-[minmax(0,1fr)_minmax(0,1fr)_80px] grid-rows-[repeat(2,max-content)] auto-rows-max gap-y-2 gap-x-3 justify-items-start items-start p-4 bg-white">
      <div className="h-[50px] col-span-2 justify-self-stretch bg-[#DDE6F7] rounded-md" />
      <div className="w-[60px] h-[60px] bg-[#DDE6F7] rounded-md" />
      <div className="w-[60px] h-[70px] bg-[#DDE6F7] rounded-md" />
      <div className="w-[60px] h-[50px] col-start-3 row-start-3 justify-self-center self-end bg-[#DDE6F7] rounded-md" />
      <div className="justify-self-stretch self-stretch bg-[#DDE6F7] rounded-md" />
      <div className="w-[60px] h-[70px] bg-[#DDE6F7] rounded-md" />
    </div>
  );
}
