use crate::{
    auth::Caller,
    core::{now, post_message, write_audit},
    emit, AppState,
};
use rusqlite::params;
use std::time::Duration;

#[derive(Debug, PartialEq, Eq)]
pub struct UtcParts {
    pub minute: u32,
    pub hour: u32,
    pub day: u32,
    pub month: u32,
    /// 0 = Sunday .. 6 = Saturday
    pub weekday: u32,
}

/// Convert Unix epoch seconds to UTC calendar parts using Howard Hinnant's civil-from-days formula.
pub fn utc_parts(ts_secs: i64) -> UtcParts {
    let days = ts_secs.div_euclid(86_400);
    let secs_of_day = ts_secs.rem_euclid(86_400) as u32;
    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;
    // 1970-01-01 was Thursday (4 when 0 = Sunday).
    let weekday = (days + 4).rem_euclid(7) as u32;

    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u32; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let day = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let month = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]

    UtcParts {
        minute,
        hour,
        day,
        month,
        weekday,
    }
}

fn match_field(field: &str, value: u32, min: u32, max: u32) -> Result<bool, String> {
    let mut matched = false;
    for part in field.split(',') {
        let p = part.trim();
        if p.is_empty() {
            return Err(format!("field cron kosong: '{field}'"));
        }
        let (range_str, step) = match p.split_once('/') {
            Some((r, s)) => {
                let st: u32 = s
                    .parse()
                    .map_err(|_| format!("step cron tidak valid: '{s}'"))?;
                if st == 0 {
                    return Err("step cron tidak boleh 0".into());
                }
                (r, Some(st))
            }
            None => (p, None),
        };
        let (start, end) = if range_str == "*" {
            (min, max)
        } else if let Some((a, b)) = range_str.split_once('-') {
            let s: u32 = a
                .parse()
                .map_err(|_| format!("rentang awal cron tidak valid: '{a}'"))?;
            let e: u32 = b
                .parse()
                .map_err(|_| format!("rentang akhir cron tidak valid: '{b}'"))?;
            if s < min || e > max || s > e {
                return Err(format!("rentang cron di luar batas {min}..={max}: '{range_str}'"));
            }
            (s, e)
        } else {
            let v: u32 = range_str
                .parse()
                .map_err(|_| format!("nilai cron tidak valid: '{range_str}'"))?;
            if v < min || v > max {
                return Err(format!("nilai cron di luar batas {min}..={max}: {v}"));
            }
            if step.is_some() {
                (v, max)
            } else {
                (v, v)
            }
        };

        if value >= start && value <= end {
            match step {
                Some(st) if (value - start) % st == 0 => matched = true,
                None => matched = true,
                _ => {}
            }
        }
    }
    Ok(matched)
}

/// Evaluate a standard 5-field UTC cron expression (`min hour dom month dow`).
pub fn matches_expr(expr: &str, ts_secs: i64) -> Result<bool, String> {
    let fields: Vec<&str> = expr.split_whitespace().collect();
    if fields.len() != 5 {
        return Err(format!("ekspresi cron harus 5 field, dapat {}", fields.len()));
    }
    let parts = utc_parts(ts_secs);
    // Treat 7 as Sunday (0) in day-of-week field.
    let dow_field = fields[4].replace('7', "0");
    Ok(match_field(fields[0], parts.minute, 0, 59)?
        && match_field(fields[1], parts.hour, 0, 23)?
        && match_field(fields[2], parts.day, 1, 31)?
        && match_field(fields[3], parts.month, 1, 12)?
        && match_field(&dow_field, parts.weekday, 0, 6)?)
}

/// Check all enabled `workspace_crons` and execute any due for the current UTC minute.
/// Returns the number of cron jobs executed.
pub fn tick_due_crons(state: &AppState, now_secs: i64) -> usize {
    let cur_min = now_secs.div_euclid(60);
    let due: Vec<(i64, String, String, String)> = {
        let db = state.db.lock().unwrap();
        let mut stmt = match db.prepare(
            "SELECT id, name, expr, prompt, last_run FROM workspace_crons WHERE enabled = 1",
        ) {
            Ok(s) => s,
            Err(_) => return 0,
        };
        let rows = match stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<i64>>(4)?,
            ))
        }) {
            Ok(r) => r,
            Err(_) => return 0,
        };
        let mut out = Vec::new();
        for row in rows.flatten() {
            let (id, name, expr, prompt, last_run) = row;
            if let Some(lr) = last_run {
                if lr.div_euclid(60) == cur_min {
                    continue;
                }
            }
            if matches_expr(&expr, now_secs).unwrap_or(false) {
                out.push((id, name, expr, prompt));
            }
        }
        out
    };

    let mut fired = 0;
    let caller = Caller::Owner {
        actor: "cron".into(),
        is_admin: true,
    };
    for (id, name, _expr, prompt) in due {
        let body = format!("[cron: {name}] {prompt}");
        let posted = {
            let mut db = state.db.lock().unwrap();
            match post_message(&mut db, &caller, &body, None, None, Some("tim")) {
                Ok(msg) => {
                    let _ = db.execute(
                        "UPDATE workspace_crons SET last_run = ?1 WHERE id = ?2",
                        params![now_secs, id],
                    );
                    let _ = write_audit(
                        &db,
                        "cron",
                        "workspace.cron_executed",
                        "cron",
                        &id.to_string(),
                        serde_json::json!({"name": name, "message_id": msg.id}),
                    );
                    Some(msg)
                }
                Err(_) => None,
            }
        };
        if let Some(msg) = posted {
            emit(
                state,
                serde_json::json!({"type": "message", "message": msg}),
            );
            fired += 1;
        }
    }
    fired
}

pub fn spawn_cron_runner(state: AppState) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(30));
        // Skip immediate tick right at startup so boot remains crisp.
        interval.tick().await;
        loop {
            interval.tick().await;
            let _ = tick_due_crons(&state, now());
        }
    });
}
