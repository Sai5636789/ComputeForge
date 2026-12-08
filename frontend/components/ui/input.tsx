import { forwardRef, type InputHTMLAttributes } from "react";

export interface InputProps extends InputHTMLAttributes<HTMLInputElement> {
  error?: boolean;
}

const Input = forwardRef<HTMLInputElement, InputProps>(function Input(
  { error = false, className = "", ...props },
  ref,
) {
  return (
    <input
      ref={ref}
      className={`w-full rounded-md border bg-cf-surface px-3 py-1.5 text-[13px] text-cf-text placeholder:text-cf-text-faint focus:outline-none focus:ring-2 focus:ring-cf-accent ${
        error ? "border-cf-error" : "border-cf-border"
      } ${className}`}
      {...props}
    />
  );
});

export default Input;
