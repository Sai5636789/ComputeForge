import type { LabelHTMLAttributes } from "react";

export default function Label({ className = "", ...props }: LabelHTMLAttributes<HTMLLabelElement>) {
  return (
    <label
      className={`mb-1.5 block text-[13px] font-medium text-cf-text-secondary ${className}`}
      {...props}
    />
  );
}
