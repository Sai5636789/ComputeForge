import { forwardRef, type SelectHTMLAttributes } from "react";

export interface SelectProps extends SelectHTMLAttributes<HTMLSelectElement> {
  error?: boolean;
}

const Select = forwardRef<HTMLSelectElement, SelectProps>(function Select(
  { error = false, className = "", children, ...props },
  ref,
) {
  return (
    <select
      ref={ref}
      className={`w-full rounded-md border bg-cf-surface px-3 py-1.5 text-[13px] text-cf-text focus:outline-none focus:ring-2 focus:ring-cf-accent ${
        error ? "border-cf-error" : "border-cf-border"
      } ${className}`}
      {...props}
    >
      {children}
    </select>
  );
});

export default Select;
