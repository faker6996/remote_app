//! Two real peers on this machine, with a minimal signaling server in between.

mod common;

use std::time::Duration;

use common::{connect, signaling_server};
use rd_core::{Channel, CodecType, ProtocolMessage, TransportError};
use rd_transport::HostListener;
use tokio::time::timeout;

fn video(sequence: u64, size: usize) -> ProtocolMessage {
    let data = (0..size).map(|i| (i as u64 * 31 + sequence) as u8).collect();
    ProtocolMessage::ScreenFrame { sequence, width: 1, height: 1, codec: CodecType::Jpeg, data }
}

#[tokio::test(flavor = "multi_thread")]
async fn messages_arrive_complete_and_on_their_channel() {
    let url = signaling_server().await;
    let mut listener = HostListener::register(&url, "HOST", "token").await.unwrap();
    let (host, viewer) = connect(&url, &mut listener, "VIEWER").await;
    assert_eq!(host.channel_binding(), viewer.channel_binding());
    assert_eq!((host.remote_peer_id(), viewer.remote_peer_id()), ("VIEWER", "HOST"));

    // Large messages from several senders at once
    let senders: Vec<_> = (0..4u64)
        .map(|i| {
            let host = host.clone();
            tokio::spawn(async move { host.send_msg(&video(i, 700_000)).await.unwrap() })
        })
        .collect();
    // A small message is not held up by them
    host.send_msg(&ProtocolMessage::Ping { nonce: 7 }).await.unwrap();
    assert_eq!(viewer.recv(Channel::Control).await.unwrap(), ProtocolMessage::Ping { nonce: 7 });
    let mut sequences = Vec::new();
    for _ in 0..4 {
        let message = viewer.recv(Channel::Video).await.unwrap();
        let ProtocolMessage::ScreenFrame { sequence, .. } = message else { panic!("{message:?}") };
        assert!(message == video(sequence, 700_000));
        sequences.push(sequence);
    }
    sequences.sort();
    assert_eq!(sequences, [0, 1, 2, 3]);
    for sender in senders {
        sender.await.unwrap();
    }

    let audio = ProtocolMessage::AudioFrame { sample_rate: 48000, channels: 2, data: vec![1; 4800] };
    viewer.send_msg(&audio).await.unwrap();
    assert_eq!(host.recv(Channel::Audio).await.unwrap(), audio);
    let chunk = ProtocolMessage::FileChunk { transfer_id: "1".into(), data: vec![9; 32_000] };
    viewer.send_msg(&chunk).await.unwrap();
    assert_eq!(host.recv(Channel::Files).await.unwrap(), chunk);
    let huge = ProtocolMessage::ClipboardSync { text: "x".repeat(3_000_000) };
    assert!(matches!(viewer.send_msg(&huge).await, Err(TransportError::SendFailed(_))));

    // The queue drains, and the last message arrives before the connection closes
    let end = ProtocolMessage::SessionEnd { reason: "bye".into() };
    viewer.send_msg(&end).await.unwrap();
    viewer.close_after_flush().await;
    assert_eq!(host.recv(Channel::Control).await.unwrap(), end);
    let closed = timeout(Duration::from_secs(5), host.recv(Channel::Video)).await.expect("notices the end");
    assert!(matches!(closed, Err(TransportError::Closed)));
    host.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn connections_leave_nothing_behind() {
    let url = signaling_server().await;
    let mut listener = HostListener::register(&url, "HOST", "token").await.unwrap();
    let tasks = || tokio::runtime::Handle::current().metrics().num_alive_tasks();
    let sockets = || std::fs::read_dir("/proc/self/fd").map_or(0, |fds| fds.count());
    // The first connection sets up things that stay
    let mut before = (0, 0);
    for round in 0..8 {
        let (host, viewer) = connect(&url, &mut listener, &format!("VIEWER{round}")).await;
        host.send_msg(&ProtocolMessage::Ping { nonce: 1 }).await.unwrap();
        viewer.recv(Channel::Control).await.unwrap();
        host.close().await;
        viewer.close().await;
        drop((host, viewer));
        if round == 0 {
            tokio::time::sleep(Duration::from_secs(2)).await;
            before = (tasks(), sockets());
        }
    }
    // Some tasks need a moment to notice
    let mut after = (0, 0);
    for _ in 0..40 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        after = (tasks(), sockets());
        if after.0 <= before.0 && after.1 <= before.1 {
            return;
        }
    }
    panic!("tasks and open files grew from {before:?} to {after:?}");
}
