//! Shared receive limits for relay and LAN hub control streams.
use axum::extract::ws::WebSocketUpgrade;

const MAX_WS_IN: usize = 64 * 1024;

pub fn bounded(ws: WebSocketUpgrade) -> WebSocketUpgrade {
    ws.max_message_size(MAX_WS_IN).max_frame_size(MAX_WS_IN)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, routing::get};
    use futures_util::SinkExt;
    use tokio::time::{Duration, timeout};
    use tokio_tungstenite::tungstenite::{
        Message,
        protocol::frame::{
            Frame,
            coding::{Data, OpCode},
        },
    };

    #[tokio::test]
    async fn property_control_stream_bounds_frames_and_reassembled_messages() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/", listener.local_addr().unwrap());
        let (tx, mut rx) = tokio::sync::mpsc::channel(1);
        let app = Router::new().route(
            "/",
            get(move |ws: WebSocketUpgrade| async move {
                bounded(ws).on_upgrade(move |mut socket| async move {
                    let result = socket
                        .recv()
                        .await
                        .unwrap()
                        .map(|msg| msg.into_data().len());
                    tx.send(result).await.unwrap();
                })
            }),
        );
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        for len in [1, 127, 128, 65535, 65536, 65537, 70000] {
            for split in [false, true] {
                let (mut socket, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
                if split {
                    let first = Frame::message(vec![0; len / 2], OpCode::Data(Data::Binary), false);
                    let last =
                        Frame::message(vec![0; len - len / 2], OpCode::Data(Data::Continue), true);
                    socket.send(Message::Frame(first)).await.unwrap();
                    socket.send(Message::Frame(last)).await.unwrap();
                } else {
                    socket
                        .send(Message::Binary(vec![0; len].into()))
                        .await
                        .unwrap();
                }
                let result = timeout(Duration::from_secs(5), rx.recv())
                    .await
                    .unwrap()
                    .unwrap();
                if len <= 65536 {
                    assert_eq!(result.unwrap(), len);
                } else {
                    assert!(result.is_err());
                }
            }
        }
    }
}
