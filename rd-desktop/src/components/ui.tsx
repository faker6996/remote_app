import { useEffect, useRef, type ButtonHTMLAttributes, type InputHTMLAttributes, type ReactNode } from "react";

const FOCUS = "focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring";

const BUTTON_STYLES = {
  primary: "bg-primary hover:bg-primary/90 text-primary-foreground",
  success: "bg-success hover:bg-success/90 text-success-foreground",
  destructive: "bg-destructive/10 hover:bg-destructive text-destructive hover:text-destructive-foreground",
  outline: "bg-background hover:bg-muted border border-border text-foreground",
};

export function Button({
  variant = "outline",
  className = "",
  ...props
}: ButtonHTMLAttributes<HTMLButtonElement> & { variant?: keyof typeof BUTTON_STYLES }) {
  return (
    <button
      type="button"
      className={`inline-flex items-center justify-center gap-2 rounded-lg px-4 h-10 text-sm font-medium transition-colors
        disabled:opacity-50 disabled:pointer-events-none ${FOCUS} ${BUTTON_STYLES[variant]} ${className}`}
      {...props}
    />
  );
}

export function TextInput({ className = "", ...props }: InputHTMLAttributes<HTMLInputElement>) {
  return (
    <input
      className={`h-10 w-full min-w-0 rounded-lg border border-input bg-background px-3 text-sm
        placeholder:text-muted-foreground disabled:opacity-50 ${FOCUS} ${className}`}
      {...props}
    />
  );
}

export function Card({ title, icon, children }: { title: string; icon: ReactNode; children: ReactNode }) {
  return (
    <section className="rounded-2xl border border-border bg-card p-6 space-y-5 shadow-sm">
      <h2 className="flex items-center gap-2 text-base! font-semibold">
        <span className="text-primary">{icon}</span>
        {title}
      </h2>
      {children}
    </section>
  );
}

/** Covers the window until the user decides. Focus stays inside. */
export function Dialog({ title, icon, children }: { title: string; icon: ReactNode; children: ReactNode }) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const dialog = ref.current;
    dialog?.showModal();
    return () => dialog?.close();
  }, []);
  return (
    <dialog
      ref={ref}
      aria-label={title}
      // Escape would close it without an answer
      onCancel={(e) => e.preventDefault()}
      className="m-auto w-md max-w-[calc(100vw-2rem)] rounded-2xl border border-border bg-card text-foreground p-6
        shadow-xl backdrop:bg-black/60"
    >
      <div className="space-y-5">
        <h2 className="flex items-center gap-3 text-lg! font-semibold">
          <span className="size-10 rounded-xl bg-primary/15 text-primary flex items-center justify-center shrink-0">
            {icon}
          </span>
          {title}
        </h2>
        {children}
      </div>
    </dialog>
  );
}
