# Protocol

Version 4 (`PROTOCOL_VERSION` in [protocol.rs](../crates/rd-core/src/domain/protocol.rs)). The code is the reference for the fields of each message; this page explains how they are used.

## Signaling

JSON text messages over a WebSocket at `/ws`. `type` names the message.

| Message | Direction | Meaning |
|---|---|---|
| `Register` `peer_id`, `token` | to server | First message, within 10 seconds. The secret `token` lets the same device take its ID back after losing the connection. |
| `Registered` `peer_id`, `ice_servers` | to device | STUN and TURN servers, with credentials that are valid for 24 hours |
| `Offer` `peer_id`, `sdp` | both | `peer_id` is the target on the way in and the sender on the way out. The server adds `ice_servers` for the recipient. |
| `Answer` `peer_id`, `sdp` | both | |
| `IceCandidate` `peer_id`, `candidate`, `sdp_mid`, `sdp_mline_index` | both | |
| `Error` `code`, `message` | to device | `IdTaken`, `PeerNotFound`, `TooManyRequests` or `Other` |

The server fills in the sender itself, so a device cannot pretend to be another one. It sends a WebSocket ping every 20 seconds and drops a device after 60 seconds of silence. A message may have 64 KB.

`GET /health` answers `ok`. `GET /metrics` has figures for Prometheus and must not be public.

## Connection

One WebRTC connection with four data channels:

| Channel | Content | Delivery | Largest message |
|---|---|---|---|
| `control` | Session, input, clipboard, pointer | Reliable, in order | 2 MB |
| `video` | Pictures | Reliable, in order | 64 MB |
| `audio` | Microphone | May be lost | 60 KB |
| `files` | Files | Reliable, in order | 60 KB |

A message is a `ProtocolMessage` in [postcard](https://postcard.jamesmunns.com/) format. It is split into packets of at most 16,000 bytes (the receiver accepts up to 64 KB), each after one byte that says whether more follows (0) or not (1). Every message belongs to one channel and is ignored on the others.

The channels take turns after each packet, so input does not wait behind a file or a picture.

Video is reliable because the host does not queue pictures: it skips them while the send queue is not empty.

## Session

Both sides first send `Hello`. If the versions differ, the session ends with an explanation. The layout of `Hello` must never change.

Then the viewer starts one of these:

**Password**
```
viewer                          host
PasswordStart      ──────────►
                   ◄──────────  PasswordChallenge
PasswordFinish     ──────────►
                   ◄──────────  SessionStarted, or SessionEnd
```

**Confirmation by the host**
```
VerifyCommit       ──────────►       hash of the viewer's random number
                   ◄──────────  VerifyNonce
VerifyNonce        ──────────►       both sides now show the same 6 digits
                   ◄──────────  SessionStarted, or SessionEnd
```
The viewer commits to its number before it sees the one of the host. An attacker in the middle can therefore not search for numbers that give both sides the same code.

**Return after a lost connection**
```
Resume             ──────────►       proof made with the key of the session
                   ◄──────────  ResumeAccepted with the proof of the host
                   ◄──────────  SessionStarted with a new key
```

All proofs include the fingerprints of both DTLS certificates.

`SessionStarted` contains the permissions. `SessionEnd` with a reason ends the session from either side.

### Heartbeat

Both sides send `Ping` every second and answer with `Pong`, which also measures the delay. After 3 seconds of silence the user sees a warning, after 8 seconds the connection counts as lost.

### Video

- `DisplayList` tells the viewer which monitors there are; `SelectDisplay` changes the one that is shown.
- `ScreenFrame` is a whole picture (H.264 or JPEG), `ScreenTile` a part of it (JPEG). Tiles can also follow H.264 frames and are drawn over them, in the order in which they were sent.
- `SelectCodec` chooses the codec. The next frame is complete, so it also restarts a broken stream.
- `SetQuality` balances sharpness and speed.
- `CursorShape` and `CursorPosition` come from systems that capture the screen without the pointer.

### Input

`InputEvent` contains positions on the shown monitor, mouse buttons, scrolling (120 is one notch, positive is right and down) and keys as evdev codes. These name the physical key, so the keyboard layout of the host applies.

While something is pressed, the viewer keeps sending. The host releases everything after 3 seconds of silence.

### Files

1. `FileTransferRequest` with name and size.
2. `FileTransferResponse` once the recipient has decided.
3. `FileChunk` with up to 32,000 bytes each.
4. `FileTransferComplete`. The recipient returns it when the file is on disk.

`FileTransferResponse` with `accepted: false` stops a transfer at any time. A transfer that is interrupted has to start again.

## Changing the protocol

- Raise `PROTOCOL_VERSION` when an existing message changes. Devices with different versions refuse each other.
- Postcard numbers the variants by position: add new ones at the end.
- The signaling messages exist twice, in `rd-transport/src/signaling.rs` and `rd-signaling/src/protocol.rs`. Unknown JSON fields are ignored, so new optional fields need no new version.
