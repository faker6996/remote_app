import { useEffect, useRef, type ButtonHTMLAttributes, type ComponentProps, type ReactNode } from "react";

const BUTTON_STYLES = {
  /** The one main action of a page or dialog */
  primary: "bg-primary text-primary-foreground hover:bg-primary-hover",
  secondary: "border border-border-strong bg-control hover:bg-control-hover",
  ghost: "text-secondary-foreground hover:bg-strong hover:text-foreground",
  danger:
    "border border-destructive/40 bg-destructive/10 text-destructive hover:bg-destructive/18",
};
const BUTTON_SIZES = {
  md: "h-9 px-3.5 text-sm",
  sm: "h-7.5 px-2.5 text-[0.84rem]",
  lg: "h-12 px-5 text-[0.975rem] font-semibold gap-2.5",
  /** Square, for an icon alone; needs an aria-label */
  icon: "size-8",
};

export function Button({
  variant = "secondary",
  size = "md",
  className = "",
  ...props
}: ButtonHTMLAttributes<HTMLButtonElement> & { variant?: keyof typeof BUTTON_STYLES; size?: keyof typeof BUTTON_SIZES }) {
  return (
    <button
      type="button"
      className={`inline-flex shrink-0 items-center justify-center gap-2 rounded-control font-[560] whitespace-nowrap
        transition-[background-color,border-color,color,opacity,transform] duration-140 ease-out active:scale-[0.98]
        disabled:pointer-events-none disabled:opacity-45 ${BUTTON_STYLES[variant]} ${BUTTON_SIZES[size]} ${className}`}
      {...props}
    />
  );
}

export function TextInput({ className = "", ...props }: ComponentProps<"input">) {
  return (
    <input
      className={`h-9 w-full min-w-0 rounded-control border border-border-strong bg-control px-3 transition-colors
        duration-140 placeholder:text-muted-foreground hover:border-muted-foreground/60 disabled:opacity-50 ${className}`}
      {...props}
    />
  );
}

/** Title, state and content of one page */
export function Page({
  title,
  description,
  badge,
  children,
}: {
  title: string;
  description: string;
  badge?: ReactNode;
  children: ReactNode;
}) {
  return (
    <div className="mx-auto w-full max-w-180 space-y-6 animate-page">
      <header className="min-h-13">
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
          <h1 className="text-[1.375rem] leading-tight font-[640] tracking-[-0.015em]">{title}</h1>
          {badge}
        </div>
        <p className="mt-1 text-muted-foreground text-pretty">{description}</p>
      </header>
      {children}
    </div>
  );
}

const TONES = {
  neutral: "bg-strong text-secondary-foreground",
  good: "bg-success/12 text-success",
  waiting: "bg-warning/14 text-warning",
  /** Another device is involved */
  live: "bg-theirs-soft text-theirs-text",
};

export function Badge({ tone, children }: { tone: keyof typeof TONES; children: ReactNode }) {
  return (
    <span
      role="status"
      className={`inline-flex min-h-6 items-center gap-1.5 rounded-full pr-2.5 pl-2.25 text-[0.8rem] font-[540]
        ${TONES[tone]}`}
    >
      <span
        aria-hidden="true"
        className={`size-1.75 rounded-full ${tone === "live" ? "bg-theirs" : "bg-current"} ${
          tone === "waiting" ? "animate-blink" : ""
        }`}
      />
      {children}
    </span>
  );
}

/** The large ID or time that a page is about */
export function Panel({ children }: { children: ReactNode }) {
  return (
    <section
      className="relative grid min-h-38 content-center justify-items-center gap-2 rounded-card border border-border
        bg-soft px-4 py-5 text-center"
    >
      {children}
    </section>
  );
}

/** The one container for settings and lists */
export function Rows({ children, label }: { children: ReactNode; label?: string }) {
  return (
    <div role={label ? "group" : undefined} aria-label={label} className="divide-y divide-border rounded-card border border-border bg-card">
      {children}
    </div>
  );
}

/** A label on the left, its control on the right. `htmlFor` makes the label a real one. */
export function Row({
  label,
  note,
  htmlFor,
  wide,
  children,
}: {
  label: ReactNode;
  note?: ReactNode;
  htmlFor?: string;
  /** The label takes the free space instead of the control */
  wide?: boolean;
  children?: ReactNode;
}) {
  const Label = htmlFor ? "label" : "div";
  return (
    <div className="flex min-h-14 items-center gap-4 py-2.25 pr-3 pl-4">
      <Label htmlFor={htmlFor} className={`min-w-0 leading-snug ${wide ? "flex-1" : "w-38 shrink-0"}`}>
        <span className="block font-[560]">{label}</span>
        {note && <span className="mt-0.5 block text-[0.82rem] leading-[1.45] text-muted-foreground">{note}</span>}
      </Label>
      {children && (
        <div className={`flex min-w-0 items-center gap-2.5 ${wide ? "shrink-0" : "flex-1"}`}>{children}</div>
      )}
    </div>
  );
}

/** For a `Row`, whose `htmlFor` has to be this `id` */
export function Switch({
  id,
  checked,
  onChange,
}: {
  id: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
}) {
  return (
    <input
      id={id}
      type="checkbox"
      role="switch"
      checked={checked}
      onChange={(e) => onChange(e.target.checked)}
      className="relative h-5.25 w-9 shrink-0 cursor-pointer appearance-none rounded-full bg-switch-off
        transition-colors duration-140 checked:bg-primary
        before:absolute before:top-0.75 before:left-0.75 before:size-3.75 before:rounded-full before:bg-white
        before:transition-transform before:duration-140 before:ease-out checked:before:translate-x-3.75
        dark:checked:before:bg-primary-foreground"
    />
  );
}

/** One of a few options, all visible */
export function Segmented<T extends string>({
  label,
  value,
  onChange,
  options,
  className = "",
}: {
  label: string;
  value: T;
  onChange: (value: T) => void;
  options: { value: T; text: ReactNode; title?: string }[];
  className?: string;
}) {
  return (
    <div role="group" aria-label={label} className={`inline-flex gap-0.5 rounded-[0.625rem] bg-strong p-0.75 ${className}`}>
      {options.map((option) => (
        <button
          key={option.value}
          type="button"
          title={option.title}
          aria-label={option.title}
          aria-pressed={option.value === value}
          onClick={() => onChange(option.value)}
          className="inline-flex h-7.5 flex-1 items-center justify-center gap-1.5 rounded-inner px-3 text-sm font-[540]
            whitespace-nowrap text-secondary-foreground transition-[background-color,color,transform] duration-140 ease-out
            hover:text-foreground active:scale-[0.98]
            aria-pressed:bg-segment aria-pressed:text-foreground aria-pressed:shadow-segment"
        >
          {option.text}
        </button>
      ))}
    </div>
  );
}

/** An ID or a code, in two groups of three so that it is easy to read out */
export function Code({ value, className = "" }: { value: string; className?: string }) {
  const text = value.replace(/\s/g, "");
  const middle = Math.ceil(text.length / 2);
  return (
    <span className={`whitespace-nowrap tabular-nums ${className}`}>
      <span className="mr-[0.32em]">{text.slice(0, middle)}</span>
      {text.slice(middle)}
    </span>
  );
}

/** Something the user should know, until it is no longer true */
export function Callout({
  tone,
  title,
  children,
}: {
  tone: "danger" | "warning" | "neutral";
  title?: string;
  children: ReactNode;
}) {
  const style = {
    danger: "border-destructive/32 bg-destructive/8",
    warning: "border-warning/34 bg-warning/8",
    neutral: "border-border bg-soft",
  }[tone];
  const titleStyle = { danger: "text-destructive", warning: "text-warning", neutral: "" }[tone];
  return (
    <div
      role={tone === "neutral" ? "status" : "alert"}
      className={`rounded-card border px-4 py-3 text-sm text-secondary-foreground wrap-anywhere animate-enter ${style}`}
    >
      {title && <strong className={`block font-semibold ${titleStyle}`}>{title}</strong>}
      {children}
    </div>
  );
}

/** Covers the window. Focus stays inside and starts at `data-autofocus`. Without `onClose` the user has to answer. */
export function Dialog({
  title,
  description,
  onClose,
  className = "w-md",
  children,
}: {
  title: string;
  description?: ReactNode;
  onClose?: () => void;
  className?: string;
  children: ReactNode;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const dialog = ref.current;
    dialog?.showModal();
    // React's autoFocus runs before the dialog is visible and has no effect
    dialog?.querySelector<HTMLElement>("[data-autofocus]")?.focus();
    return () => dialog?.close();
  }, []);
  return (
    <dialog
      ref={ref}
      aria-label={title}
      onCancel={(e) => {
        e.preventDefault();
        onClose?.();
      }}
      onMouseDown={(e) => e.target === ref.current && onClose?.()}
      className={`m-auto max-w-[calc(100vw-2rem)] rounded-dialog border border-border bg-background text-foreground
        shadow-float animate-enter ${className}`}
    >
      <div className="space-y-5 p-6">
        <div>
          <h2 className="text-lg leading-snug font-[640] tracking-[-0.01em] text-balance">{title}</h2>
          {description && <p className="mt-1 text-muted-foreground text-pretty">{description}</p>}
        </div>
        {children}
      </div>
    </dialog>
  );
}
