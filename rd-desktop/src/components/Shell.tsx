import { useEffect, useState, type ReactNode } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { IconDeviceDesktopShare, IconLock, IconSettings, type Icon } from "@tabler/icons-react";
import { t } from "../i18n";
import { Logo } from "./Logo";

export type PageName = "connect" | "access" | "settings";

const PAGES: { name: PageName; label: Parameters<typeof t>[0]; icon: Icon }[] = [
  { name: "connect", label: "Connect", icon: IconDeviceDesktopShare },
  { name: "access", label: "Access", icon: IconLock },
  { name: "settings", label: "Settings", icon: IconSettings },
];

/** The side bar and the current page */
export function Shell({
  page,
  onPage,
  live,
  locked,
  children,
}: {
  page: PageName;
  onPage: (page: PageName) => void;
  /** Another device is connected or about to be */
  live: boolean;
  /** Only the current page is available */
  locked: boolean;
  children: ReactNode;
}) {
  const [version, setVersion] = useState("");
  useEffect(() => {
    getVersion().then(setVersion).catch(console.error);
  }, []);
  return (
    <div className="grid h-full grid-cols-[13rem_minmax(0,1fr)] overflow-hidden">
      <aside className="flex min-h-0 flex-col gap-6 border-r border-border bg-sidebar px-3 pt-7 pb-4">
        <div className="flex items-center gap-2.5 px-2.5">
          <Logo className="size-6 shrink-0" />
          <strong className="text-[0.95rem] font-[640] tracking-[-0.01em]">Remote Desktop</strong>
        </div>
        <nav className="grid flex-1 content-start gap-0.5">
          {PAGES.map(({ name, label, icon: PageIcon }) => (
            <button
              key={name}
              type="button"
              disabled={locked && name !== page}
              aria-current={name === page ? "page" : undefined}
              onClick={() => onPage(name)}
              className="group flex h-9 items-center gap-2.75 rounded-control px-2.5 text-left font-[520]
                text-secondary-foreground transition-[background-color,color,opacity,transform] duration-140 ease-out
                hover:bg-soft hover:text-foreground active:scale-[0.985] disabled:pointer-events-none disabled:opacity-45
                aria-[current]:bg-strong aria-[current]:font-[580] aria-[current]:text-foreground"
            >
              <PageIcon
                className="size-4.5 shrink-0 text-muted-foreground group-aria-[current]:text-foreground"
                stroke={1.75}
                aria-hidden="true"
              />
              {t(label)}
              {live && name === "connect" && <span aria-hidden="true" className="ml-auto size-2 rounded-full bg-theirs" />}
            </button>
          ))}
        </nav>
        <p className="px-2.5 text-[0.8rem] text-muted-foreground tabular-nums">{version && `v${version}`}</p>
      </aside>
      <main className="min-w-0 overflow-x-hidden overflow-y-auto px-8 pt-7 pb-10 [scrollbar-width:thin]">{children}</main>
    </div>
  );
}
