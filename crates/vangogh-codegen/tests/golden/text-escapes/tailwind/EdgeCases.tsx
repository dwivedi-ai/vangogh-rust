export default function EdgeCases() {
  // Absolute layout: add auto layout to this frame in vanGogh for responsive code.
  return (
    <div className="relative w-[360px] h-[260px] bg-white [font-optical-sizing:none]">
      <p className="absolute left-4 top-4 font-['Geist',sans-serif] text-[14px] leading-[17px] whitespace-nowrap text-[#111111]" aria-label={"A \"quoted\" label & more"}>{"Quotes \"double\" & 'single'"}</p>
      <p className="absolute left-4 top-[60px] font-['Geist',sans-serif] text-[14px] leading-[17px] whitespace-nowrap text-[#111111]">{"<script>alert('x')</script> & </style>"}</p>
      <p className="absolute left-4 top-[104px] font-['Geist',sans-serif] text-[14px] leading-[17px] tracking-[0.5px] text-right whitespace-nowrap text-[#111111]">Emoji 🚀✨ — ünïcödé ✓</p>
      <p className="absolute left-4 top-[148px] w-80 h-[60px] font-['Geist',sans-serif] text-[14px] leading-[20px] whitespace-pre-wrap break-words text-[#111111]">{"Line one\nLine two\n  indented"}</p>
      <p className="absolute left-4 top-48 font-['Geist',sans-serif] text-[14px] leading-[17px] whitespace-nowrap text-[#111111]">{"Backslash \\ $dollar ${x} {braces} */ -- end"}</p>
    </div>
  );
}
