//! Runner agent eksternal: API kompatibel OpenAI, Claude Code CLI, dan Codex CLI.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{io::AsyncWriteExt, process::Command};

const API_LIMIT: Duration = Duration::from_secs(120);
const CLI_LIMIT: Duration = Duration::from_secs(180);
const RULES: &str = "Anda anggota obrolan grup. Anda tidak punya alat apa pun. Jawab langsung dengan teks.";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExternalKind {
    Api,
    Claude,
    Codex,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExternalAgent {
    pub kind: ExternalKind,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
}

pub fn valid_url(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    let local = matches!(parsed.host_str(), Some("localhost" | "127.0.0.1"));
    (parsed.scheme() == "https" || (parsed.scheme() == "http" && local))
        && parsed.host_str().is_some()
}

fn problem(detail: &str) -> String {
    let detail: String = detail.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect();
    format!("agen: {detail}")
}

pub async fn ask(agent: &ExternalAgent, dir: &Path, text: &str) -> Result<String, String> {
    let answer = match agent.kind {
        ExternalKind::Api => call_api(agent, text).await?,
        ExternalKind::Claude => {
            let args = [
                "-p",
                "--tools",
                "",
                "--strict-mcp-config",
                "--setting-sources",
                "",
                "--disable-slash-commands",
                "--no-session-persistence",
                "--append-system-prompt",
                RULES,
            ];
            run_cli("claude", &args, &agent.model, dir, text).await?
        }
        ExternalKind::Codex => {
            let args = [
                "exec",
                "--sandbox",
                "read-only",
                "--ignore-user-config",
                "-c",
                "features.shell_tool=false",
                "-c",
                "features.unified_exec=false",
                "--skip-git-repo-check",
                "--ephemeral",
                "--color",
                "never",
            ];
            run_cli("codex", &args, &agent.model, dir, &format!("{RULES}\n\n{text}")).await?
        }
    };
    let trimmed = answer.trim();
    if trimmed.is_empty() {
        return Err("agen: jawabannya kosong".into());
    }
    Ok(trimmed.to_string())
}

async fn call_api(agent: &ExternalAgent, text: &str) -> Result<String, String> {
    if !valid_url(&agent.base_url) {
        return Err("url_tidak_valid".into());
    }
    let url = format!("{}/chat/completions", agent.base_url.trim_end_matches('/'));
    let body = json!({
        "model": agent.model,
        "messages": [
            { "role": "system", "content": RULES },
            { "role": "user", "content": text }
        ]
    });
    let client = reqwest::Client::builder()
        .timeout(API_LIMIT)
        .build()
        .map_err(|e| problem(&e.to_string()))?;
    let mut req = client.post(url).json(&body);
    if !agent.api_key.is_empty() {
        req = req.bearer_auth(&agent.api_key);
    }
    let res = req.send().await.map_err(|e| problem(&e.to_string()))?;
    let reply: Value = res.json().await.map_err(|e| problem(&e.to_string()))?;
    if let Some(content) = reply["choices"][0]["message"]["content"].as_str() {
        return Ok(content.to_string());
    }
    let err = &reply["error"];
    Err(problem(err["message"].as_str().or(err.as_str()).unwrap_or("jawaban API tidak dikenal")))
}

async fn run_cli(name: &str, args: &[&str], model: &str, dir: &Path, text: &str) -> Result<String, String> {
    let mut full_args = args.to_vec();
    if !model.is_empty() {
        full_args.extend(["--model", model]);
    }
    std::fs::create_dir_all(dir).map_err(|e| problem(&e.to_string()))?;
    let mut cmd = Command::new(name);
    cmd.args(&full_args)
        .kill_on_drop(true)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, _) in std::env::vars().filter(|(n, _)| n.starts_with("CLAUDECODE") || n.starts_with("CLAUDE_CODE_")) {
        cmd.env_remove(k);
    }
    let mut child = cmd.spawn().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => "agen_tidak_ada".into(),
        _ => problem(&e.to_string()),
    })?;
    let mut stdin = child.stdin.take().ok_or("agen: stdin tidak tersedia")?;
    let input = text.as_bytes().to_vec();
    let work = async move {
        let feed = async move { let _ = stdin.write_all(&input).await; };
        let ((), out) = tokio::join!(feed, child.wait_with_output());
        out
    };
    let out = tokio::time::timeout(CLI_LIMIT, work).await.map_err(|_| "waktu_habis")?;
    let out = out.map_err(|e| problem(&e.to_string()))?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    if out.status.success() {
        return Ok(stdout);
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    Err(problem(if stderr.trim().is_empty() { &stdout } else { &stderr }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_or_localhost_allowed() {
        for url in ["https://api.openai.com/v1", "http://localhost:11434/v1", "http://127.0.0.1:8080/v1"] {
            assert!(valid_url(url), "{url}");
        }
        for url in ["http://api.openai.com/v1", "http://localhost.evil.example", "file:///etc/passwd", ""] {
            assert!(!valid_url(url), "{url}");
        }
    }
}
