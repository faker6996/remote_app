import { useEffect, useState } from "react";
import {
  api,
  useBackendEvent,
  useBackendStatus,
  useStored,
  type FileOffer,
  type FileProgress,
  type LinkStatus,
  type PeerNames,
} from "./backend";
import { FileOfferDialog, RequestDialog, VerificationDialog } from "./components/dialogs";
import { HomeScreen } from "./components/HomeScreen";
import { HostSession } from "./components/HostSession";
import { Notices, useNotices } from "./components/Notices";
import { RemoteScreen } from "./components/RemoteScreen";
import { AccessPage } from "./components/AccessPage";
import { SettingsPage } from "./components/SettingsPage";
import { Shell, type PageName } from "./components/Shell";
import { defaultLanguage, setLanguage, t, tMessage, type Language } from "./i18n";
import { useTheme } from "./theme";
import { useUpdates } from "./updates";

const LOCAL_SERVER = "ws://localhost:3030";
const DEFAULT_SERVER =
  import.meta.env.VITE_SIGNALING_URL || (import.meta.env.DEV ? LOCAL_SERVER : "wss://bachtv.aistudio.com.vn/rd");

/** Version 0.3.0 stored its default, the local server, as if somebody had chosen it */
function serverFromOldVersion(): string | null {
  try {
    const url = JSON.parse(localStorage.getItem("server") ?? "null");
    return url === LOCAL_SERVER ? null : url;
  } catch {
    return null;
  }
}
/** Devices without a name; the others stay until the user removes them */
const MAX_RECENT = 5;

export default function App() {
  const { session, host, passwordEnabled, setPasswordEnabled } = useBackendStatus();
  const { notices, notify } = useNotices();
  const [language, storeLanguage] = useStored<Language>("language", defaultLanguage);
  setLanguage(language);
  const [theme, setTheme] = useTheme();
  const [page, setPage] = useState<PageName>("connect");
  // Null follows the default, which can change with a new version
  const [chosenServer, setChosenServer] = useStored("chosen-server", serverFromOldVersion());
  const serverUrl = chosenServer ?? DEFAULT_SERVER;
  const setServerUrl = (url: string) => setChosenServer(url === DEFAULT_SERVER ? null : url);
  const [sharing, setSharing] = useStored("sharing", true);
  const [keepRunning, setKeepRunning] = useStored("keep-running", false);
  const [recentPeers, setRecentPeers] = useStored<string[]>("recent-peers", []);
  const [peerNames, setPeerNames] = useStored<PeerNames>("peer-names", {});
  const [lookForUpdates, setLookForUpdates] = useStored("look-for-updates", true);
  const updates = useUpdates(lookForUpdates);
  const [link, setLink] = useState<LinkStatus | null>(null);
  const [offers, setOffers] = useState<FileOffer[]>([]); // Oldest first
  const [transfers, setTransfers] = useState<FileProgress[]>([]);

  const ready = session !== null && host !== null;
  useEffect(() => {
    if (!ready) return;
    (sharing ? api.startHost(serverUrl) : api.stopHost()).catch(console.error);
  }, [ready, sharing, serverUrl]);

  useEffect(() => {
    api.setBackground(keepRunning, t("Open Remote Desktop"), t("Quit")).catch(console.error);
  }, [keepRunning, language]);

  const connected = session?.state === "active";
  const viewedPeer = connected && session.role === "viewer" ? session.peer : null;
  useEffect(() => {
    if (!viewedPeer) return;
    setRecentPeers((peers) => {
      let unnamed = 0;
      return [viewedPeer, ...peers.filter((p) => p !== viewedPeer)].filter((p) => p in peerNames || ++unnamed <= MAX_RECENT);
    });
  }, [viewedPeer, setRecentPeers]);
  useEffect(() => {
    if (connected) return;
    setLink(null);
    setOffers([]);
    setTransfers([]);
  }, [connected]);

  const removeTransfer = (id: string) => {
    setOffers((current) => current.filter((offer) => offer.transfer_id !== id));
    setTransfers((current) => current.filter((transfer) => transfer.transfer_id !== id));
  };
  useBackendEvent<LinkStatus>("link_status", setLink);
  useBackendEvent("clipboard_synced", () => notify({ title: t("Received copied text") }, 3));
  useBackendEvent<FileOffer>("file_transfer_request", (offer) => setOffers((current) => [...current, offer]));
  useBackendEvent<FileProgress>("file_transfer_progress", (progress) =>
    setTransfers((current) => [...current.filter((t) => t.transfer_id !== progress.transfer_id), progress])
  );
  useBackendEvent<{ transfer_id: string; saved_path: string }>("file_transfer_complete", (file) => {
    removeTransfer(file.transfer_id);
    notify({ title: t("File received"), text: file.saved_path });
  });
  useBackendEvent<{ transfer_id: string; file_name: string; reason: string }>("file_transfer_failed", (file) => {
    removeTransfer(file.transfer_id);
    notify({ title: t("File not received"), text: `${file.file_name}: ${tMessage(file.reason)}`, isError: true });
  });

  const sendFile = async () => {
    try {
      if (await api.sendFile()) notify({ title: t("File sent") });
    } catch (error) {
      notify({ title: t("File not sent"), text: tMessage(error), isError: true });
    } finally {
      setTransfers((current) => current.filter((transfer) => !transfer.is_sender));
    }
  };
  const answerOffer = async (offer: FileOffer, accepted: boolean) => {
    setOffers((current) => current.filter((other) => other !== offer));
    try {
      await api.respondToFile(offer.transfer_id, accepted);
    } catch (error) {
      notify({ title: t("File not received"), text: `${offer.file_name}: ${tMessage(error)}`, isError: true });
    }
  };
  /** Without a name if it is empty */
  const renamePeer = (peer: string, name: string) =>
    setPeerNames(({ [peer]: _, ...others }) => (name ? { ...others, [peer]: name } : others));
  const forgetPeer = (peer: string) => {
    setRecentPeers((peers) => peers.filter((p) => p !== peer));
    renamePeer(peer, "");
  };
  const connect = async (peer: string, password: string) => {
    try {
      await api.connect(serverUrl, peer, password);
    } catch (error) {
      notify({ title: t("Cannot connect"), text: tMessage(error), isError: true });
    }
  };

  if (!ready) return null;
  const inSession = session.state === "active" || session.state === "reconnecting";
  // Someone at the door does not close the page behind the question
  const busy = inSession || session.state === "connecting" || session.state === "verifying";
  return (
    <div className="h-screen select-none">
      {inSession && session.role === "viewer" ? (
        <RemoteScreen
          session={session}
          name={peerNames[session.peer]}
          link={link}
          onSendFile={sendFile}
          onNotice={(text) => notify({ title: t("Switched to JPEG video"), text }, 8)}
        />
      ) : (
        <Shell page={busy ? "connect" : page} onPage={setPage} live={busy} locked={busy} updates={updates}>
          {inSession ? (
            <HostSession session={session} link={link} onSendFile={sendFile} />
          ) : page === "connect" || busy ? (
            <HomeScreen
              session={session}
              host={host}
              sharing={sharing}
              recentPeers={recentPeers}
              peerNames={peerNames}
              onRename={renamePeer}
              onForget={forgetPeer}
              onConnect={connect}
            />
          ) : page === "access" ? (
            <AccessPage
              sharing={sharing}
              onSharing={setSharing}
              passwordEnabled={passwordEnabled}
              onPasswordEnabled={setPasswordEnabled}
            />
          ) : (
            <SettingsPage
              language={language}
              onLanguage={storeLanguage}
              theme={theme}
              onTheme={setTheme}
              keepRunning={keepRunning}
              onKeepRunning={setKeepRunning}
              serverUrl={serverUrl}
              onServerUrl={setServerUrl}
              serverError={host.error}
              updates={updates}
              lookForUpdates={lookForUpdates}
              onLookForUpdates={setLookForUpdates}
            />
          )}
        </Shell>
      )}
      {session.state === "requested" && <RequestDialog key={session.code} code={session.code} />}
      {session.state === "verifying" && <VerificationDialog peer={peerNames[session.peer] ?? session.peer} code={session.code} />}
      {offers.length > 0 && (
        <FileOfferDialog
          key={offers[0].transfer_id}
          offer={offers[0]}
          onAnswer={(accepted) => answerOffer(offers[0], accepted)}
        />
      )}
      <Notices notices={notices} transfers={transfers} />
    </div>
  );
}
