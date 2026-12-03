//! Shared, validated SyncPlay wire requests with account-specific transport.
use crate::protocol::{self, Result, Session};
use serde_json::Value;

pub use bluefin_sync_play::requests::{RoomRequest, request_using};

pub async fn request(session: &Session, operation: RoomRequest) -> Result<Value> {
    let session = session.clone();
    request_using(operation, &mut move |method, path, body| {
        let session = session.clone();
        Box::pin(async move {
            protocol::request(&session.base, &session.token, method, &path, &[], body).await
        })
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn universal_client_accepts_shared_queue_operations() {
        let request: RoomRequest = serde_json::from_value(serde_json::json!({
            "kind": "createQueue",
            "name": "Listening room",
            "items": ["00000000-0000-0000-0000-000000000001"],
            "index": 0,
            "positionTicks": 0
        }))
        .expect("shared queue request");
        assert!(matches!(request, RoomRequest::CreateQueue { index: 0, .. }));
        let request: RoomRequest = serde_json::from_value(serde_json::json!({
            "kind": "queueControl",
            "group": "00000000-0000-0000-0000-000000000001",
            "expected": {
                "Revision": "00000000-0000-0000-0000-000000000002",
                "PlaybackId": "00000000-0000-0000-0000-000000000003",
                "PlaylistItemId": null
            },
            "command": {"Kind": "Clear"}
        }))
        .expect("shared queue control");
        assert!(matches!(request, RoomRequest::QueueControl { .. }));
    }
}
