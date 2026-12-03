use super::*;
use std::{collections::VecDeque, sync::Mutex};

#[test]
fn suspension_fences_reentry_until_the_previous_operation_and_close_receipt_finish() {
    use std::sync::mpsc;
    let queue = Arc::new(OperationQueue::default());
    let cancellation = Arc::new(Cancellation::default());
    let active = queue.acquire(cancellation.clone(), false).unwrap();
    let (close, fresh) = queue.begin_close().unwrap();
    assert!(fresh);
    assert!(cancellation.canceled());
    assert!(
        queue
            .acquire(Arc::new(Cancellation::default()), false)
            .is_err()
    );
    let (entered, closing) = mpsc::channel();
    let (release, drain) = mpsc::channel();
    queue.spawn_close(close.clone(), move || {
        entered.send(()).unwrap();
        drain
            .recv_timeout(Duration::from_secs(2))
            .map_err(|_| "The test close was not released.".to_owned())
    });
    assert!(
        closing.recv_timeout(Duration::from_millis(20)).is_err(),
        "close must not outrun the canceled in-flight operation"
    );
    drop(active);
    closing.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(
        queue
            .acquire(Arc::new(Cancellation::default()), false)
            .is_err(),
        "Resume must not install a new owner while the old global close is blocked"
    );
    let (same, fresh) = queue.begin_close().unwrap();
    assert!(!fresh);
    assert!(Arc::ptr_eq(&same, &close));
    release.send(()).unwrap();
    close.wait().unwrap();
    let next = Arc::new(Cancellation::default());
    let _new_owner = queue.acquire(next.clone(), false).unwrap();
    assert!(
        !next.canceled(),
        "completed cleanup has no later work that can retire the new owner"
    );
}

#[derive(Clone)]
struct Trace(Arc<Mutex<Vec<String>>>);
impl Trace {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(Vec::new())))
    }
    fn push(&self, value: impl Into<String>) {
        self.0.lock().unwrap().push(value.into());
    }
    fn values(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
}
struct Memory {
    journal: Value,
    commits: Vec<Value>,
    fail_at: Option<usize>,
    trace: Trace,
}
impl Memory {
    fn new(journal: Value, trace: &Trace) -> Self {
        Self {
            journal,
            commits: Vec::new(),
            fail_at: None,
            trace: trace.clone(),
        }
    }
}
impl Store for Memory {
    fn journal(&self) -> &Value {
        &self.journal
    }
    fn commit(&mut self, next: Value) -> Result<()> {
        self.trace.push("commit");
        if self.fail_at == Some(self.commits.len()) {
            return Err("synthetic storage rejection".into());
        }
        self.commits.push(next.clone());
        self.journal = next;
        Ok(())
    }
}
struct Expected {
    operation: &'static str,
    input: Option<(&'static str, Value)>,
    reply: Result<Value>,
}
struct Script {
    calls: Mutex<VecDeque<Expected>>,
    trace: Trace,
}
impl Script {
    fn new(trace: &Trace, calls: Vec<Expected>) -> Self {
        Self {
            calls: Mutex::new(calls.into()),
            trace: trace.clone(),
        }
    }
    fn done(&self) {
        assert!(self.calls.lock().unwrap().is_empty());
    }
}
impl Core for Script {
    fn call(&self, input: &Value) -> Result<Value> {
        let call = self
            .calls
            .lock()
            .unwrap()
            .pop_front()
            .expect("unexpected core effect");
        assert_eq!(input["operation"], call.operation);
        if let Some((field, value)) = call.input {
            assert_eq!(input[field], value);
        }
        self.trace.push(call.operation);
        call.reply
    }
}
struct Prompt {
    trace: Trace,
    response: Option<Value>,
    invalid: bool,
}
impl Provider for Prompt {
    fn validate(&self, _: &Value) -> Result<()> {
        if self.invalid {
            Err("wrong distribution".into())
        } else {
            Ok(())
        }
    }
    fn preflight(&self) -> Result<()> {
        self.trace.push("capability");
        Ok(())
    }
    fn credential(&self, _: &Value, cancel: &Arc<Cancellation>) -> Result<Option<Value>> {
        self.trace.push("prompt");
        if cancel.canceled() {
            Ok(None)
        } else {
            Ok(self.response.clone())
        }
    }
}
fn journal() -> Value {
    json!({"begin":{"challengeId":"original"},"finish":null})
}
fn view(saved: Value, options: Value, again: bool) -> Value {
    json!({"journal":saved,"again":again,"session":null,"view":{
        "phase":"passkey","passkey":options,"needsFinishRetry":false,"message":"saved"}})
}
fn expected(op: &'static str, value: Value) -> Expected {
    Expected {
        operation: op,
        input: None,
        reply: Ok(value),
    }
}
fn prompt(trace: &Trace) -> Prompt {
    Prompt {
        trace: trace.clone(),
        response: Some(json!({"id":"platform-credential"})),
        invalid: false,
    }
}
fn cancel() -> Arc<Cancellation> {
    Arc::new(Cancellation::default())
}

#[test]
fn shipped_proceed_persists_options_and_credential_before_finish_effect() {
    let trace = Trace::new();
    let mut store = Memory::new(journal(), &trace);
    let options = json!({"kind":"assertion"});
    let mut prepared = journal();
    prepared["finish"] = json!({"id":"exact-finish","credential":"original-proof"});
    let completed =
        json!({"journal":prepared,"again":false,"session":{"sessionId":"issued"},"view":{}});
    let core = Script::new(
        &trace,
        vec![
            expected("meshNativeStep", view(journal(), Value::Null, false)),
            expected("meshNativePasskeyOptions", view(journal(), options, false)),
            expected(
                "meshNativeCredential",
                view(prepared.clone(), Value::Null, true),
            ),
            Expected {
                operation: "meshNativeStep",
                input: Some(("journal", prepared)),
                reply: Ok(completed),
            },
        ],
    );
    assert!(matches!(
        drive(
            &mut store,
            &core,
            &prompt(&trace),
            &cancel(),
            true,
            None,
            false
        )
        .unwrap(),
        Flow::Session(_)
    ));
    assert_eq!(
        trace.values(),
        [
            "meshNativeStep",
            "commit",
            "capability",
            "meshNativePasskeyOptions",
            "commit",
            "prompt",
            "meshNativeCredential",
            "commit",
            "meshNativeStep",
            "commit"
        ]
    );
    core.done();
}
#[test]
fn credential_commit_failure_prevents_any_finish_send() {
    let trace = Trace::new();
    let mut store = Memory::new(journal(), &trace);
    store.fail_at = Some(2);
    let prepared = json!({"begin":{"challengeId":"original"},"finish":{"credential":"original"}});
    let core = Script::new(
        &trace,
        vec![
            expected("meshNativeStep", view(journal(), Value::Null, false)),
            expected(
                "meshNativePasskeyOptions",
                view(journal(), json!({"kind":"assertion"}), false),
            ),
            expected("meshNativeCredential", view(prepared, Value::Null, true)),
        ],
    );
    assert!(
        drive(
            &mut store,
            &core,
            &prompt(&trace),
            &cancel(),
            true,
            None,
            false
        )
        .is_err()
    );
    assert!(store.journal["finish"].is_null());
    core.done();
}
#[test]
fn uncertain_finish_resume_never_requests_options_or_platform_credentials() {
    let trace = Trace::new();
    let original =
        json!({"begin":{"challengeId":"original"},"finish":{"id":"same","credential":"same"}});
    let mut store = Memory::new(original.clone(), &trace);
    for _ in 0..2 {
        let core = Script::new(
            &trace,
            vec![Expected {
                operation: "meshNativeStep",
                input: Some(("journal", original.clone())),
                reply: Err("transport lost".into()),
            }],
        );
        assert!(
            drive(
                &mut store,
                &core,
                &prompt(&trace),
                &cancel(),
                true,
                None,
                false
            )
            .is_err()
        );
        core.done();
        assert_eq!(store.journal, original);
    }
    assert_eq!(trace.values(), ["meshNativeStep", "meshNativeStep"]);
}
#[test]
fn closed_sheet_preserves_claim_without_preparing_finish() {
    let trace = Trace::new();
    let mut store = Memory::new(journal(), &trace);
    let core = Script::new(
        &trace,
        vec![
            expected("meshNativeStep", view(journal(), Value::Null, false)),
            expected(
                "meshNativePasskeyOptions",
                view(journal(), json!({"kind":"assertion"}), false),
            ),
        ],
    );
    let mut provider = prompt(&trace);
    provider.response = None;
    assert!(matches!(
        drive(&mut store, &core, &provider, &cancel(), true, None, false).unwrap(),
        Flow::Pairing(_)
    ));
    assert_eq!(store.journal, journal());
    core.done();
}
#[test]
fn account_password_is_one_options_argument_and_never_a_committed_field() {
    let trace = Trace::new();
    let mut store = Memory::new(journal(), &trace);
    let options = json!({"kind":"account_verification","username":"Listener"});
    let core = Script::new(
        &trace,
        vec![
            expected("meshNativeStep", view(journal(), options.clone(), false)),
            Expected {
                operation: "meshNativePasskeyOptions",
                input: Some(("password", json!("synthetic-one-use-password"))),
                reply: Ok(view(journal(), options, false)),
            },
        ],
    );
    let result = drive(
        &mut store,
        &core,
        &prompt(&trace),
        &cancel(),
        true,
        Some(Password("synthetic-one-use-password".into())),
        false,
    )
    .unwrap();
    assert!(matches!(
        result,
        Flow::Pairing(PairingStep {
            awaiting_password: true,
            ..
        })
    ));
    assert!(
        store
            .commits
            .iter()
            .all(|value| !value.to_string().contains("synthetic-one-use-password"))
    );
    assert!(!trace.values().contains(&"prompt".into()));
    core.done();
}
#[test]
fn wrong_distribution_never_displays_password_or_credential_prompt() {
    let trace = Trace::new();
    let mut store = Memory::new(journal(), &trace);
    let core = Script::new(
        &trace,
        vec![expected(
            "meshNativeStep",
            view(journal(), json!({"kind":"account_verification"}), false),
        )],
    );
    let mut provider = prompt(&trace);
    provider.invalid = true;
    assert!(
        drive(
            &mut store,
            &core,
            &provider,
            &cancel(),
            true,
            Some(Password("must-not-send".into())),
            false
        )
        .is_err()
    );
    assert_eq!(trace.values(), ["meshNativeStep", "commit"]);
    core.done();
}
#[test]
fn bound_rejection_transition_is_committed_before_new_options() {
    let trace = Trace::new();
    let mut original = journal();
    original["finish"] = json!({"id":"old","credential":"old"});
    let mut store = Memory::new(original.clone(), &trace);
    let mut fresh = journal();
    fresh["finishRequestId"] = json!("fresh");
    let rejection = json!({"journal":fresh,"again":true,"view":{},"finishRejected":{"reason":"account_changed"}});
    let core = Script::new(
        &trace,
        vec![
            Expected {
                operation: "meshNativeStep",
                input: Some(("journal", original)),
                reply: Ok(rejection),
            },
            Expected {
                operation: "meshNativeStep",
                input: Some(("journal", fresh.clone())),
                reply: Ok(view(fresh.clone(), Value::Null, false)),
            },
            Expected {
                operation: "meshNativePasskeyOptions",
                input: Some(("journal", fresh.clone())),
                reply: Ok(view(fresh, json!({"kind":"account_verification"}), false)),
            },
        ],
    );
    assert!(matches!(
        drive(
            &mut store,
            &core,
            &prompt(&trace),
            &cancel(),
            true,
            None,
            false
        )
        .unwrap(),
        Flow::Pairing(_)
    ));
    assert_eq!(
        trace.values(),
        [
            "meshNativeStep",
            "commit",
            "meshNativeStep",
            "commit",
            "capability",
            "meshNativePasskeyOptions",
            "commit"
        ]
    );
    core.done();
}
#[test]
fn cancel_intent_commits_before_reconciliation_and_survives_unknown_delivery() {
    let trace = Trace::new();
    let mut original = journal();
    original["finish"] = json!({"id":"same","credential":"same"});
    let mut store = Memory::new(original.clone(), &trace);
    let mut discarding = original.clone();
    discarding["discardRequested"] = json!(true);
    let core = Script::new(
        &trace,
        vec![
            Expected {
                operation: "meshNativeStep",
                input: Some(("action", json!("discard"))),
                reply: Ok(view(discarding.clone(), Value::Null, true)),
            },
            Expected {
                operation: "meshNativeStep",
                input: Some(("journal", discarding.clone())),
                reply: Err("revocation outcome unknown".into()),
            },
        ],
    );
    assert!(
        drive(
            &mut store,
            &core,
            &prompt(&trace),
            &cancel(),
            false,
            None,
            true
        )
        .is_err()
    );
    assert_eq!(store.journal, discarding);
    assert_eq!(store.journal["finish"], original["finish"]);
    assert_eq!(
        trace.values(),
        ["meshNativeStep", "commit", "meshNativeStep"]
    );
    core.done();
}
#[tokio::test]
async fn retired_mesh_handle_cannot_fall_back_to_http_for_api_or_artwork() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    let token = "bluefin-mesh-v1:retired-fixture";
    assert!(
        protocol::request(&base, token, "GET", "System/Ping", &[], None)
            .await
            .is_err()
    );
    let session = Session {
        base,
        token: token.into(),
        user: uuid::Uuid::from_u128(1),
    };
    assert!(
        protocol::artwork(&session, uuid::Uuid::from_u128(1), false)
            .await
            .is_err()
    );
    assert!(matches!(listener.accept(),Err(error) if error.kind()==std::io::ErrorKind::WouldBlock));
}

#[test]
fn signout_waits_for_canceled_verification_and_retains_operation_ownership() {
    let queue = Arc::new(OperationQueue::default());
    let verifying = cancel();
    let first = queue.acquire(verifying.clone(), false).unwrap();
    let (started, ready) = std::sync::mpsc::channel();
    let (acquired, arrived) = std::sync::mpsc::channel();
    let worker_queue = queue.clone();
    let worker = std::thread::spawn(move || {
        started.send(()).unwrap();
        let cancel = cancel();
        let next = worker_queue.acquire(cancel.clone(), true).unwrap();
        acquired.send(cancel).unwrap();
        next
    });
    ready.recv_timeout(Duration::from_secs(2)).unwrap();
    queue.cancel();
    assert!(verifying.canceled());
    assert!(queue.acquire(cancel(), false).is_err());
    assert!(
        arrived.try_recv().is_err(),
        "sign-out must not race the saved verification owner"
    );
    drop(first);
    let signout = arrived.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(
        !signout.canceled(),
        "old verification cancellation must not cancel queued sign-out"
    );
    let next = worker.join().unwrap();
    assert!(queue.acquire(cancel(), false).is_err());
    drop(next);
    assert!(queue.acquire(cancel(), false).is_ok());
}
#[test]
fn signout_persists_discard_before_resource_cleanup_and_keeps_it_on_cleanup_failure() {
    let trace = Trace::new();
    let mut original = journal();
    original["finish"] = json!({"id":"exact","credential":"original"});
    let mut saved = original.clone();
    saved["discardRequested"] = json!(true);
    let mut store = Memory::new(original, &trace);
    let core = Script::new(
        &trace,
        vec![Expected {
            operation: "meshNativeStep",
            input: Some(("action", json!("discard"))),
            reply: Ok(view(saved.clone(), Value::Null, true)),
        }],
    );
    let result = retire(&mut store, &core, || {
        trace.push("close resources");
        Err("synthetic retirement failure".into())
    });
    assert!(result.is_err());
    assert_eq!(store.journal, saved);
    assert_eq!(
        trace.values(),
        ["meshNativeStep", "commit", "close resources"]
    );
    core.done();
}
#[test]
fn refused_discard_commit_prevents_resource_retirement() {
    let trace = Trace::new();
    let original = journal();
    let mut store = Memory::new(original.clone(), &trace);
    store.fail_at = Some(0);
    let mut saved = original.clone();
    saved["discardRequested"] = json!(true);
    let core = Script::new(
        &trace,
        vec![expected("meshNativeStep", view(saved, Value::Null, true))],
    );
    assert!(
        retire(&mut store, &core, || panic!(
            "uncommitted sign-out cannot retire custody"
        ))
        .is_err()
    );
    assert_eq!(store.journal, original);
    assert_eq!(trace.values(), ["meshNativeStep", "commit"]);
    core.done();
}

#[test]
fn shipped_account_transitions_keep_bundled_relays_and_ignore_invitation_policy() {
    struct Approved<'a> {
        script: &'a Script,
        relays: Vec<String>,
    }
    impl Core for Approved<'_> {
        fn call(&self, value: &Value) -> Result<Value> {
            with_relays(value, &self.relays, |request| {
                assert_eq!(request["relayAllowlist"], json!(["https://relay.example/"]));
                self.script.call(request)
            })
        }
    }
    let trace = Trace::new();
    let mut store = Memory::new(Value::Null, &trace);
    let mut prepared = journal();
    prepared["finish"] = json!({"id":"exact","credential":"proof"});
    let mut discarding = prepared.clone();
    discarding["discardRequested"] = json!(true);
    let script = Script::new(
        &trace,
        vec![
            expected("meshNativeCreate", view(journal(), Value::Null, false)),
            expected("meshNativeStep", view(journal(), Value::Null, false)),
            expected(
                "meshNativePasskeyOptions",
                view(journal(), json!({"kind":"assertion"}), false),
            ),
            expected(
                "meshNativeCredential",
                view(prepared.clone(), Value::Null, true),
            ),
            expected(
                "meshNativeStep",
                json!({"journal":prepared,"session":{"sessionId":"issued"},"view":{}}),
            ),
            expected("meshNativeStep", view(discarding, Value::Null, true)),
            expected("meshNativeStep", json!({"journal":null,"view":{}})),
        ],
    );
    let core = Approved {
        script: &script,
        relays: vec!["https://relay.example/".into()],
    };
    transition(
        &mut store,
        &core,
        "meshNativeCreate",
        json!({
        "code":"original-invitation","relayAllowlist":["https://untrusted-invite.example/"]}),
    )
    .unwrap();
    assert!(matches!(
        drive(
            &mut store,
            &core,
            &prompt(&trace),
            &cancel(),
            true,
            None,
            false
        )
        .unwrap(),
        Flow::Session(_)
    ));
    assert!(matches!(
        drive(
            &mut store,
            &core,
            &prompt(&trace),
            &cancel(),
            false,
            None,
            true
        )
        .unwrap(),
        Flow::Empty
    ));
    script.done();
    let fields = session_fields(
        json!({"serverAddress":{"relay_urls":["https://untrusted-invite.example/"]}}),
        &core.relays,
    );
    assert_eq!(fields["relayAllowlist"], json!(["https://relay.example/"]));
    assert!(
        store
            .commits
            .iter()
            .all(|journal| journal.get("relayAllowlist").is_none()),
        "routing permission is packaged authority, not invitation or journal state"
    );
}
