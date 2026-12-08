import { forwardRef, type ButtonHTMLAttributes } from "react";

type Variant = "primary" | "secondary" | "ghost" | "destructive" | "destructive-outline";
type Size = "sm" | "md";

const variants: Record<Variant, string> = {
  primary:
    "bg-cf-accent text-white hover:bg-cf-accent-hover disabled:hover:bg-cf-accent",
  secondary:
    "bg-cf-surface-raised text-cf-text border border-cf-border hover:bg-cf-surface-hover",
  ghost: "text-cf-text-secondary hover:bg-cf-surface-hover hover:text-cf-text",
  destructive: "bg-cf-error text-white hover:opacity-90",
  "destructive-outline":
    "border border-cf-error text-cf-error hover:bg-cf-error-bg",
};

const sizes: Record<Size, string> = {
  sm: "px-2 py-1 text-xs",
  md: "px-3 py-1.5 text-[13px]",
};

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: Variant;
  size?: Size;
}

const Button = forwardRef<HTMLButtonElement, ButtonProps>(function Button(
  { variant = "primary", size = "md", className = "", ...props },
  ref,
) {
  return (
    <button
      ref={ref}
      className={`inline-flex items-center justify-center gap-1.5 rounded-md font-medium transition-colors focus:outline-none focus-visible:ring-2 focus-visible:ring-cf-accent disabled:cursor-not-allowed disabled:opacity-50 ${variants[variant]} ${sizes[size]} ${className}`}
      {...props}
    />
  );
});

export default Button;
