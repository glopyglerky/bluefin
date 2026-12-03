//! Additive device binding does not rewrite old invitations or migration history.
use ferrofin_db::Database;
use sqlx::{
    Row,
    migrate::Migrator,
    sqlite::{SqliteConnectOptions, SqlitePoolOptions},
};
use std::borrow::Cow;

static MIGRATOR: Migrator = sqlx::migrate!("./migrations");
type Ledger = (i64, String, String, bool, Vec<u8>, i64);
const LEGACY_USER: &str = "11111111-1111-4111-8111-111111111111";

async fn seed_owner(pool: &sqlx::SqlitePool) {
    sqlx::query(
        r#"INSERT INTO "Users" (
            "Id", "AuthenticationProviderId", "DisplayCollectionsView",
            "DisplayMissingEpisodes", "EnableAutoLogin", "EnableLocalPassword",
            "EnableNextEpisodeAutoPlay", "EnableUserPreferenceAccess",
            "HidePlayedInLatest", "InternalId", "InvalidLoginAttemptCount",
            "MaxActiveSessions", "MustUpdatePassword", "PasswordResetProviderId",
            "PlayDefaultAudioTrack", "RememberAudioSelections",
            "RememberSubtitleSelections", "RowVersion", "SubtitleMode",
            "SyncPlayAccess", "Username", "NormalizedUsername"
        ) VALUES (?1, 'auth', 0, 0, 0, 0, 0, 1, 0, 1, 0, 5, 0, 'reset',
            1, 1, 1, 0, 0, 0, 'fixture-owner', 'FIXTURE-OWNER')"#,
    )
    .bind(LEGACY_USER)
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn copied_version_57_device_approval_upgrade_preserves_rows_and_migration_history() {
    ferrofin_db::init_sqlite();
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("schema57.sqlite");
    let copy = dir.path().join("upgraded.sqlite");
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
                .filter(|m| m.version <= 57)
                .cloned()
                .collect(),
        ),
        ..Migrator::DEFAULT
    };
    previous.run(&before).await.unwrap();
    seed_owner(&before).await;
    sqlx::query("INSERT INTO BluefinMeshInvites(Id,Epoch,CapsuleHash,Intent,UserId,Expires,State) VALUES(?,?,?,'login',?,10000,'issued')")
        .bind(vec![1u8;32]).bind(vec![2u8;32]).bind(vec![3u8;32]).bind(LEGACY_USER).execute(&before).await.unwrap();
    let history:Vec<Ledger>=sqlx::query_as("SELECT version,description,installed_on,success,checksum,execution_time FROM _sqlx_migrations ORDER BY version")
        .fetch_all(&before).await.unwrap();
    assert_eq!(history.last().unwrap().0, 57);
    before.close().await;
    std::fs::copy(&original, &copy).unwrap();
    let original_bytes = std::fs::read(&original).unwrap();
    let upgraded = Database::connect(&format!("sqlite://{}", copy.display()))
        .await
        .unwrap();
    upgraded.run_migrations().await.unwrap();
    let row=sqlx::query("SELECT Id,Epoch,CapsuleHash,Intent,UserId,Expires,State,DeviceApprovalFingerprint FROM BluefinMeshInvites")
        .fetch_one(upgraded.pool()).await.unwrap();
    assert_eq!(row.get::<Vec<u8>, _>("Id"), vec![1u8; 32]);
    assert_eq!(row.get::<Vec<u8>, _>("Epoch"), vec![2u8; 32]);
    assert_eq!(row.get::<Vec<u8>, _>("CapsuleHash"), vec![3u8; 32]);
    assert_eq!(row.get::<String, _>("Intent"), "login");
    assert_eq!(row.get::<String, _>("UserId"), LEGACY_USER);
    assert_eq!(row.get::<i64, _>("Expires"), 10000);
    assert_eq!(row.get::<String, _>("State"), "issued");
    assert!(
        row.get::<Option<Vec<u8>>, _>("DeviceApprovalFingerprint")
            .is_none()
    );
    let old_history:Vec<Ledger>=sqlx::query_as("SELECT version,description,installed_on,success,checksum,execution_time FROM _sqlx_migrations WHERE version<=57 ORDER BY version")
        .fetch_all(upgraded.pool()).await.unwrap();
    assert_eq!(old_history, history);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT MAX(version) FROM _sqlx_migrations WHERE success=1")
            .fetch_one(upgraded.pool())
            .await
            .unwrap(),
        59
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT version FROM _sqlx_migrations WHERE version > 57 AND success=1 ORDER BY version"
        )
        .fetch_all(upgraded.pool())
        .await
        .unwrap(),
        vec![58, 59]
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM BluefinDeviceLinkState")
            .fetch_one(upgraded.pool())
            .await
            .unwrap(),
        0,
        "upgrading must not create a device identity or peer grants"
    );
    for sql in [
        "UPDATE BluefinMeshInvites SET DeviceApprovalFingerprint=zeroblob(31)",
        "UPDATE BluefinMeshInvites SET DeviceApprovalFingerprint=zeroblob(33)",
        "UPDATE BluefinMeshInvites SET Intent='signup',UserId=NULL,DeviceApprovalFingerprint=zeroblob(32)",
    ] {
        assert!(
            sqlx::query(sql).execute(upgraded.writer()).await.is_err(),
            "{sql}"
        );
    }
    sqlx::query("UPDATE BluefinMeshInvites SET DeviceApprovalFingerprint=?")
        .bind(vec![4u8; 32])
        .execute(upgraded.writer())
        .await
        .unwrap();
    assert!(
        previous.run(upgraded.pool()).await.is_err(),
        "old code must not pretend it understands migration 58"
    );
    assert_eq!(
        std::fs::read(&original).unwrap(),
        original_bytes,
        "the original source database remains untouched"
    );
}
