use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillDoc {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub content: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SkillError {
    NoFrontmatter,
    NoName,
}

impl std::fmt::Display for SkillError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SkillError::NoFrontmatter => write!(f, "SKILL.md harus diawali frontmatter di antara dua baris ---"),
            SkillError::NoName => write!(f, "SKILL.md tidak punya name"),
        }
    }
}

pub fn parse(text: &str) -> Result<SkillDoc, SkillError> {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let rest = text.strip_prefix("---\n").ok_or(SkillError::NoFrontmatter)?;
    let (head, body) = rest
        .split_once("\n---\n")
        .or_else(|| rest.strip_suffix("\n---").map(|head| (head, "")))
        .ok_or(SkillError::NoFrontmatter)?;
    let name = field(head, "name").filter(|n| !n.is_empty()).ok_or(SkillError::NoName)?;
    Ok(SkillDoc {
        name,
        description: field(head, "description").unwrap_or_default(),
        content: body.trim().to_string(),
    })
}

fn field(head: &str, key: &str) -> Option<String> {
    let mut lines = head.lines();
    let value = lines.find_map(|l| l.strip_prefix(key)?.strip_prefix(':'))?.trim();
    if matches!(value, ">" | ">-" | ">+" | "|" | "|-" | "|+") {
        let block: Vec<_> =
            lines.take_while(|l| l.is_empty() || l.starts_with([' ', '\t'])).map(str::trim).collect();
        let separator = if value.starts_with('>') { " " } else { "\n" };
        return Some(block.join(separator).trim().to_string());
    }
    if value.starts_with('"') {
        if let Ok(text) = serde_json::from_str::<String>(value) {
            return Some(text);
        }
    }
    if let Some(inner) = value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')) {
        return Some(inner.replace("''", "'"));
    }
    Some(value.to_string())
}

pub fn to_markdown(skill: &SkillDoc) -> String {
    let quote = |s: &str| serde_json::Value::from(s).to_string();
    format!(
        "---\nname: {}\ndescription: {}\n---\n\n{}\n",
        quote(&skill.name),
        quote(&skill.description),
        skill.content
    )
}

pub fn compose(skill: Option<&SkillDoc>, message: &str) -> String {
    match skill {
        Some(s) => format!("{}\n\n---\n\n{message}", s.content),
        None => message.to_string(),
    }
}

pub fn handoff(messages: &[(String, String)]) -> String {
    const INTRO: &str = "Lanjutkan percakapan ini dari akun lain:\n\n";
    if messages.is_empty() {
        return String::new();
    }
    let recent = &messages[messages.len().saturating_sub(12)..];
    let body = recent
        .iter()
        .map(|(role, text)| format!("{}: {text}", if role == "user" { "Saya" } else { "Agent" }))
        .collect::<Vec<_>>()
        .join("\n\n");
    let room = 8000 - INTRO.chars().count();
    let skip = body.chars().count().saturating_sub(room);
    INTRO.chars().chain(body.chars().skip(skip)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill(name: &str, description: &str, content: &str) -> SkillDoc {
        SkillDoc { name: name.into(), description: description.into(), content: content.into() }
    }

    #[test]
    fn skill_round_trip() {
        let s = skill("ringkas: \"cepat\"", "Baris: satu\nbaris 'dua' \\ #x", "# Judul\n\n---\n\nIsi: \"ok\"");
        let p = parse(&to_markdown(&s)).unwrap();
        assert_eq!(p, s);
    }

    #[test]
    fn folded_description() {
        let p = parse("---\nname: a\ndescription: >-\n  satu\n  dua\nversion: 1\n---\nIsi").unwrap();
        assert_eq!(p.description, "satu dua");
    }

    #[test]
    fn nested_keys_are_not_the_name() {
        assert_eq!(parse("---\nmetadata:\n  name: salah\n---\nIsi"), Err(SkillError::NoName));
        assert_eq!(parse("Isi saja"), Err(SkillError::NoFrontmatter));
    }

    #[test]
    fn compose_and_handoff() {
        let s = skill("a", "", "Jawab singkat.");
        assert_eq!(compose(Some(&s), "Halo"), "Jawab singkat.\n\n---\n\nHalo");
        assert_eq!(compose(None, "Halo"), "Halo");
        assert_eq!(handoff(&[]), "");
        let msgs: Vec<_> = (0..20).map(|i| ("user".to_string(), format!("pesan-{i}."))).collect();
        let out = handoff(&msgs);
        assert!(!out.contains("pesan-7."));
        assert!(out.contains("pesan-8.") && out.contains("pesan-19."));
    }
}
