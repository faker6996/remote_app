//! A minimal signaling server, and two peers that connect through it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use futures_util::{SinkExt, StreamExt};
use rd_transport::{HostListener, WebRTCTransport};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

type Peers = Arc<Mutex<HashMap<String, mpsc::UnboundedSender<String>>>>;

/// Passes messages on like rd-signaling, without its checks
pub async fn signaling_server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    let peers = Peers::default();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(serve(stream, peers.clone()));
        }
    });
    url
}

async fn serve(stream: tokio::net::TcpStream, peers: Peers) {
    let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    let mut me = String::new();
    loop {
        tokio::select! {
            text = rx.recv() => socket.send(Message::Text(text.unwrap().into())).await.unwrap(),
            message = socket.next() => {
                let Some(Ok(Message::Text(text))) = message else { break };
                let mut signal: serde_json::Value = serde_json::from_str(&text).unwrap();
                let peer = signal["peer_id"].as_str().unwrap().to_string();
                if signal["type"] == "Register" {
                    me = peer;
                    peers.lock().unwrap().insert(me.clone(), tx.clone());
                    let reply = serde_json::json!({ "type": "Registered", "peer_id": me });
                    socket.send(Message::Text(reply.to_string().into())).await.unwrap();
                } else {
                    signal["peer_id"] = me.clone().into();
                    if let Some(target) = peers.lock().unwrap().get(&peer) {
                        let _ = target.send(signal.to_string());
                    }
                }
            }
        }
    }
    peers.lock().unwrap().remove(&me);
}

pub async fn connect(url: &str, listener: &mut HostListener, viewer: &str) -> (WebRTCTransport, WebRTCTransport) {
    let accept = async {
        let accepting = tokio::spawn(listener.next().await.unwrap().accept());
        // Keep passing on candidates while the connection is being made
        tokio::select! {
            host = accepting => host.unwrap().unwrap(),
            _ = async { loop { let _ = listener.next().await; } } => unreachable!(),
        }
    };
    let (host, viewer) = tokio::join!(accept, WebRTCTransport::connect(url, viewer, "HOST"));
    (host, viewer.unwrap())
}
