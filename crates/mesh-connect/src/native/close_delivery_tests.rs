//! A clean sender shutdown must not discard the final framed receipt.
use super::*;

#[tokio::test]
async fn closing_after_send_delivers_the_final_receipt_to_a_delayed_reader() {
    let server = PqcEndpoint::server(
        &DeviceIdentity::from_seed([116; 32]).unwrap(),
        "127.0.0.1:0".parse().unwrap(),
        vec![],
        "bluefin/connect/1",
    )
    .await
    .unwrap();
    let address = server.server_address().unwrap();
    let response = serde_json::json!({"receipt": "r".repeat(32_768)});
    let expected = response.clone();
    let accepting = server.clone();
    let sending = tokio::spawn(async move {
        let mut connection = accepting.accept().await.unwrap();
        connection.send(&response).await.unwrap();
        connection.close().await;
    });
    let client = PqcEndpoint::client(&DeviceIdentity::from_seed([117; 32]).unwrap())
        .await
        .unwrap();
    let mut connection = client.connect_server(&address).await.unwrap();
    // Transport acknowledgements may arrive before the app resumes reading.
    // Closing the outer connection immediately after queuing FIN loses bytes.
    tokio::time::sleep(Duration::from_millis(250)).await;
    let received = connection.receive::<serde_json::Value>().await;
    sending.await.unwrap();
    connection.close().await;
    client.close().await;
    server.close().await;
    assert_eq!(received.unwrap(), expected);
}

#[cfg(unix)]
mod paused_peer {
    use super::*;
    use std::process::{Child, Command, Stdio};

    const CHILD_ADDRESS: &str = "BLUEFIN_CLOSE_PAUSE_CHILD_ADDRESS";
    const CASE: &str = "native::close_delivery_tests::paused_peer::closing_after_send_survives_a_twenty_second_peer_pause";
    const FRAMES: usize = 8;

    struct OwnedChild(Option<Child>);

    impl OwnedChild {
        fn process(&mut self) -> &mut Child {
            self.0.as_mut().expect("owned peer process")
        }

        fn signal(&mut self, signal: &str) {
            assert!(self.process().try_wait().unwrap().is_none());
            assert!(
                Command::new("/bin/kill")
                    .args([signal, &self.process().id().to_string()])
                    .status()
                    .unwrap()
                    .success()
            );
        }

        async fn wait_stopped(&mut self) {
            let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
            loop {
                assert!(self.process().try_wait().unwrap().is_none());
                let output = Command::new("/bin/ps")
                    .args(["-o", "stat=", "-p", &self.process().id().to_string()])
                    .output()
                    .unwrap();
                assert!(output.status.success());
                if String::from_utf8(output.stdout)
                    .unwrap()
                    .split_whitespace()
                    .any(|state| state.starts_with('T'))
                {
                    return;
                }
                assert!(tokio::time::Instant::now() < deadline, "peer did not stop");
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }

        async fn output(mut self) -> std::process::Output {
            let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
            while self.process().try_wait().unwrap().is_none() {
                assert!(
                    tokio::time::Instant::now() < deadline,
                    "resumed peer did not finish"
                );
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            self.0.take().unwrap().wait_with_output().unwrap()
        }
    }

    impl Drop for OwnedChild {
        fn drop(&mut self) {
            if let Some(mut child) = self.0.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }

    fn reply(index: usize) -> serde_json::Value {
        serde_json::json!({"index": index, "receipt": "r".repeat(32_768)})
    }

    #[tokio::test]
    async fn closing_after_send_survives_a_twenty_second_peer_pause() {
        if let Ok(encoded) = std::env::var(CHILD_ADDRESS) {
            let address: ServerAddress = serde_json::from_str(&encoded).unwrap();
            let endpoint = PqcEndpoint::client(&DeviceIdentity::from_seed([119; 32]).unwrap())
                .await
                .unwrap();
            let mut connection = endpoint.connect_server(&address).await.unwrap();
            connection
                .send(&serde_json::json!({"ready": true}))
                .await
                .unwrap();
            let mut received = Vec::with_capacity(FRAMES);
            for _ in 0..FRAMES {
                let result = connection.receive::<serde_json::Value>().await;
                if result.is_err() {
                    received.push(result);
                    break;
                }
                received.push(result);
            }
            connection.close().await;
            endpoint.close().await;
            assert_eq!(received.len(), FRAMES, "final responses were truncated");
            for (index, response) in received.into_iter().enumerate() {
                assert_eq!(response.unwrap(), reply(index));
            }
            return;
        }

        let server = PqcEndpoint::server(
            &DeviceIdentity::from_seed([118; 32]).unwrap(),
            "127.0.0.1:0".parse().unwrap(),
            vec![],
            "bluefin/connect/1",
        )
        .await
        .unwrap();
        let address = server.server_address().unwrap();
        let mut peer = OwnedChild(Some(
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", CASE, "--nocapture", "--test-threads=1"])
                .env(CHILD_ADDRESS, serde_json::to_string(&address).unwrap())
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap(),
        ));
        let mut connection = server.accept().await.unwrap();
        assert_eq!(
            connection.receive::<serde_json::Value>().await.unwrap(),
            serde_json::json!({"ready": true})
        );

        // Stop the owned receiver's transport runtime, not just its app read.
        // No QUIC acknowledgements can be produced until this process resumes.
        peer.signal("-STOP");
        peer.wait_stopped().await;
        let (queued, sent) = tokio::sync::oneshot::channel();
        let sending = tokio::spawn(async move {
            for index in 0..FRAMES {
                connection.send(&reply(index)).await.unwrap();
            }
            queued.send(()).unwrap();
            let started = tokio::time::Instant::now();
            connection.close().await;
            started.elapsed()
        });
        tokio::time::timeout(Duration::from_secs(5), sent)
            .await
            .expect("responses must enter the bounded sender queue")
            .unwrap();
        tokio::time::sleep(Duration::from_secs(20)).await;
        let closed_while_peer_paused = sending.is_finished();
        peer.signal("-CONT");
        let output = peer.output().await;
        let close_elapsed = tokio::time::timeout(Duration::from_secs(10), sending)
            .await
            .unwrap()
            .unwrap();
        server.close().await;
        assert!(
            output.status.success(),
            "paused peer lost an in-budget response; clean close elapsed {close_elapsed:?}; child stdout: {}; child stderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            !closed_while_peer_paused,
            "sender closed before the paused transport could acknowledge delivery"
        );
    }
}
