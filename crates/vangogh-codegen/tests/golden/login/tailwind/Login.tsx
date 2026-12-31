export default function Login() {
  // Absolute layout: add auto layout to this frame in vanGogh for responsive code.
  return (
    <div className="relative w-[393px] h-[852px] bg-white overflow-hidden [font-optical-sizing:none]">
      <p className="absolute left-6 top-24 font-['Geist',sans-serif] text-[28px] font-semibold leading-[34px] whitespace-nowrap text-[#111111]">Welcome back</p>
      <p className="absolute left-6 top-[138px] font-['Geist',sans-serif] text-[16px] leading-[19px] whitespace-nowrap text-[#6B6B6B]">Sign in to continue to vanGogh</p>
      {/* Absolute layout: add auto layout to this frame in vanGogh for responsive code. */}
      <div className="absolute left-6 top-[190px] w-[345px] h-12 bg-[#F5F5F7] rounded-[10px] outline outline-[1px] outline-[color:#E0E0E5] outline-offset-[-1px]">
        <p className="absolute left-4 top-3.5 font-['Geist',sans-serif] text-[16px] leading-[19px] whitespace-nowrap text-[#9A9AA0]">you@example.com</p>
      </div>
      {/* Absolute layout: add auto layout to this frame in vanGogh for responsive code. */}
      <div className="absolute left-6 top-[254px] w-[345px] h-12 bg-[#F5F5F7] rounded-[10px] outline outline-[1px] outline-[color:#E0E0E5] outline-offset-[-1px]">
        <p className="absolute left-4 top-3.5 font-['Geist',sans-serif] text-[16px] leading-[19px] whitespace-nowrap text-[#9A9AA0]">Password</p>
      </div>
      {/* Absolute layout: add auto layout to this frame in vanGogh for responsive code. */}
      <div className="absolute left-6 top-[334px] w-[345px] h-12 bg-[#1473E6] rounded-xl">
        <p className="absolute left-[145px] top-3.5 font-['Geist',sans-serif] text-[16px] font-semibold leading-[19px] text-center whitespace-nowrap text-white">Sign in</p>
      </div>
    </div>
  );
}
