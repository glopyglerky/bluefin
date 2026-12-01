//! SyncPlay controls for the independently authenticated player session.
//! Requests, including the post-join admission read, use the existing transport.

use alloc::{boxed::Box, format, string::String, vec::Vec};
use core::{future::Future, pin::Pin};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

type Result<T> = core::result::Result<T, String>;

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct RoomInfo {
    pub group_id: Uuid,
    pub group_name: String,
    pub state: RoomPhase,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub enum RoomPhase {
    Idle,
    Waiting,
    Paused,
    Playing,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct RoomItem {
    pub item_id: Uuid,
    pub playlist_item_id: Uuid,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Timeline {
    pub group_id: Uuid,
    pub state: RoomPhase,
    pub item: Option<RoomItem>,
    pub position_ticks: u64,
    pub anchor_time: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue: Option<RoomQueueSnapshot>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum RoomRepeat {
    RepeatNone,
    RepeatAll,
    RepeatOne,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum RoomShuffle {
    Sorted,
    Shuffle,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct RoomQueueSnapshot {
    pub version: u32,
    pub revision: Uuid,
    pub playback_id: Uuid,
    pub playlist: Vec<RoomItem>,
    pub playing_item_index: i32,
    pub repeat_mode: RoomRepeat,
    pub shuffle_mode: RoomShuffle,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase", deny_unknown_fields)]
pub struct RoomQueueExpectation {
    pub revision: Uuid,
    pub playback_id: Uuid,
    pub playlist_item_id: Option<Uuid>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(
    tag = "Kind",
    rename_all = "PascalCase",
    rename_all_fields = "PascalCase",
    deny_unknown_fields
)]
pub enum RoomQueueCommand {
    Replace {
        items: Vec<Uuid>,
        index: u32,
        position_ticks: i64,
        repeat_mode: Option<RoomRepeat>,
        shuffle_mode: Option<RoomShuffle>,
    },
    Enqueue {
        items: Vec<Uuid>,
        next: bool,
    },
    Select {
        playlist_item_id: Uuid,
    },
    Move {
        playlist_item_id: Uuid,
        index: u32,
    },
    Remove {
        playlist_item_ids: Vec<Uuid>,
    },
    Reorder {
        playlist_item_ids: Vec<Uuid>,
    },
    Clear,
    Next,
    Previous,
    Ended,
    Ready {
        position_ticks: i64,
        when: String,
        playing: bool,
    },
    Buffering {
        position_ticks: i64,
        when: String,
        playing: bool,
    },
    Repeat {
        mode: RoomRepeat,
    },
    Shuffle {
        mode: RoomShuffle,
    },
    Seek {
        position_ticks: i64,
    },
    Pause,
    Resume,
}

fn valid_items(items: &[Uuid]) -> bool {
    !items.is_empty() && items.len() <= 500 && items.iter().all(|id| !id.is_nil())
}
fn validate_queue_command(
    expected: &RoomQueueExpectation,
    command: &RoomQueueCommand,
) -> Result<()> {
    let valid = !expected.revision.is_nil()
        && !expected.playback_id.is_nil()
        && expected.playlist_item_id.is_none_or(|id| !id.is_nil())
        && match command {
            RoomQueueCommand::Replace {
                items,
                index,
                position_ticks,
                ..
            } => valid_items(items) && (*index as usize) < items.len() && *position_ticks >= 0,
            RoomQueueCommand::Enqueue { items, .. } => valid_items(items),
            RoomQueueCommand::Remove { playlist_item_ids } => valid_items(playlist_item_ids),
            RoomQueueCommand::Reorder { playlist_item_ids } => {
                valid_items(playlist_item_ids)
                    && playlist_item_ids
                        .iter()
                        .collect::<alloc::collections::BTreeSet<_>>()
                        .len()
                        == playlist_item_ids.len()
            }
            RoomQueueCommand::Select { playlist_item_id } => !playlist_item_id.is_nil(),
            RoomQueueCommand::Move {
                playlist_item_id,
                index,
            } => !playlist_item_id.is_nil() && *index < 500,
            RoomQueueCommand::Ready {
                position_ticks,
                when,
                ..
            }
            | RoomQueueCommand::Buffering {
                position_ticks,
                when,
                ..
            } => {
                expected.playlist_item_id.is_some()
                    && *position_ticks >= 0
                    && (20..=40).contains(&when.len())
                    && when.is_ascii()
            }
            RoomQueueCommand::Seek { position_ticks } => {
                expected.playlist_item_id.is_some() && *position_ticks >= 0
            }
            RoomQueueCommand::Next | RoomQueueCommand::Previous | RoomQueueCommand::Ended => {
                expected.playlist_item_id.is_some()
            }
            _ => true,
        };
    if valid {
        Ok(())
    } else {
        Err("Invalid room queue command.".into())
    }
}

fn queue_expectation(timeline: &Timeline) -> Result<RoomQueueExpectation> {
    let queue = timeline
        .queue
        .as_ref()
        .ok_or("This server does not support listening queues.")?;
    Ok(RoomQueueExpectation {
        revision: queue.revision,
        playback_id: queue.playback_id,
        playlist_item_id: timeline.item.as_ref().map(|item| item.playlist_item_id),
    })
}

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum RoomRequest {
    List,
    Current,
    Clock,
    CreateQueue {
        name: String,
        items: Vec<Uuid>,
        index: u32,
        position_ticks: u64,
    },
    QueueControl {
        group: Uuid,
        expected: RoomQueueExpectation,
        command: RoomQueueCommand,
    },
    Create {
        name: String,
        item: Uuid,
        position_ticks: u64,
    },
    Join {
        group: Uuid,
    },
    Leave {
        group: Uuid,
    },
    Pause {
        group: Uuid,
    },
    Resume {
        group: Uuid,
    },
    Seek {
        group: Uuid,
        position_ticks: u64,
    },
    Ready {
        group: Uuid,
        playlist_item: Uuid,
        position_ticks: u64,
        when: String,
        playing: bool,
    },
    Buffering {
        group: Uuid,
        playlist_item: Uuid,
        position_ticks: u64,
        when: String,
        playing: bool,
    },
}

pub type Requester<'a> = dyn FnMut(&'static str, String, Option<Value>) -> Pin<Box<dyn Future<Output = Result<Value>>>>
    + 'a;

async fn current(send: &mut Requester<'_>) -> Result<Option<Timeline>> {
    let value = send("GET", "Bluefin/SyncPlay/Current".into(), None).await?;
    let state: Option<Timeline> =
        serde_json::from_value(value).map_err(|_| "Invalid room timeline.")?;
    if let Some(timeline) = &state
        && (timeline.group_id.is_nil()
            || timeline.anchor_time.len() > 40
            || timeline
                .item
                .as_ref()
                .is_some_and(|item| item.item_id.is_nil() || item.playlist_item_id.is_nil()))
    {
        return Err("Invalid room timeline.".into());
    }
    if let Some(timeline) = &state
        && let Some(queue) = &timeline.queue
    {
        let current = usize::try_from(queue.playing_item_index)
            .ok()
            .and_then(|index| queue.playlist.get(index));
        let mut ids = alloc::collections::BTreeSet::new();
        if queue.version != 1
            || queue.revision.is_nil()
            || queue.playback_id.is_nil()
            || queue.playlist.len() > 500
            || queue.playing_item_index < -1
            || current != timeline.item.as_ref()
            || queue.playing_item_index >= 0 && current.is_none()
            || queue.playlist.iter().any(|item| {
                item.item_id.is_nil()
                    || item.playlist_item_id.is_nil()
                    || !ids.insert(item.playlist_item_id)
            })
        {
            return Err("Invalid room queue snapshot.".into());
        }
    }
    Ok(state)
}

async fn joined(send: &mut Requester<'_>, group: Uuid) -> Result<Timeline> {
    // Join can return 204 and still withhold admission when the server denies
    // library access. Only the caller's own joined-session timeline proves it.
    current(send)
        .await?
        .filter(|room| room.group_id == group)
        .ok_or_else(|| "This account could not join the room.".into())
}

fn tick_range(ticks: u64) -> Result<u64> {
    if ticks > i64::MAX as u64 {
        return Err("Playback position is out of range.".into());
    }
    Ok(ticks)
}

async fn post(send: &mut Requester<'_>, resource: &str, body: Option<Value>) -> Result<Value> {
    send("POST", format!("SyncPlay/{resource}"), body).await
}

async fn post_control(
    send: &mut Requester<'_>,
    group: Uuid,
    action: &str,
    data: Option<Value>,
) -> Result<Value> {
    if group.is_nil() {
        return Err("Invalid room code.".into());
    }
    let mut body = json!({ "Action": action });
    if let Some(data) = data {
        body["Data"] = data;
    }
    send(
        "POST",
        format!("Bluefin/SyncPlay/{group}/Control"),
        Some(body),
    )
    .await
}

async fn report(
    send: &mut Requester<'_>,
    ready: bool,
    group: Uuid,
    playlist_item: Uuid,
    position_ticks: u64,
    when: String,
    playing: bool,
) -> Result<Value> {
    if playlist_item.is_nil() || !(20..=40).contains(&when.len()) || !when.is_ascii() {
        return Err("Invalid room playback observation.".into());
    }
    let resource = if ready { "Ready" } else { "Buffering" };
    let body = json!({
        "PlaylistItemId": playlist_item,
        "PositionTicks": tick_range(position_ticks)?,
        "When": when,
        "IsPlaying": playing,
    });
    post_control(send, group, resource, Some(body)).await
}

pub async fn request_using(operation: RoomRequest, send: &mut Requester<'_>) -> Result<Value> {
    match operation {
        RoomRequest::List => {
            let result = send("GET", "SyncPlay/List".into(), None).await?;
            let rooms: Vec<RoomInfo> =
                serde_json::from_value(result).map_err(|_| "Invalid room list.")?;
            if rooms.len() > 200
                || rooms
                    .iter()
                    .any(|room| room.group_id.is_nil() || room.group_name.len() > 800)
            {
                return Err("Invalid room list.".into());
            }
            Ok(json!(rooms))
        }
        RoomRequest::Current => Ok(json!(current(send).await?)),
        RoomRequest::Clock => send("GET", "GetUtcTime".into(), None).await,
        RoomRequest::Join { group } => {
            if group.is_nil() {
                return Err("Invalid room code.".into());
            }
            post(send, "Join", Some(json!({ "GroupId": group }))).await?;
            Ok(json!(joined(send, group).await?))
        }
        RoomRequest::QueueControl {
            group,
            expected,
            command,
        } => {
            validate_queue_command(&expected, &command)?;
            post_control(
                send,
                group,
                "QueueControl",
                Some(json!({
                    "Expected": expected, "Command": command
                })),
            )
            .await
        }
        RoomRequest::CreateQueue {
            name,
            items,
            index,
            position_ticks,
        } => {
            let name = name.trim();
            if name.is_empty()
                || name.encode_utf16().count() > 200
                || !valid_items(&items)
                || index as usize >= items.len()
            {
                return Err("Choose a library music queue and enter a room name.".into());
            }
            let ticks = tick_range(position_ticks)? as i64;
            let reply = post(send, "New", Some(json!({ "GroupName": name }))).await?;
            let group: RoomInfo =
                serde_json::from_value(reply).map_err(|_| "Invalid room response.")?;
            let before = joined(send, group.group_id).await?;
            let expected = queue_expectation(&before)?;
            post_control(send, group.group_id, "QueueControl", Some(json!({
                "Expected": expected,
                "Command": RoomQueueCommand::Replace { items: items.clone(), index, position_ticks: ticks, repeat_mode: None, shuffle_mode: None }
            }))).await?;
            let room = joined(send, group.group_id).await?;
            let queue = room
                .queue
                .as_ref()
                .ok_or("This server does not support listening queues.")?;
            if queue.playing_item_index != index as i32
                || queue
                    .playlist
                    .iter()
                    .map(|item| item.item_id)
                    .collect::<Vec<_>>()
                    != items
            {
                return Err("The server did not admit the complete music queue.".into());
            }
            Ok(json!(room))
        }
        RoomRequest::Create {
            name,
            item,
            position_ticks,
        } => {
            let group_name = name.trim();
            if group_name.is_empty() || group_name.encode_utf16().count() > 200 || item.is_nil() {
                return Err("Choose an authorized item and enter a room name.".into());
            }
            let position = tick_range(position_ticks)?;
            let reply = post(send, "New", Some(json!({ "GroupName": group_name }))).await?;
            let group: RoomInfo =
                serde_json::from_value(reply).map_err(|_| "Invalid room response.")?;
            let _ = joined(send, group.group_id).await?;
            post_control(
                send,
                group.group_id,
                "SetNewQueue",
                Some(json!({
                    "PlayingQueue": [item],
                    "PlayingItemPosition": 0,
                    "StartPositionTicks": position,
                })),
            )
            .await?;
            let room = joined(send, group.group_id).await?;
            if room
                .item
                .as_ref()
                .is_none_or(|current| current.item_id != item)
            {
                return Err("The server did not admit this item to the room.".into());
            }
            Ok(json!(room))
        }
        RoomRequest::Pause { group } => post_control(send, group, "Pause", None).await,
        RoomRequest::Resume { group } => post_control(send, group, "Unpause", None).await,
        RoomRequest::Leave { group } => post_control(send, group, "Leave", None).await,
        RoomRequest::Seek {
            group,
            position_ticks,
        } => {
            let body = json!({ "PositionTicks": tick_range(position_ticks)? });
            post_control(send, group, "Seek", Some(body)).await
        }
        RoomRequest::Ready {
            group,
            playlist_item,
            position_ticks,
            when,
            playing,
        } => {
            report(
                send,
                true,
                group,
                playlist_item,
                position_ticks,
                when,
                playing,
            )
            .await
        }
        RoomRequest::Buffering {
            group,
            playlist_item,
            position_ticks,
            when,
            playing,
        } => {
            report(
                send,
                false,
                group,
                playlist_item,
                position_ticks,
                when,
                playing,
            )
            .await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use core::{
        future::ready,
        task::{Context, Poll, Waker},
    };

    type Exchange = (&'static str, String, Option<Value>, Result<Value>);

    fn run(operation: RoomRequest, exchanges: Vec<Exchange>) -> Result<Value> {
        let mut exchanges = exchanges.into_iter();
        let result = {
            let mut send = |method: &'static str, path: String, body: Option<Value>| {
                let (expected_method, expected_path, expected_body, reply) =
                    exchanges.next().expect("Unexpected room request");
                assert_eq!(
                    (method, path, body),
                    (expected_method, expected_path, expected_body)
                );
                Box::pin(ready(reply)) as Pin<Box<dyn Future<Output = Result<Value>>>>
            };
            let mut future = Box::pin(request_using(operation, &mut send));
            match future
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
            {
                Poll::Ready(value) => value,
                Poll::Pending => panic!("Unexpected deferred callback"),
            }
        };
        assert!(
            exchanges.next().is_none(),
            "Expected room request was not sent"
        );
        result
    }

    fn timeline(group: Uuid, item: Option<Uuid>) -> Value {
        json!({
            "GroupId": group, "State": "Idle", "PositionTicks": 0,
            "AnchorTime": "2026-11-27T00:00:00Z",
            "Item": item.map(|id| json!({
                "ItemId": id, "PlaylistItemId": Uuid::from_u128(4),
            })),
        })
    }

    #[test]
    fn join_requires_admission_to_the_requested_room() {
        let group = Uuid::from_u128(1);
        for value in [Value::Null, timeline(Uuid::from_u128(2), None)] {
            let exchanges = vec![
                (
                    "POST",
                    "SyncPlay/Join".into(),
                    Some(json!({"GroupId": group})),
                    Ok(Value::Null),
                ),
                ("GET", "Bluefin/SyncPlay/Current".into(), None, Ok(value)),
            ];
            assert!(run(RoomRequest::Join { group }, exchanges).is_err());
        }
    }

    #[test]
    fn create_requires_the_exact_authorized_item() {
        let group = Uuid::from_u128(1);
        let item = Uuid::from_u128(2);
        for approved in [item, Uuid::from_u128(3)] {
            let created = json!({"GroupId": group, "GroupName": "Room", "State": "Idle"});
            let exchanges = vec![
                (
                    "POST",
                    "SyncPlay/New".into(),
                    Some(json!({"GroupName":"Room"})),
                    Ok(created),
                ),
                (
                    "GET",
                    "Bluefin/SyncPlay/Current".into(),
                    None,
                    Ok(timeline(group, None)),
                ),
                (
                    "POST",
                    format!("Bluefin/SyncPlay/{group}/Control"),
                    Some(json!({
                        "Action":"SetNewQueue",
                        "Data":{"PlayingQueue":[item],"PlayingItemPosition":0,"StartPositionTicks":0},
                    })),
                    Ok(Value::Null),
                ),
                (
                    "GET",
                    "Bluefin/SyncPlay/Current".into(),
                    None,
                    Ok(timeline(group, Some(approved))),
                ),
            ];
            let command = RoomRequest::Create {
                name: "Room".into(),
                item,
                position_ticks: 0,
            };
            assert_eq!(run(command, exchanges).is_ok(), approved == item);
        }
    }

    #[test]
    fn scoped_commands_preserve_a_stale_membership_denial() {
        let group = Uuid::from_u128(1);
        for (command, action) in [
            (RoomRequest::Pause { group }, "Pause"),
            (RoomRequest::Leave { group }, "Leave"),
        ] {
            let exchanges = vec![(
                "POST",
                format!("Bluefin/SyncPlay/{group}/Control"),
                Some(json!({"Action":action})),
                Err("Room membership changed.".into()),
            )];
            assert_eq!(
                run(command, exchanges),
                Err("Room membership changed.".into())
            );
        }
        assert!(run(RoomRequest::Pause { group: Uuid::nil() }, vec![]).is_err());
    }
    fn music_timeline(group: Uuid, items: &[Uuid], index: i32) -> Value {
        let playlist: Vec<Value> = items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                json!({
                    "ItemId": item, "PlaylistItemId": Uuid::from_u128(100 + i as u128),
                })
            })
            .collect();
        json!({
            "GroupId": group, "State": "Waiting", "PositionTicks": 0,
            "AnchorTime": "2026-11-28T00:00:00Z",
            "Item": usize::try_from(index).ok().and_then(|i| playlist.get(i)),
            "Queue": {
                "Version": 1, "Revision": Uuid::from_u128(10), "PlaybackId": Uuid::from_u128(20),
                "Playlist": playlist, "PlayingItemIndex": index,
                "RepeatMode": "RepeatNone", "ShuffleMode": "Sorted",
            },
        })
    }

    #[test]
    fn listening_snapshot_preserves_duplicate_media_but_rejects_duplicate_occurrences() {
        let group = Uuid::from_u128(1);
        let item = Uuid::from_u128(2);
        let valid = music_timeline(group, &[item, item], 1);
        let reply = run(
            RoomRequest::Current,
            vec![(
                "GET",
                "Bluefin/SyncPlay/Current".into(),
                None,
                Ok(valid.clone()),
            )],
        )
        .unwrap();
        assert_eq!(reply["Queue"]["PlayingItemIndex"], 1);
        assert_ne!(
            reply["Queue"]["Playlist"][0]["PlaylistItemId"],
            reply["Queue"]["Playlist"][1]["PlaylistItemId"]
        );
        for defect in 0..3 {
            let mut value = valid.clone();
            match defect {
                0 => {
                    value["Queue"]["Playlist"][0]["PlaylistItemId"] =
                        value["Queue"]["Playlist"][1]["PlaylistItemId"].clone();
                }
                1 => value["Queue"]["PlayingItemIndex"] = json!(0),
                _ => value["Queue"]["Version"] = json!(2),
            }
            assert!(
                run(
                    RoomRequest::Current,
                    vec![("GET", "Bluefin/SyncPlay/Current".into(), None, Ok(value)),]
                )
                .is_err()
            );
        }
    }

    #[test]
    fn listening_commands_bind_the_observed_queue_and_turn_to_the_named_room() {
        let group = Uuid::from_u128(1);
        let entry = Uuid::from_u128(2);
        let expected = RoomQueueExpectation {
            revision: Uuid::from_u128(10),
            playback_id: Uuid::from_u128(20),
            playlist_item_id: Some(entry),
        };
        for (command, wire) in [
            (RoomQueueCommand::Next, json!({"Kind":"Next"})),
            (RoomQueueCommand::Previous, json!({"Kind":"Previous"})),
            (RoomQueueCommand::Ended, json!({"Kind":"Ended"})),
            (
                RoomQueueCommand::Repeat {
                    mode: RoomRepeat::RepeatOne,
                },
                json!({"Kind":"Repeat","Mode":"RepeatOne"}),
            ),
            (
                RoomQueueCommand::Reorder {
                    playlist_item_ids: vec![entry],
                },
                json!({"Kind":"Reorder","PlaylistItemIds":[entry]}),
            ),
            (
                RoomQueueCommand::Ready {
                    position_ticks: 7,
                    when: "2026-11-28T00:00:00Z".into(),
                    playing: false,
                },
                json!({"Kind":"Ready","PositionTicks":7,"When":"2026-11-28T00:00:00Z","Playing":false}),
            ),
        ] {
            let value = run(
                RoomRequest::QueueControl {
                    group,
                    expected: expected.clone(),
                    command,
                },
                vec![(
                    "POST",
                    format!("Bluefin/SyncPlay/{group}/Control"),
                    Some(json!({
                        "Action":"QueueControl",
                        "Data":{"Expected":{"Revision":Uuid::from_u128(10),"PlaybackId":Uuid::from_u128(20),"PlaylistItemId":entry},
                                "Command":wire},
                    })),
                    Ok(Value::Null),
                )],
            );
            assert!(value.is_ok());
        }
        let mut invalid = expected;
        invalid.playback_id = Uuid::nil();
        assert!(
            run(
                RoomRequest::QueueControl {
                    group,
                    expected: invalid,
                    command: RoomQueueCommand::Next
                },
                vec![]
            )
            .is_err()
        );
    }

    #[test]
    fn listening_creation_verifies_the_complete_queue_and_selected_duplicate() {
        let group = Uuid::from_u128(1);
        let item = Uuid::from_u128(2);
        let last = Uuid::from_u128(3);
        for (approved, index) in [
            (vec![item, item, last], 1),
            (vec![item, item, last], 0),
            (vec![item, item], 1),
        ] {
            let reply = run(
                RoomRequest::CreateQueue {
                    name: "Listening".into(),
                    items: vec![item, item, last],
                    index: 1,
                    position_ticks: 0,
                },
                vec![
                    (
                        "POST",
                        "SyncPlay/New".into(),
                        Some(json!({"GroupName":"Listening"})),
                        Ok(json!({"GroupId":group,"GroupName":"Listening","State":"Idle"})),
                    ),
                    (
                        "GET",
                        "Bluefin/SyncPlay/Current".into(),
                        None,
                        Ok(music_timeline(group, &[], -1)),
                    ),
                    (
                        "POST",
                        format!("Bluefin/SyncPlay/{group}/Control"),
                        Some(json!({
                            "Action":"QueueControl",
                            "Data":{"Expected":{"Revision":Uuid::from_u128(10),"PlaybackId":Uuid::from_u128(20),"PlaylistItemId":null},
                                "Command":{"Kind":"Replace","Items":[item,item,last],"Index":1,"PositionTicks":0,
                                           "RepeatMode":null,"ShuffleMode":null}},
                        })),
                        Ok(Value::Null),
                    ),
                    (
                        "GET",
                        "Bluefin/SyncPlay/Current".into(),
                        None,
                        Ok(music_timeline(group, &approved, index)),
                    ),
                ],
            );
            assert_eq!(reply.is_ok(), approved.len() == 3 && index == 1);
        }
    }
}
