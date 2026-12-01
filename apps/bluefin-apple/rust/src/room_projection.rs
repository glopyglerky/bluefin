//! The native boundary delegates clock validation and correction to the shared core.
use super::*;
use bluefin_sync_play::{ClockExchange, RoomClock, TimelineState};

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Observation {
    local_sent: u64,
    local_received: u64,
    server_received: i64,
    server_sent: i64,
    local_now: u64,
    anchor_ms: i64,
    position_ticks: u64,
    player_ticks: u64,
    playing: bool,
}

pub(super) fn call(v: &Value) -> Result<Value> {
    let raw = &v["observation"];
    if serde_json::to_vec(raw)
        .map_err(|_| err("Invalid room observation"))?
        .len()
        > 1024
    {
        return Err(err("Room observation limit"));
    }
    let input: Observation =
        serde_json::from_value(raw.clone()).map_err(|_| err("Invalid room clock observation"))?;
    let target = RoomClock::measure(ClockExchange {
        local_sent: input.local_sent,
        local_received: input.local_received,
        server_received: input.server_received,
        server_sent: input.server_sent,
    })
    .and_then(|clock| {
        TimelineState {
            position_ticks: input.position_ticks,
            anchor_ms: input.anchor_ms,
            playing: input.playing,
        }
        .target(clock, input.local_now, input.player_ticks)
    })
    .ok_or_else(|| err("The room clock could not be synchronized"))?;
    if target.position_ticks > i64::MAX as u64 {
        return Err(err("Playback position is out of range"));
    }
    Ok(json!({
        "positionTicks": target.position_ticks,
        "serverNowMs": target.server_now_ms,
        "paused": target.paused,
        "seek": target.seek,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn observation() -> Value {
        json!({"observation":{
            "localSent":1000, "localReceived":1100, "serverReceived":10000, "serverSent":10020,
            "localNow":1200, "anchorMs":10000, "positionTicks":20000000, "playerTicks":20000000,
            "playing":true
        }})
    }

    #[test]
    fn native_projection_uses_shared_clock_and_future_anchor() {
        let result = call(&observation()).unwrap();
        assert_eq!(result["serverNowMs"], 10160);
        assert_eq!(result["positionTicks"], 21600000);
        assert_eq!(result["paused"], false);
        let mut future = observation();
        future["observation"]["anchorMs"] = json!(11000);
        let result = call(&future).unwrap();
        assert_eq!(result["positionTicks"], 20000000);
        assert_eq!(result["paused"], true);
    }

    #[test]
    fn stale_uncertain_or_malformed_clock_cannot_command_native_player() {
        for (field, value) in [
            ("localNow", json!(31101)),
            ("localReceived", json!(4000)),
            ("serverSent", json!(9000)),
            ("localNow", json!(-1)),
            ("positionTicks", json!(u64::MAX)),
            ("unexpected", json!(true)),
        ] {
            let mut input = observation();
            input["observation"][field] = value;
            assert!(call(&input).is_err(), "{field}");
        }
        let mut uncertain = observation();
        uncertain["observation"]["localReceived"] = json!(1600);
        uncertain["observation"]["localNow"] = json!(1700);
        assert!(call(&uncertain).is_err());
    }
}
