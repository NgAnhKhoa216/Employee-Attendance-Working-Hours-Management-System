//! Tauri command layer: thin wrappers over `attendance_core` services.

use std::path::PathBuf;

use attendance_core::approval::ApprovalRequest;
use attendance_core::excel::ColumnMapping;
use attendance_core::service::reconciliation::{self as recon, ReconDetail, ReconFilter, ReconList};
use attendance_core::service::{import, reports, users};
use attendance_core::{AppError, MIGRATOR};
use serde::{Deserialize, Serialize};
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use tauri::{AppHandle, Manager, State};
use tokio::sync::RwLock;
use uuid::Uuid;

const DEFAULT_DATABASE_URL: &str = "postgres://postgres@localhost:5432/cham_cong";

#[derive(Default)]
struct Db(RwLock<Option<PgPool>>);

type CmdResult<T> = Result<T, AppError>;

impl Db {
    async fn pool(&self) -> CmdResult<PgPool> {
        self.0
            .read()
            .await
            .clone()
            .ok_or_else(|| AppError::InvalidState("Database is not connected. Open Settings to configure it.".into()))
    }
}

#[derive(Serialize, Deserialize)]
struct DbConfig {
    url: String,
}

fn config_path(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_config_dir().ok().map(|d| d.join("database.json"))
}

fn configured_url(app: &AppHandle) -> String {
    if let Ok(url) = std::env::var("DATABASE_URL") {
        return url;
    }
    config_path(app)
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str::<DbConfig>(&s).ok())
        .map(|c| c.url)
        .unwrap_or_else(|| DEFAULT_DATABASE_URL.to_string())
}

async fn connect(url: &str) -> CmdResult<PgPool> {
    let pool = PgPoolOptions::new().max_connections(5).connect(url).await?;
    MIGRATOR.run(&pool).await.map_err(|e| AppError::InvalidState(format!("Migration failed: {e}")))?;
    Ok(pool)
}

#[derive(Serialize)]
struct DbStatus {
    connected: bool,
    /// URL without password.
    url: String,
    error: Option<String>,
}

fn redact(url: &str) -> String {
    match (url.find("://"), url.rfind('@')) {
        (Some(s), Some(at)) if at > s => {
            let creds = &url[s + 3..at];
            let user = creds.split(':').next().unwrap_or("");
            format!("{}{}@{}", &url[..s + 3], user, &url[at + 1..])
        }
        _ => url.to_string(),
    }
}

#[tauri::command]
async fn db_status(app: AppHandle, db: State<'_, Db>) -> CmdResult<DbStatus> {
    let url = configured_url(&app);
    if db.0.read().await.is_some() {
        return Ok(DbStatus { connected: true, url: redact(&url), error: None });
    }
    match connect(&url).await {
        Ok(pool) => {
            *db.0.write().await = Some(pool);
            Ok(DbStatus { connected: true, url: redact(&url), error: None })
        }
        Err(e) => Ok(DbStatus { connected: false, url: redact(&url), error: Some(e.to_string()) }),
    }
}

#[tauri::command]
async fn set_database_url(app: AppHandle, db: State<'_, Db>, url: String) -> CmdResult<DbStatus> {
    let pool = connect(&url).await?;
    if let Some(p) = config_path(&app) {
        let _ = std::fs::create_dir_all(p.parent().unwrap());
        std::fs::write(&p, serde_json::to_string(&DbConfig { url: url.clone() }).unwrap())
            .map_err(|e| AppError::InvalidState(format!("Cannot save settings: {e}")))?;
    }
    *db.0.write().await = Some(pool);
    Ok(DbStatus { connected: true, url: redact(&url), error: None })
}

#[tauri::command]
async fn list_users(db: State<'_, Db>) -> CmdResult<Vec<users::User>> {
    users::list(&db.pool().await?).await
}

#[tauri::command]
async fn create_user(db: State<'_, Db>, acting_user: Uuid, username: String, display_name: String, role: String) -> CmdResult<Uuid> {
    users::create(&db.pool().await?, acting_user, &username, &display_name, &role).await
}

#[tauri::command]
async fn import_preview(db: State<'_, Db>, path: String, mapping: Option<ColumnMapping>) -> CmdResult<import::ImportPreview> {
    import::preview(&db.pool().await?, path.as_ref(), &mapping.unwrap_or_default()).await
}

#[tauri::command]
async fn import_commit(db: State<'_, Db>, path: String, mapping: Option<ColumnMapping>, user_id: Uuid) -> CmdResult<import::ImportResult> {
    import::commit(&db.pool().await?, path.as_ref(), &mapping.unwrap_or_default(), user_id).await
}

#[tauri::command]
async fn reconciliation_list(db: State<'_, Db>, filter: ReconFilter) -> CmdResult<ReconList> {
    recon::list(&db.pool().await?, &filter).await
}

#[tauri::command]
async fn reconciliation_detail(db: State<'_, Db>, id: Uuid) -> CmdResult<ReconDetail> {
    recon::detail(&db.pool().await?, id).await
}

#[tauri::command]
async fn reconciliation_approve(db: State<'_, Db>, id: Uuid, user_id: Uuid, request: ApprovalRequest) -> CmdResult<Uuid> {
    recon::approve(&db.pool().await?, id, user_id, &request).await
}

#[tauri::command]
async fn reconciliation_keep_pending(db: State<'_, Db>, id: Uuid, user_id: Uuid, note: Option<String>) -> CmdResult<()> {
    recon::keep_pending(&db.pool().await?, id, user_id, note.as_deref()).await
}

#[tauri::command]
async fn reconciliation_reject(db: State<'_, Db>, id: Uuid, user_id: Uuid, reason: String) -> CmdResult<()> {
    recon::reject(&db.pool().await?, id, user_id, &reason).await
}

#[tauri::command]
async fn reconciliation_reopen(db: State<'_, Db>, id: Uuid, user_id: Uuid, reason: String) -> CmdResult<()> {
    recon::reopen(&db.pool().await?, id, user_id, &reason).await
}

#[tauri::command]
async fn working_hours_report(db: State<'_, Db>, filter: ReconFilter) -> CmdResult<reports::WorkingHoursReport> {
    reports::working_hours(&db.pool().await?, &filter).await
}

#[tauri::command]
async fn dashboard(db: State<'_, Db>, filter: ReconFilter) -> CmdResult<reports::Dashboard> {
    reports::dashboard(&db.pool().await?, &filter).await
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(Db::default())
        .invoke_handler(tauri::generate_handler![
            db_status,
            set_database_url,
            list_users,
            create_user,
            import_preview,
            import_commit,
            reconciliation_list,
            reconciliation_detail,
            reconciliation_approve,
            reconciliation_keep_pending,
            reconciliation_reject,
            reconciliation_reopen,
            working_hours_report,
            dashboard,
        ])
        .run(tauri::generate_context!())
        .expect("error while running the application");
}
