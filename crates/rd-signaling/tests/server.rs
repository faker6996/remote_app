use std::net::SocketAddr;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use rd_signaling::{router, AppState, Config, ErrorCode, SignalMessage};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{client::IntoClientRequest, Message},
    MaybeTlsStream, WebSocketStream,
};

struct Client(WebSocketStream<MaybeTlsStream<TcpStream>>);

impl Client {
    async fn connect(address: SocketAddr) -> Self {
        Self::try_connect(address, "").await.unwrap()
    }

    async fn try_connect(address: SocketAddr, forwarded_for: &str) -> Result<Self, String> {
        let mut request = format!("ws://{address}/ws").into_client_request().unwrap();
        request.headers_mut().insert("x-forwarded-for", forwarded_for.parse().unwrap());
        connect_async(request).await.map(|(socket, _)| Self(socket)).map_err(|e| e.to_string())
    }

    async fn send(&mut self, msg: SignalMessage) {
        let _ = self.0.send(Message::Text(serde_json::to_string(&msg).unwrap().into())).await;
    }

    /// `None` once the server closed the connection
    async fn next(&mut self) -> Option<SignalMessage> {
        let next = async {
            loop {
                match self.0.next().await {
                    Some(Ok(Message::Text(text))) => return Some(serde_json::from_str(&text).unwrap()),
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return None,
                    Some(Ok(_)) => {}
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(5), next).await.expect("no reply")
    }

    async fn recv(&mut self) -> SignalMessage {
        self.next().await.expect("connection closed")
    }

    async fn register(&mut self, id: &str, token: &str) -> SignalMessage {
        self.send(SignalMessage::Register { peer_id: id.into(), token: token.into() }).await;
        self.recv().await
    }

    async fn offer(&mut self, target: &str) {
        self.send(SignalMessage::Offer { peer_id: target.into(), sdp: "sdp".into(), ice_servers: vec![] }).await;
    }
}

async fn serve(config: Config) -> (SocketAddr, AppState) {
    let state = AppState::new(config);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = router(state.clone()).into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (address, state)
}

async fn http_get(address: SocketAddr, path: &str) -> String {
    let mut stream = TcpStream::connect(address).await.unwrap();
    let request = format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).await.unwrap();
    reply
}

fn code(msg: &SignalMessage) -> Option<ErrorCode> {
    match msg {
        SignalMessage::Error { code, .. } => Some(*code),
        _ => None,
    }
}

#[tokio::test]
async fn online_id_cannot_be_taken_over() {
    let (address, _) = serve(Config::default()).await;
    let mut host = Client::connect(address).await;
    let mut thief = Client::connect(address).await;
    let mut viewer = Client::connect(address).await;
    assert_eq!(code(&host.register("HOST", "secret").await), None);
    for token in ["", "guess!", "secret2"] {
        assert_eq!(code(&thief.register("HOST", token).await), Some(ErrorCode::IdTaken));
    }

    // Offers still reach the real host, with the verified sender ID
    viewer.register("VIEWER", "x").await;
    viewer.offer("HOST").await;
    assert!(matches!(host.recv().await, SignalMessage::Offer { peer_id, .. } if peer_id == "VIEWER"));
}

#[tokio::test]
async fn registration_without_token_is_protected_too() {
    let (address, _) = serve(Config::default()).await;
    let mut host = Client::connect(address).await;
    let mut thief = Client::connect(address).await;
    assert_eq!(code(&host.register("HOST", "").await), None);
    assert_eq!(code(&thief.register("HOST", "").await), Some(ErrorCode::IdTaken));
    // Line breaks and the like would allow fake log entries
    assert_eq!(code(&thief.register("A\nB", "").await), Some(ErrorCode::Other));
}

#[tokio::test]
async fn owner_reclaims_id_and_old_connection_cannot_remove_it() {
    let (address, _) = serve(Config::default()).await;
    let mut old = Client::connect(address).await;
    let mut new = Client::connect(address).await;
    let mut viewer = Client::connect(address).await;
    old.register("HOST", "secret").await;
    assert_eq!(code(&new.register("HOST", "secret").await), None);
    viewer.register("VIEWER", "x").await;

    // The replaced connection can neither act as HOST nor unregister it by closing
    old.offer("VIEWER").await;
    assert_eq!(code(&old.recv().await), Some(ErrorCode::Other));
    old.0.close(None).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    viewer.offer("HOST").await;
    assert!(matches!(new.recv().await, SignalMessage::Offer { .. }));

    new.0.close(None).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    viewer.offer("HOST").await;
    assert_eq!(code(&viewer.recv().await), Some(ErrorCode::PeerNotFound));
}

#[tokio::test]
async fn offline_target_and_unregistered_sender_are_reported() {
    let (address, _) = serve(Config::default()).await;
    let mut viewer = Client::connect(address).await;
    viewer.offer("HOST").await;
    assert_eq!(code(&viewer.recv().await), Some(ErrorCode::Other));
    viewer.register("VIEWER", "x").await;
    viewer.offer("HOST").await;
    assert_eq!(code(&viewer.recv().await), Some(ErrorCode::PeerNotFound));
}

#[tokio::test]
async fn searching_for_online_devices_is_stopped() {
    let (address, _) = serve(Config::default()).await;
    let mut host = Client::connect(address).await;
    host.register("HOST", "x").await;
    let mut viewer = Client::connect(address).await;
    viewer.register("VIEWER", "x").await;
    let mut refused = false;
    for i in 0..40 {
        viewer.offer(&format!("GUESS{i}")).await;
        refused |= code(&viewer.recv().await) == Some(ErrorCode::TooManyRequests);
    }
    assert!(refused);
    // Neither a real ID nor a new connection gives a different answer
    let mut again = Client::connect(address).await;
    again.register("VIEWER2", "x").await;
    again.offer("HOST").await;
    assert_eq!(code(&again.recv().await), Some(ErrorCode::TooManyRequests));
}

#[tokio::test]
async fn connections_and_messages_are_limited() {
    let config = Config { max_connections_per_ip: 2, trust_proxy: true, ..Default::default() };
    let (address, _) = serve(config).await;
    // The first address is what the client claims, the second is what the proxy saw
    let mut first = Client::try_connect(address, "1.1.1.1, 203.0.113.1").await.unwrap();
    let _second = Client::try_connect(address, "2.2.2.2, 203.0.113.1").await.unwrap();
    assert!(Client::try_connect(address, "3.3.3.3, 203.0.113.1").await.err().unwrap().contains("429"));
    assert!(Client::try_connect(address, "203.0.113.2").await.is_ok());

    first.register("LOUD", "x").await;
    for _ in 0..300 {
        first.send(SignalMessage::Answer { peer_id: "X".into(), sdp: String::new() }).await;
    }
    assert!(first.next().await.is_none());
}

#[tokio::test]
async fn both_devices_get_turn_credentials() {
    let config = Config { turn_urls: vec!["turn:t:3478".into()], turn_secret: "s".into(), ..Default::default() };
    let (address, _) = serve(config).await;
    let mut host = Client::connect(address).await;
    host.register("HOST", "x").await;
    let mut viewer = Client::connect(address).await;
    let SignalMessage::Registered { ice_servers, .. } = viewer.register("VIEWER", "x").await else { panic!() };
    assert!(ice_servers[0].username.ends_with(":VIEWER"));
    viewer.offer("HOST").await;
    let SignalMessage::Offer { ice_servers, .. } = host.recv().await else { panic!() };
    assert!(ice_servers[0].username.ends_with(":HOST"));
}

#[tokio::test]
async fn reports_its_state_and_closes_connections_when_stopping() {
    let (address, state) = serve(Config::default()).await;
    let mut host = Client::connect(address).await;
    host.register("HOST", "x").await;
    assert!(http_get(address, "/health").await.starts_with("HTTP/1.1 200"));
    assert!(http_get(address, "/metrics").await.contains("rd_peers_online 1"));
    state.stop.cancel();
    assert!(host.next().await.is_none());
}
