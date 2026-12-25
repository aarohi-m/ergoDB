"use client";

import * as React from "react";
import { Slot } from "@radix-ui/react-slot";
import { cva, type VariantProps } from "class-variance-authority";
import { cn } from "@/lib/utils";

const buttonVariants = cva(
  "inline-flex items-center justify-center gap-1.5 whitespace-nowrap rounded-lg text-xs font-medium transition-colors focus-visible:outline-2 focus-visible:outline-violet-700 focus-visible:outline-offset-2 disabled:pointer-events-none disabled:opacity-50",
  {
    variants: {
      variant: {
        default: "bg-zinc-950 text-white hover:bg-zinc-800 shadow-sm",
        accent: "bg-violet-700 text-white hover:bg-violet-600 shadow-sm",
        outline:
          "border border-zinc-200 bg-white text-zinc-900 hover:bg-zinc-50 hover:border-zinc-300",
        ghost: "text-zinc-700 hover:bg-zinc-100 hover:text-zinc-950",
        subtle: "bg-zinc-100 text-zinc-900 hover:bg-zinc-200/80",
        danger: "bg-rose-600 text-white hover:bg-rose-500 shadow-sm",
        onInk: "bg-white text-zinc-950 hover:bg-zinc-200 shadow-sm",
        onInkGhost:
          "border border-white/15 bg-white/5 text-zinc-100 hover:bg-white/10 hover:border-white/25",
      },
      size: {
        sm: "h-7 px-2.5 text-[11px]",
        default: "h-8 px-3",
        lg: "h-9 px-4 text-xs",
        icon: "h-8 w-8",
      },
    },
    defaultVariants: {
      variant: "default",
      size: "default",
    },
  },
);

export interface ButtonProps
  extends React.ButtonHTMLAttributes<HTMLButtonElement>,
    VariantProps<typeof buttonVariants> {
  asChild?: boolean;
}

export const Button = React.forwardRef<HTMLButtonElement, ButtonProps>(
  ({ className, variant, size, asChild = false, ...props }, ref) => {
    const Comp = asChild ? Slot : "button";
    return (
      <Comp
        ref={ref}
        className={cn(buttonVariants({ variant, size, className }))}
        {...props}
      />
    );
  },
);
Button.displayName = "Button";

const badgeVariants = cva(
  "inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[11px] font-medium leading-tight whitespace-nowrap",
  {
    variants: {
      tone: {
        neutral: "border-zinc-200 bg-zinc-100 text-zinc-700",
        ink: "border-zinc-950 bg-zinc-950 text-white",
        violet: "border-violet-200 bg-violet-50 text-violet-800",
        emerald: "border-emerald-200 bg-emerald-50 text-emerald-800",
        amber: "border-amber-200 bg-amber-50 text-amber-800",
        rose: "border-rose-200 bg-rose-50 text-rose-800",
        sky: "border-sky-200 bg-sky-50 text-sky-800",
        onInk: "border-white/15 bg-white/10 text-zinc-100",
      },
    },
    defaultVariants: {
      tone: "neutral",
    },
  },
);

export interface BadgeProps
  extends React.HTMLAttributes<HTMLSpanElement>,
    VariantProps<typeof badgeVariants> {}

export function Badge({ className, tone, ...props }: BadgeProps) {
  return <span className={cn(badgeVariants({ tone }), className)} {...props} />;
}

export const Input = React.forwardRef<
  HTMLInputElement,
  React.InputHTMLAttributes<HTMLInputElement>
>(({ className, ...props }, ref) => (
  <input
    ref={ref}
    className={cn(
      "h-8 w-full rounded-lg border border-zinc-200 bg-white px-2.5 text-xs text-zinc-950 placeholder:text-zinc-400 transition-colors focus:border-violet-600 focus:outline-none focus:ring-2 focus:ring-violet-600/15 disabled:cursor-not-allowed disabled:opacity-50",
      className,
    )}
    {...props}
  />
));
Input.displayName = "Input";

export function Textarea({
  className,
  ...props
}: React.TextareaHTMLAttributes<HTMLTextAreaElement>) {
  return (
    <textarea
      className={cn(
        "w-full rounded-lg border border-zinc-200 bg-white p-2.5 font-mono text-xs text-zinc-950 placeholder:text-zinc-400 transition-colors focus:border-violet-600 focus:outline-none focus:ring-2 focus:ring-violet-600/15",
        className,
      )}
      {...props}
    />
  );
}

export function KbdHint({ children }: { children: React.ReactNode }) {
  return (
    <kbd className="rounded border border-zinc-200 bg-zinc-50 px-1.5 py-0.5 font-mono text-[10px] font-medium text-zinc-600 shadow-[0_1px_0_rgba(10,10,11,0.06)]">
      {children}
    </kbd>
  );
}

export function Card({
  className,
  ...props
}: React.HTMLAttributes<HTMLDivElement>) {
  return (
    <div
      className={cn("surface-card rounded-2xl p-4 min-w-0", className)}
      {...props}
    />
  );
}
