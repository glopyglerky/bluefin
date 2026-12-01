//! New claim evidence is additive; an upgraded old claim never acquires proof.
use ferrofin_db::Database;
use sqlx::{
    Row,
    migrate::Migrator,
    sqlite::{SqliteConnectOptions, SqlitePoolOptions},
};
use std::borrow::Cow;

static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

type Ledger = (i64, String, String, bool, Vec<u8>, i64);

#[tokio::test]
async fn fresh_mesh_claim_evidence_is_unique_bounded_and_immutable() {
    let db = Database::connect_in_memory().await.unwrap();
    db.run_migrations().await.unwrap();
    let insert = "INSERT INTO BluefinMeshInvites(Id,Epoch,CapsuleHash,Intent,Expires,State,ClaimedDevice,ClaimRequestId,ClaimRequestHash,ClaimChallengeId,ClaimExpires,ClaimProofMessage,ClaimServerIdentity,ClaimAuthorityGeneration) VALUES(?,?,?,'signup',10000,'claimed',?,?,?,?,5000,?,?,1)";
    sqlx::query(insert)
        .bind(vec![1u8; 32])
        .bind(vec![2u8; 32])
        .bind(vec![3u8; 32])
        .bind(vec![4u8; 1952])
        .bind(vec![5u8; 32])
        .bind(vec![6u8; 32])
        .bind("a".repeat(64))
        .bind("original signed bytes")
        .bind("b".repeat(64))
        .execute(db.writer())
        .await
        .unwrap();
    let row =
        sqlx::query("SELECT ClaimNativePasskey,ClaimExpiredRequestId FROM BluefinMeshInvites")
            .fetch_one(db.pool())
            .await
            .unwrap();
    assert_eq!(row.get::<i64, _>("ClaimNativePasskey"), 0);
    assert!(
        row.get::<Option<Vec<u8>>, _>("ClaimExpiredRequestId")
            .is_none()
    );
    assert!(
        sqlx::query(insert)
            .bind(vec![7u8; 32])
            .bind(vec![2u8; 32])
            .bind(vec![3u8; 32])
            .bind(vec![4u8; 1952])
            .bind(vec![5u8; 32])
            .bind(vec![6u8; 32])
            .bind("a".repeat(64))
            .bind("other signed bytes")
            .bind("b".repeat(64))
            .execute(db.writer())
            .await
            .is_err(),
        "the original challenge identifies exactly one claim"
    );
    for statement in [
        "UPDATE BluefinMeshInvites SET ClaimRequestHash=zeroblob(32)",
        "UPDATE BluefinMeshInvites SET ClaimRequestId=zeroblob(32)",
        "UPDATE BluefinMeshInvites SET ClaimedDevice=zeroblob(1952)",
        "UPDATE BluefinMeshInvites SET ClaimProofMessage='changed'",
        "UPDATE BluefinMeshInvites SET ClaimChallengeId=NULL",
        "UPDATE BluefinMeshInvites SET ClaimExpires=5001",
        "UPDATE BluefinMeshInvites SET ClaimAuthorityGeneration=2",
        "UPDATE BluefinMeshInvites SET ClaimServerIdentity=NULL",
    ] {
        assert!(
            sqlx::query(statement).execute(db.writer()).await.is_err(),
            "{statement}"
        );
    }
    sqlx::query("UPDATE BluefinMeshInvites SET ClaimNativePasskey=1")
        .execute(db.writer())
        .await
        .unwrap();
    assert!(
        sqlx::query("UPDATE BluefinMeshInvites SET ClaimNativePasskey=0")
            .execute(db.writer())
            .await
            .is_err()
    );
    sqlx::query("UPDATE BluefinMeshInvites SET State='revoked',ClaimExpiredRequestId=?")
        .bind(vec![8u8; 32])
        .execute(db.writer())
        .await
        .unwrap();
    assert!(
        sqlx::query("UPDATE BluefinMeshInvites SET ClaimExpiredRequestId=NULL")
            .execute(db.writer())
            .await
            .is_err()
    );
    assert!(
        sqlx::query("UPDATE BluefinMeshInvites SET State='claimed'")
            .execute(db.writer())
            .await
            .is_err()
    );
    assert!(sqlx::query("INSERT INTO BluefinMeshInvites(Id,Epoch,CapsuleHash,Intent,Expires,State,ClaimChallengeId) VALUES(?,?,?,'signup',10000,'issued','UPPERCASE')")
        .bind(vec![9u8;32]).bind(vec![2u8;32]).bind(vec![3u8;32]).execute(db.writer()).await.is_err());
}

fn assert_historical_claim(row: &sqlx::sqlite::SqliteRow) {
    assert_eq!(row.get::<Vec<u8>, _>("Epoch"), vec![2u8; 32]);
    assert_eq!(row.get::<Vec<u8>, _>("CapsuleHash"), vec![3u8; 32]);
    assert_eq!(row.get::<String, _>("Intent"), "signup");
    assert_eq!(row.get::<i64, _>("Expires"), 10000);
    assert_eq!(row.get::<String, _>("State"), "claimed");
    assert!(row.get::<Option<String>, _>("OutcomeId").is_none());
    assert!(row.get::<Option<String>, _>("UserId").is_none());
    assert_eq!(row.get::<Vec<u8>, _>("ClaimedDevice"), vec![4u8; 1952]);
    assert_eq!(row.get::<Vec<u8>, _>("ClaimRequestId"), vec![5u8; 32]);
    assert_eq!(row.get::<Vec<u8>, _>("ClaimRequestHash"), vec![6u8; 32]);
    for field in [
        "ClaimChallengeId",
        "ClaimProofMessage",
        "ClaimServerIdentity",
    ] {
        assert!(
            row.get::<Option<String>, _>(field).is_none(),
            "old rows have no inferred {field}"
        );
    }
    assert!(row.get::<Option<i64>, _>("ClaimExpires").is_none());
    assert!(
        row.get::<Option<i64>, _>("ClaimAuthorityGeneration")
            .is_none()
    );
    assert!(
        row.get::<Option<Vec<u8>>, _>("ClaimExpiredRequestId")
            .is_none()
    );
    assert_eq!(row.get::<i64, _>("ClaimNativePasskey"), 0);
}

#[tokio::test]
async fn copied_version_56_upgrade_preserves_claims_receipts_and_migration_history() {
    // Raw fixture connections need the SQL functions registered at application startup.
    ferrofin_db::init_sqlite();
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("original.sqlite");
    let copy = dir.path().join("upgrade.sqlite");
    let before = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(&original)
                .create_if_missing(true)
                .foreign_keys(false),
        )
        .await
        .unwrap();
    let previous = Migrator {
        migrations: Cow::Owned(
            MIGRATOR
                .iter()
                .filter(|migration| migration.version <= 56)
                .cloned()
                .collect(),
        ),
        ..Migrator::DEFAULT
    };
    previous.run(&before).await.unwrap();
    sqlx::query("INSERT INTO BluefinMeshInvites(Id,Epoch,CapsuleHash,Intent,Expires,State,ClaimedDevice,ClaimRequestId,ClaimRequestHash) VALUES(?,?,?,'signup',10000,'claimed',?,?,?)")
        .bind(vec![1u8;32]).bind(vec![2u8;32]).bind(vec![3u8;32]).bind(vec![4u8;1952]).bind(vec![5u8;32]).bind(vec![6u8;32])
        .execute(&before).await.unwrap();
    let receipt = r#"{"version":1,"body":{"type":"finish_result","session":{"kind":"session","id":"historical"}}}"#;
    sqlx::query("INSERT INTO BluefinMeshReceipts(RequestId,DevicePublicKey,RequestHash,Response) VALUES(?,?,?,?)")
        .bind(vec![7u8;32]).bind(vec![4u8;1952]).bind(vec![8u8;32]).bind(receipt).execute(&before).await.unwrap();
    let history:Vec<Ledger>=sqlx::query_as("SELECT version,description,installed_on,success,checksum,execution_time FROM _sqlx_migrations ORDER BY version").fetch_all(&before).await.unwrap();
    assert_eq!(history.last().unwrap().0, 56);
    before.close().await;
    std::fs::copy(&original, &copy).unwrap();
    let original_bytes = std::fs::read(&original).unwrap();
    let db = Database::connect_sized(&format!("sqlite://{}", copy.display()), Some(1))
        .await
        .unwrap();
    db.run_migrations().await.unwrap();
    let row = sqlx::query("SELECT * FROM BluefinMeshInvites WHERE Id=?")
        .bind(vec![1u8; 32])
        .fetch_one(db.pool())
        .await
        .unwrap();
    assert_historical_claim(&row);
    let saved: (Vec<u8>, Vec<u8>, String) = sqlx::query_as(
        "SELECT DevicePublicKey,RequestHash,Response FROM BluefinMeshReceipts WHERE RequestId=?",
    )
    .bind(vec![7u8; 32])
    .fetch_one(db.pool())
    .await
    .unwrap();
    assert_eq!(saved, (vec![4u8; 1952], vec![8u8; 32], receipt.into()));
    let upgraded:Vec<Ledger>=sqlx::query_as("SELECT version,description,installed_on,success,checksum,execution_time FROM _sqlx_migrations ORDER BY version").fetch_all(db.pool()).await.unwrap();
    assert_eq!(
        &upgraded[..history.len()],
        history.as_slice(),
        "no applied migration receipt may change"
    );
    assert_eq!(upgraded.len(), MIGRATOR.iter().count());
    assert_eq!(
        sqlx::query_scalar::<_, String>("PRAGMA integrity_check")
            .fetch_one(db.pool())
            .await
            .unwrap(),
        "ok"
    );
    assert_eq!(
        sqlx::query("PRAGMA foreign_key_check")
            .fetch_all(db.pool())
            .await
            .unwrap()
            .len(),
        0
    );
    db.close().await;
    let reopened = Database::connect_sized(&format!("sqlite://{}", copy.display()), Some(1))
        .await
        .unwrap();
    reopened.run_migrations().await.unwrap();
    let repeated:Vec<Ledger>=sqlx::query_as("SELECT version,description,installed_on,success,checksum,execution_time FROM _sqlx_migrations ORDER BY version").fetch_all(reopened.pool()).await.unwrap();
    assert_eq!(repeated, upgraded);
    reopened.close().await;
    assert_eq!(
        std::fs::read(&original).unwrap(),
        original_bytes,
        "the sealed original fixture is never modified"
    );
}
