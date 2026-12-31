import mark from "../assets/vangogh-mark.svg";

export const VanGoghMark = ({ size }: { size?: number }) => (
  <img src={mark} width={size} height={size} alt="vanGogh" className="vangogh-mark" draggable={false} />
);
