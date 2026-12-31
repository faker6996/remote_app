import { useEffect, useId, useRef, type ButtonHTMLAttributes, type InputHTMLAttributes, type ReactNode } from "react";

const BUTTON_STYLES = {
  primary: "bg-primary text-primary-foreground hover:bg-primary/90",
  /** Everything that is neither the main action nor dangerous */
  secondary: "bg-card text-foreground border border-border hover:bg-sunken",
  /** On coloured or already bordered areas; takes the colour of the text around it */
  ghost: "text-current hover:bg-current/10",
  danger: "bg-destructive text-destructive-foreground hover:bg-destructive/90",
};
const BUTTON_SIZES = {
  md: "h-10 px-4",
  sm: "h-8 px-3 text-[0.8125rem]",
  /** Square, for an icon alone; needs an aria-label */
  icon: "size-9",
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
      className={`inline-flex shrink-0 items-center justify-center gap-2 rounded-control font-medium whitespace-nowrap
        transition-[background-color,transform] duration-150 ease-out active:scale-[0.97]
        disabled:opacity-45 disabled:pointer-events-none ${BUTTON_STYLES[variant]} ${BUTTON_SIZES[size]} ${className}`}
      {...props}
    />
  );
}

export function TextInput({ className = "", ...props }: InputHTMLAttributes<HTMLInputElement>) {
  return (
    <input
      className={`h-10 w-full min-w-0 rounded-control border border-border bg-sunken px-3
        placeholder:text-muted-foreground disabled:opacity-50 ${className}`}
      {...props}
    />
  );
}

/** A setting that takes effect at once */
export function Switch({
  checked,
  onChange,
  label,
  hint,
}: {
  checked: boolean;
  onChange: (checked: boolean) => void;
  label: ReactNode;
  hint?: ReactNode;
}) {
  const hintId = useId();
  return (
    <label className="flex items-start gap-4 cursor-pointer">
      <span className="flex-1 min-w-0">
        <span className="font-medium">{label}</span>
        {hint && (
          <span id={hintId} className="block text-muted-foreground">
            {hint}
          </span>
        )}
      </span>
      <input
        type="checkbox"
        role="switch"
        checked={checked}
        aria-describedby={hint ? hintId : undefined}
        onChange={(e) => onChange(e.target.checked)}
        className="relative mt-0.5 h-5 w-9 shrink-0 cursor-pointer appearance-none rounded-full bg-muted-foreground/45
          transition-colors duration-150 checked:bg-primary
          before:absolute before:top-0.5 before:left-0.5 before:size-4 before:rounded-full before:bg-card
          before:transition-transform before:duration-150 before:ease-out checked:before:translate-x-4"
      />
    </label>
  );
}

/** One of a few options, all visible */
export function Choice<T extends string>({
  label,
  value,
  onChange,
  options,
}: {
  label: string;
  value: T;
  onChange: (value: T) => void;
  options: Record<T, string>;
}) {
  return (
    <fieldset className="space-y-2">
      <legend className="font-medium">{label}</legend>
      <div className="flex gap-1 rounded-control border border-border bg-sunken p-1">
        {(Object.entries(options) as [T, string][]).map(([option, text]) => (
          <button
            key={option}
            type="button"
            aria-pressed={option === value}
            onClick={() => onChange(option)}
            className="flex-1 rounded-inner px-3 py-1.5 whitespace-nowrap text-muted-foreground transition-colors duration-150
              hover:text-foreground aria-pressed:bg-mine-soft aria-pressed:font-medium aria-pressed:text-foreground"
          >
            {text}
          </button>
        ))}
      </div>
    </fieldset>
  );
}

/** An ID or a code, in two groups of three so that it is easy to read out */
export function Code({ value, className = "" }: { value: string; className?: string }) {
  const text = value.replace(/\s/g, "");
  const middle = Math.ceil(text.length / 2);
  return (
    <span className={`font-mono font-semibold whitespace-nowrap ${className}`}>
      <span className="mr-[0.45em]">{text.slice(0, middle)}</span>
      {text.slice(middle)}
    </span>
  );
}

/** Covers the window. Focus stays inside and starts at `data-autofocus`. Without `onClose` the user has to answer. */
export function Dialog({
  title,
  onClose,
  className = "w-md",
  children,
}: {
  title: string;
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
      className={`m-auto max-w-[calc(100vw-2rem)] rounded-screen bg-card text-foreground shadow-float animate-enter ${className}`}
    >
      <div className="space-y-5 p-6">
        <h2 className="text-lg font-semibold text-balance">{title}</h2>
        {children}
      </div>
    </dialog>
  );
}
