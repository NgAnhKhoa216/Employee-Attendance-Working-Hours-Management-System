//! Tauri command layer: thin wrappers over `attendance_core` services.

use std::path::PathBuf;

use attendance_core::approval::ApprovalRequest;
use attendance_core::excel::ColumnMapping;
use attendance_core::service::reconciliation::{self as recon, ReconDetail, ReconFilter, ReconList};
use attendance_core::service::schedule::{self, Roster, ShiftTemplate};
use attendance_core::service::{import, monitoring, reports, users};
use attendance_core::{AppError, MIGRATOR};
use serde::{Deserialize, Serialize};
use std::time::Duration;

use postgresql_embedded::{PostgreSQL, Settings};
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use tauri::{AppHandle, Manager, State};
use tokio::sync::{Mutex, RwLock};
use uuid::Uuid;

const EMBEDDED_DB: &str = "cham_cong";

/// `pool` is the live connection; `embedded` keeps the built-in server alive (stopped on drop/exit).
#[derive(Default)]
struct Db {
    pool: RwLock<Option<PgPool>>,
    embedded: Mutex<Option<PostgreSQL>>,
}

type CmdResult<T> = Result<T, AppError>;

impl Db {
    async fn pool(&self) -> CmdResult<PgPool> {
        self.pool
            .read()
            .await
            .clone()
            .ok_or_else(|| AppError::InvalidState("Chưa kết nối cơ sở dữ liệu. Vào Cài đặt để thiết lập.".into()))
    }
}

#[derive(Serialize, Deserialize)]
struct DbConfig {
    url: String,
}

fn config_path(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_config_dir().ok().map(|d| d.join("database.json"))
}

/// An external server chosen by DATABASE_URL or in Settings; None means the built-in database.
fn configured_url(app: &AppHandle) -> Option<String> {
    std::env::var("DATABASE_URL").ok().or_else(|| {
        config_path(app)
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str::<DbConfig>(&s).ok())
            .map(|c| c.url)
    })
}

/// Starts the PostgreSQL server bundled in the app, with its data in the app data folder.
async fn start_embedded(dir: PathBuf, db: &Db) -> CmdResult<String> {
    let mut slot = db.embedded.lock().await;
    if let Some(pg) = slot.as_ref() {
        return Ok(pg.settings().url(EMBEDDED_DB));
    }
    let err = |e: &dyn std::fmt::Display| AppError::InvalidState(format!("Không khởi động được cơ sở dữ liệu có sẵn: {e}"));
    std::fs::create_dir_all(&dir).map_err(|e| err(&e))?;
    // The password is fixed at first initialisation, so it must survive restarts.
    let pass_path = dir.join("db-password");
    let password = match std::fs::read_to_string(&pass_path) {
        Ok(p) if !p.trim().is_empty() => p.trim().to_string(),
        _ => {
            let p = Uuid::new_v4().simple().to_string();
            std::fs::write(&pass_path, &p).map_err(|e| err(&e))?;
            p
        }
    };
    let settings = Settings {
        installation_dir: dir.join("postgresql"),
        data_dir: dir.join("pgdata"),
        password_file: dir.join(".pgpass"),
        password,
        temporary: false,
        timeout: Some(Duration::from_secs(60)),
        ..Settings::default()
    };
    let mut pg = PostgreSQL::new(settings);
    pg.setup().await.map_err(|e| err(&e))?;
    pg.start().await.map_err(|e| err(&e))?;
    if !pg.database_exists(EMBEDDED_DB).await.map_err(|e| err(&e))? {
        pg.create_database(EMBEDDED_DB).await.map_err(|e| err(&e))?;
    }
    let url = pg.settings().url(EMBEDDED_DB);
    *slot = Some(pg);
    Ok(url)
}

async fn connect(url: &str) -> CmdResult<PgPool> {
    let pool = PgPoolOptions::new()
        .max_connections(5)
        .acquire_timeout(Duration::from_secs(10))
        .connect(url)
        .await
        .map_err(friendly)?;
    MIGRATOR.run(&pool).await.map_err(|e| AppError::InvalidState(format!("Cập nhật cấu trúc dữ liệu thất bại: {e}")))?;
    Ok(pool)
}

fn friendly(e: sqlx::Error) -> AppError {
    match &e {
        sqlx::Error::PoolTimedOut | sqlx::Error::Io(_) => AppError::InvalidState(
            "Không kết nối được máy chủ PostgreSQL ở địa chỉ này. Hãy cài PostgreSQL (hoặc bật dịch vụ) và kiểm tra host, cổng.".into(),
        ),
        sqlx::Error::Database(d) if d.code().as_deref() == Some("28P01") => {
            AppError::InvalidState("PostgreSQL từ chối tên đăng nhập hoặc mật khẩu.".into())
        }
        _ => AppError::Db(e),
    }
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

const BUILTIN_LABEL: &str = "có sẵn trên máy này";

#[tauri::command]
async fn db_status(app: AppHandle, db: State<'_, Db>) -> CmdResult<DbStatus> {
    let external = configured_url(&app);
    let label = external.as_deref().map(redact).unwrap_or_else(|| BUILTIN_LABEL.into());
    if db.pool.read().await.is_some() {
        return Ok(DbStatus { connected: true, url: label, error: None });
    }
    let result = match external {
        Some(url) => connect(&url).await,
        None => match app.path().app_data_dir() {
            Ok(dir) => match start_embedded(dir, &db).await {
                Ok(url) => connect(&url).await,
                Err(e) => Err(e),
            },
            Err(e) => Err(AppError::InvalidState(e.to_string())),
        },
    };
    match result {
        Ok(pool) => {
            *db.pool.write().await = Some(pool);
            Ok(DbStatus { connected: true, url: label, error: None })
        }
        Err(e) => Ok(DbStatus { connected: false, url: label, error: Some(e.to_string()) }),
    }
}

/// Switches to an external PostgreSQL server; an empty URL switches back to the built-in database.
#[tauri::command]
async fn set_database_url(app: AppHandle, db: State<'_, Db>, url: String) -> CmdResult<DbStatus> {
    let path = config_path(&app).ok_or_else(|| AppError::InvalidState("Không tìm thấy thư mục cấu hình".into()))?;
    if url.trim().is_empty() {
        let _ = std::fs::remove_file(&path);
        *db.pool.write().await = None;
        return db_status(app, db).await;
    }
    let pool = connect(&url).await?;
    let _ = std::fs::create_dir_all(path.parent().unwrap());
    std::fs::write(&path, serde_json::to_string(&DbConfig { url: url.clone() }).unwrap())
        .map_err(|e| AppError::InvalidState(format!("Không lưu được cài đặt: {e}")))?;
    *db.pool.write().await = Some(pool);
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

#[tauri::command]
async fn shift_templates(db: State<'_, Db>) -> CmdResult<Vec<ShiftTemplate>> {
    schedule::templates(&db.pool().await?).await
}

#[tauri::command]
async fn save_shift_template(db: State<'_, Db>, user_id: Uuid, template: ShiftTemplate) -> CmdResult<Uuid> {
    schedule::save_template(&db.pool().await?, user_id, &template).await
}

#[tauri::command]
async fn shift_roster(db: State<'_, Db>, month: String) -> CmdResult<Roster> {
    schedule::roster(&db.pool().await?, &month).await
}

#[tauri::command]
async fn assign_shifts(
    db: State<'_, Db>,
    user_id: Uuid,
    employee_ids: Vec<String>,
    dates: Vec<chrono::NaiveDate>,
    template_id: Option<Uuid>,
) -> CmdResult<u64> {
    schedule::assign(&db.pool().await?, user_id, &employee_ids, &dates, template_id).await
}

#[tauri::command]
async fn attendance_monitor(db: State<'_, Db>, filter: ReconFilter) -> CmdResult<monitoring::MonitorReport> {
    monitoring::monitor(&db.pool().await?, &filter).await
}

#[tauri::command]
async fn copy_previous_week(db: State<'_, Db>, user_id: Uuid, week_start: chrono::NaiveDate, employee_ids: Option<Vec<String>>) -> CmdResult<u64> {
    schedule::copy_previous_week(&db.pool().await?, user_id, week_start, employee_ids.as_deref()).await
}

#[tauri::command]
async fn excuse_day(db: State<'_, Db>, user_id: Uuid, employee_id: String, date: chrono::NaiveDate, note: Option<String>) -> CmdResult<()> {
    monitoring::excuse(&db.pool().await?, user_id, &employee_id, date, note.as_deref()).await
}

#[tauri::command]
async fn export_monitor(db: State<'_, Db>, filter: ReconFilter, path: String) -> CmdResult<()> {
    let report = monitoring::monitor(&db.pool().await?, &filter).await?;
    monitoring::export_xlsx(&report, path.as_ref())
}

#[tauri::command]
async fn import_batches(db: State<'_, Db>) -> CmdResult<Vec<import::ImportBatch>> {
    import::batches(&db.pool().await?).await
}

#[tauri::command]
async fn delete_import(db: State<'_, Db>, user_id: Uuid, batch_id: Uuid, dry_run: bool) -> CmdResult<import::DeleteResult> {
    import::delete_batch(&db.pool().await?, user_id, batch_id, dry_run).await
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
            shift_templates,
            save_shift_template,
            shift_roster,
            assign_shifts,
            attendance_monitor,
            copy_previous_week,
            excuse_day,
            export_monitor,
            import_batches,
            delete_import,
        ])
        .build(tauri::generate_context!())
        .expect("error while building the application")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                // Stop the built-in PostgreSQL server (its Drop runs pg_ctl stop).
                let db = app.state::<Db>();
                drop(tauri::async_runtime::block_on(db.embedded.lock()).take());
            }
        });
}

#[cfg(test)]
mod tests {
    /// Downloads nothing: the PostgreSQL binaries are bundled at build time.
    #[tokio::test]
    async fn builtin_database_starts_migrates_and_restarts() {
        assert!(super::connect("postgres://postgres@127.0.0.1:1/x").await.unwrap_err().to_string().contains("Không kết nối được"));
        let dir = tempfile::tempdir().unwrap();
        for _ in 0..2 {
            let db = super::Db::default();
            let url = super::start_embedded(dir.path().to_path_buf(), &db).await.unwrap();
            let pool = super::connect(&url).await.unwrap();
            let users: i64 = sqlx::query_scalar("SELECT count(*) FROM app_users").fetch_one(&pool).await.unwrap();
            assert_eq!(users, 1);
            pool.close().await;
        } // Db dropped -> server stopped; second loop restarts on the same data with the saved password
    }
}
