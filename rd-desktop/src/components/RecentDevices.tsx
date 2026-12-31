import { useEffect, useRef, useState } from "react";
import { IconPencil, IconX } from "@tabler/icons-react";
import type { PeerNames } from "../backend";
import { t } from "../i18n";
import { Button, Code, Rows, TextInput } from "./ui";

interface Props {
  peers: string[];
  names: PeerNames;
  onUse: (peer: string) => void;
  onRename: (peer: string, name: string) => void;
  onForget: (peer: string) => void;
}

/** Devices this one was connected to. They can have a name, as an ID is hard to remember. */
export function RecentDevices({ peers, names, onUse, onRename, onForget }: Props) {
  const [renaming, setRenaming] = useState<string | null>(null);
  return (
    <section className="space-y-3">
      <h2 className="font-[620] leading-tight">{t("Recent devices")}</h2>
      <Rows>
        {peers.map((id) =>
          id === renaming ? (
            <NameForm
              key={id}
              id={id}
              name={names[id] ?? ""}
              onDone={(name) => {
                if (name !== null) onRename(id, name);
                setRenaming(null);
              }}
            />
          ) : (
            <div key={id} className="flex h-12 items-center gap-1.5 pr-2 pl-4">
              <span className="flex min-w-0 flex-1 items-baseline gap-2.5">
                {names[id] && <span className="truncate font-[560]">{names[id]}</span>}
                <Code value={id} className={names[id] ? "text-sm text-muted-foreground" : "font-[560]"} />
              </span>
              <Button variant="ghost" size="sm" onClick={() => onUse(id)}>
                {t("Use this ID")}
              </Button>
              <Button
                variant="ghost"
                size="icon"
                aria-label={t("Name {0}", names[id] ?? id)}
                title={names[id] ? t("Change the name") : t("Give it a name")}
                onClick={() => setRenaming(id)}
              >
                <IconPencil className="size-4" stroke={1.75} aria-hidden="true" />
              </Button>
              <Button
                variant="ghost"
                size="icon"
                aria-label={t("Remove {0} from the list", names[id] ?? id)}
                title={t("Remove from the list")}
                onClick={() => onForget(id)}
              >
                <IconX className="size-4" stroke={1.75} aria-hidden="true" />
              </Button>
            </div>
          ),
        )}
      </Rows>
    </section>
  );
}

/** `onDone` gets null if nothing should change */
function NameForm({ id, name, onDone }: { id: string; name: string; onDone: (name: string | null) => void }) {
  const [draft, setDraft] = useState(name);
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => ref.current?.select(), []);
  return (
    <form
      className="flex h-12 items-center gap-2 pr-2 pl-4"
      onSubmit={(e) => {
        e.preventDefault();
        onDone(draft.trim());
      }}
      onKeyDown={(e) => e.key === "Escape" && onDone(null)}
    >
      <Code value={id} className="font-[560]" />
      <TextInput
        ref={ref}
        className="ml-1 h-8!"
        aria-label={t("Name of {0}", id)}
        placeholder={t("Name, such as “Office”")}
        maxLength={40}
        autoComplete="off"
        value={draft}
        onChange={(e) => setDraft(e.target.value)}
      />
      <Button type="submit" size="sm">
        {t("Save")}
      </Button>
      <Button variant="ghost" size="sm" onClick={() => onDone(null)}>
        {t("Cancel")}
      </Button>
    </form>
  );
}
