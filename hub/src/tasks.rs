use crate::core::CoreError;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskStatus {
    Baru,
    Diambil,
    Dikerjakan,
    MenungguPersetujuan,
    Selesai,
    Ditolak,
    Terblokir,
}

impl TaskStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            TaskStatus::Baru => "baru",
            TaskStatus::Diambil => "diambil",
            TaskStatus::Dikerjakan => "dikerjakan",
            TaskStatus::MenungguPersetujuan => "menunggu_persetujuan",
            TaskStatus::Selesai => "selesai",
            TaskStatus::Ditolak => "ditolak",
            TaskStatus::Terblokir => "terblokir",
        }
    }
}

pub fn parse_status(s: &str) -> Result<TaskStatus, CoreError> {
    match s.trim().to_ascii_lowercase().as_str() {
        "baru" => Ok(TaskStatus::Baru),
        "diambil" => Ok(TaskStatus::Diambil),
        "dikerjakan" => Ok(TaskStatus::Dikerjakan),
        "menunggu_persetujuan" => Ok(TaskStatus::MenungguPersetujuan),
        "selesai" => Ok(TaskStatus::Selesai),
        "ditolak" => Ok(TaskStatus::Ditolak),
        "terblokir" => Ok(TaskStatus::Terblokir),
        other => Err(CoreError::BadRequest(format!("status tugas tidak dikenal: {other}"))),
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct TaskRecord {
    pub id: i64,
    pub code: String,
    pub title: String,
    pub detail: String,
    pub created_by: String,
    pub assignee: String,
    pub scope: String,
    pub status: String,
    pub deadline: Option<String>,
    pub result_url: Option<String>,
    pub reason: Option<String>,
    pub history: serde_json::Value,
    pub approval_decision_id: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Deserialize, Clone, Debug)]
pub struct CreateTaskInput {
    pub untuk: String,
    pub judul: String,
    pub detail: String,
    pub wilayah: String,
    pub deadline: Option<String>,
}

pub fn scope_allowed(scopes_json: &str, wilayah: &str) -> bool {
    let target = wilayah.trim().to_ascii_lowercase();
    if target.is_empty() {
        return false;
    }
    let scopes: Vec<String> = serde_json::from_str(scopes_json).unwrap_or_default();
    scopes
        .iter()
        .any(|s| s == "*" || s.eq_ignore_ascii_case(&target))
}

pub fn validate_agent_transition(
    from: TaskStatus,
    to: TaskStatus,
    reason: Option<&str>,
) -> Result<(), CoreError> {
    if to == TaskStatus::Selesai {
        return Err(CoreError::Forbidden(
            "agent tidak diizinkan memindahkan tugas ke selesai; wajib persetujuan pemilik".into(),
        ));
    }
    if matches!(to, TaskStatus::Ditolak | TaskStatus::Terblokir)
        && reason.map(|r| r.trim().is_empty()).unwrap_or(true)
    {
        return Err(CoreError::BadRequest(
            "alasan wajib diisi untuk status ditolak/terblokir".into(),
        ));
    }
    let allowed = matches!(
        (from, to),
        (TaskStatus::Baru, TaskStatus::Diambil)
            | (TaskStatus::Baru, TaskStatus::Ditolak)
            | (TaskStatus::Baru, TaskStatus::Terblokir)
            | (TaskStatus::Diambil, TaskStatus::Dikerjakan)
            | (TaskStatus::Diambil, TaskStatus::Terblokir)
            | (TaskStatus::Diambil, TaskStatus::Ditolak)
            | (TaskStatus::Dikerjakan, TaskStatus::MenungguPersetujuan)
            | (TaskStatus::Dikerjakan, TaskStatus::Terblokir)
            | (TaskStatus::Terblokir, TaskStatus::Dikerjakan)
            | (TaskStatus::Terblokir, TaskStatus::Ditolak)
    );
    if !allowed {
        return Err(CoreError::Conflict(format!(
            "transisi status tidak sah: {} -> {}",
            from.as_str(),
            to.as_str()
        )));
    }
    Ok(())
}
