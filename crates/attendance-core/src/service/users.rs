use serde::Serialize;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::domain::UserRole;
use crate::{AppError, Result};

#[derive(Debug, Serialize)]
pub struct User {
    pub id: Uuid,
    pub username: String,
    pub display_name: String,
    pub role: String,
    pub is_active: bool,
}

pub async fn list(pool: &PgPool) -> Result<Vec<User>> {
    Ok(sqlx::query("SELECT id, username, display_name, role, is_active FROM app_users ORDER BY display_name")
        .fetch_all(pool)
        .await?
        .iter()
        .map(|r| User {
            id: r.get("id"),
            username: r.get("username"),
            display_name: r.get("display_name"),
            role: r.get("role"),
            is_active: r.get("is_active"),
        })
        .collect())
}

/// Only an ADMIN can create users (e.g. branch managers who approve attendance).
pub async fn create(pool: &PgPool, acting_user: Uuid, username: &str, display_name: &str, role: &str) -> Result<Uuid> {
    let acting: Option<String> = sqlx::query_scalar("SELECT role FROM app_users WHERE id = $1 AND is_active")
        .bind(acting_user)
        .fetch_optional(pool)
        .await?;
    if acting.as_deref() != Some(UserRole::Admin.as_str()) {
        return Err(AppError::Forbidden("chỉ Quản trị mới được tạo người dùng".into()));
    }
    let role = UserRole::parse(role).ok_or_else(|| AppError::Validation(format!("vai trò không hợp lệ: {role}")))?;
    if username.trim().is_empty() || display_name.trim().is_empty() {
        return Err(AppError::Validation("cần nhập tên đăng nhập và tên hiển thị".into()));
    }
    Ok(sqlx::query_scalar("INSERT INTO app_users (username, display_name, role) VALUES ($1, $2, $3) RETURNING id")
        .bind(username.trim())
        .bind(display_name.trim())
        .bind(role.as_str())
        .fetch_one(pool)
        .await?)
}
