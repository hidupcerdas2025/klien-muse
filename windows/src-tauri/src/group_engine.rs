use crate::models::{
  now_ms, ExternalAgentRecord, GroupChatRecord, MemberKey, MuseAccountRecord, PluginRecord,
  PluginWebhookAction, SkillRecord,
};
use futures_util::StreamExt;
use serde_json::Value;
use std::fs;
use std::path::Path;
use std::time::Duration;
use tokio::process::Command;

#[derive(Debug, Clone)]
pub struct EligibleMember {
  pub key: MemberKey,
  pub alias: String,
}

#[derive(Debug, Clone)]
pub struct ParsedMentions {
  pub keys: Vec<MemberKey>,
  pub channels: Vec<String>,
  pub mention_all: bool,
}

#[derive(Debug, Clone)]
pub struct AccountQuotaEval {
  pub depleted: bool,
  pub sticky_ok: bool,
  pub tier: i32,
  pub effective_used_percent: i32,
}

#[derive(Debug, Clone)]
pub struct BuiltGroupPrompt {
  pub system_prompt: String,
  pub user_prompt: String,
  pub combined_web_prompt: String,
}

pub fn evaluate_account_quota(acc: &MuseAccountRecord) -> AccountQuotaEval {
  if let Some(d) = &acc.quota_detail {
    if d.plan_value.contains("无限") {
      return AccountQuotaEval {
        depleted: false,
        sticky_ok: true,
        tier: 0,
        effective_used_percent: 0,
      };
    }
    if let Some(p) = d.plan_used_percent {
      if p < 100 {
        return AccountQuotaEval {
          depleted: false,
          sticky_ok: p <= 92,
          tier: 1,
          effective_used_percent: p,
        };
      }
      if let Some(e) = d.extra_used_percent {
        if e < 100 {
          return AccountQuotaEval {
            depleted: false,
            sticky_ok: e <= 95,
            tier: 2,
            effective_used_percent: e,
          };
        }
      }
      return AccountQuotaEval {
        depleted: true,
        sticky_ok: false,
        tier: 4,
        effective_used_percent: 100,
      };
    }
    return AccountQuotaEval {
      depleted: false,
      sticky_ok: true,
      tier: 3,
      effective_used_percent: 45,
    };
  }
  if let Some(pct) = acc.quota_percent {
    let used = (100 - pct).clamp(0, 100);
    return AccountQuotaEval {
      depleted: used >= 100,
      sticky_ok: used <= 92,
      tier: if used < 100 { 1 } else { 4 },
      effective_used_percent: used,
    };
  }
  AccountQuotaEval {
    depleted: false,
    sticky_ok: true,
    tier: 3,
    effective_used_percent: 50,
  }
}

#[derive(Clone)]
enum MentionKind {
  All,
  Channel(String),
  Member(MemberKey),
}

/// Cocokkan @mention dengan batas kata dan alias terpanjang dulu:
/// "@allocation" tidak memicu @all, "@Ani" tidak memanggil anggota "An",
/// dan "@musefoo" bukan kanal @Muse. Mention di tengah kata (mis. alamat
/// email) juga tidak dihitung.
pub fn parse_at_mentions(text: &str, eligible: &[EligibleMember]) -> ParsedMentions {
  let mut candidates: Vec<(String, MentionKind)> = vec![
    ("all".to_string(), MentionKind::All),
    ("全体".to_string(), MentionKind::All),
    ("所有人".to_string(), MentionKind::All),
    ("muse".to_string(), MentionKind::Channel("muse".to_string())),
  ];
  for m in eligible {
    let alias = m.alias.trim();
    if !alias.is_empty() {
      candidates.push((alias.to_string(), MentionKind::Member(m.key.clone())));
    }
  }
  // Alias terpanjang dulu supaya yang pendek tidak mencuri awalan yang panjang.
  candidates.sort_by_key(|(alias, _)| std::cmp::Reverse(alias.chars().count()));

  let chars: Vec<char> = text.chars().collect();
  let mut keys: Vec<MemberKey> = Vec::new();
  let mut channels: Vec<String> = Vec::new();
  let mut mention_all = false;
  let mut i = 0usize;
  while i < chars.len() {
    if chars[i] != '@' {
      i += 1;
      continue;
    }
    // Batas kata sebelum '@': bukan di tengah kata/alamat email.
    if i > 0 && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '_') {
      i += 1;
      continue;
    }
    // Cari kecocokan terpanjang di posisi ini (boleh lebih dari satu bila
    // panjangnya sama, mis. anggota bernama "Muse" dan kanal @Muse).
    let mut best_len = 0usize;
    let mut best: Vec<MentionKind> = Vec::new();
    for (alias, kind) in &candidates {
      let alias_chars: Vec<char> = alias.chars().collect();
      let end = i + 1 + alias_chars.len();
      if end > chars.len() || alias_chars.len() < best_len {
        continue;
      }
      let matched = alias_chars.iter().enumerate().all(|(j, ac)| {
        chars[i + 1 + j]
          .to_lowercase()
          .eq(ac.to_lowercase())
      });
      if !matched {
        continue;
      }
      // Batas kata sesudah mention: hanya wajib bila alias berakhir huruf/
      // angka ASCII (bahasa tanpa spasi seperti Mandarin dikecualikan).
      let last = alias_chars[alias_chars.len() - 1];
      if last.is_ascii_alphanumeric()
        && end < chars.len()
        && (chars[end].is_ascii_alphanumeric() || chars[end] == '_')
      {
        continue;
      }
      if alias_chars.len() > best_len {
        best_len = alias_chars.len();
        best.clear();
      }
      best.push(kind.clone());
    }
    if best_len == 0 {
      i += 1;
      continue;
    }
    for kind in best {
      match kind {
        MentionKind::All => mention_all = true,
        MentionKind::Channel(ch) => {
          if !channels.contains(&ch) {
            channels.push(ch);
          }
        }
        MentionKind::Member(k) => {
          if !keys.contains(&k) {
            keys.push(k);
          }
        }
      }
    }
    i += 1 + best_len;
  }
  if mention_all {
    return ParsedMentions {
      keys: vec![],
      channels: vec![],
      mention_all: true,
    };
  }
  ParsedMentions {
    keys,
    channels,
    mention_all: false,
  }
}

pub fn build_review_stage_instruction(
  stage: &str,
  draft_text: &str,
  draft_author: &str,
  critiques: &[(String, String)],
) -> String {
  match stage {
    "draft" => "Kamu bertugas membuat [Draf Awal] ronde ini: beri jawaban versi pertama yang jelas, lengkap, dan terstruktur agar mudah ditinjau anggota lain.".into(),
    "critique" => format!(
      "Kamu bertugas melakukan [Tinjauan Silang] ronde ini: berikut draf dari \"{draft_author}\", fokus tunjukkan yang terlewat, kesalahan fakta, risiko kasus tepi, atau alternatif yang lebih baik, dan beri saran perbaikan konkret:\n---\n{}\n---",
      draft_text.chars().take(3200).collect::<String>()
    ),
    _ => {
      let mut block = format!(
        "Kamu bertugas membuat [Final Terpadu] ronde ini: serap draf awal dan semua masukan tinjauan, keluarkan solusi final yang lengkap dan siap dijalankan.\n[Draf Awal · {draft_author}]:\n{}\n",
        draft_text.chars().take(2400).collect::<String>()
      );
      for (author, txt) in critiques {
        block.push_str(&format!(
          "\n[Tinjauan · {author}]:\n{}\n",
          txt.chars().take(1600).collect::<String>()
        ));
      }
      block
    }
  }
}

pub fn build_group_member_prompt(
  group: &GroupChatRecord,
  member_key: &MemberKey,
  member_alias: &str,
  eligible: &[EligibleMember],
  raw_user_content: &str,
  stage_instruction: Option<&str>,
  include_knowledge: bool,
  hop_depth: i32,
) -> BuiltGroupPrompt {
  let mut sys_parts: Vec<String> = Vec::new();
  if let Some(role) = group
    .member_roles
    .iter()
    .find(|r| &r.member == member_key)
    .map(|r| r.role.trim())
    .filter(|r| !r.is_empty())
  {
    sys_parts.push(format!("[Peran Kamu]\n{role}"));
  }
  if include_knowledge {
    if !group.shared_context.trim().is_empty() {
      sys_parts.push(format!(
        "[Konteks Bersama Grup]\n{}",
        group.shared_context.trim().chars().take(3600).collect::<String>()
      ));
    }
    let enabled_skills: Vec<String> = group
      .shared_skills
      .iter()
      .filter(|s| s.enabled && !s.content.trim().is_empty())
      .map(|s| format!("### {}\n{}", s.name, s.content.trim()))
      .collect();
    if !enabled_skills.is_empty() {
      sys_parts.push(format!("[Skill Bersama Aktif]\n{}", enabled_skills.join("\n\n")));
    }
  }
  if group.workflow_mode == "a2a_relay" && hop_depth < group.max_relay_hops {
    let peers: Vec<String> = eligible
      .iter()
      .filter(|m| &m.key != member_key)
      .map(|m| format!("@{}", m.alias))
      .collect();
    if !peers.is_empty() {
      sys_parts.push(format!(
        "[Estafet Kolaborasi A2A]\nKamu anggota grup \"{member_alias}\". Bila langkah berikutnya perlu diserahkan ke anggota lain, @-mention anggota itu di akhir balasanmu (pilihan: {}).",
        peers.join(" ")
      ));
    }
  }

  let system_prompt = sys_parts.join("\n\n");
  let mut user_parts = Vec::new();
  if let Some(st) = stage_instruction {
    if !st.trim().is_empty() {
      user_parts.push(format!("[Instruksi Tahap]\n{}", st.trim()));
    }
  }
  user_parts.push(format!("[Pertanyaan Saat Ini]\n{}", raw_user_content.trim()));
  let user_prompt = user_parts.join("\n\n");

  let mut web_parts = Vec::new();
  if !system_prompt.is_empty() {
    web_parts.push(system_prompt.clone());
  }
  web_parts.push(user_prompt.clone());
  web_parts.push("(Jawab langsung \"Pertanyaan Saat Ini\", jangan ulangi judul dalam kurung siku di atas)".into());

  BuiltGroupPrompt {
    system_prompt,
    user_prompt,
    combined_web_prompt: web_parts.join("\n\n"),
  }
}

pub fn summarize_latest_round(group: &GroupChatRecord) -> Option<String> {
  let last_user_idx = group.messages.iter().rposition(|m| m.role == "user")?;
  let q = group.messages[last_user_idx].content.trim();
  let replies: Vec<String> = group.messages[last_user_idx + 1..]
    .iter()
    .filter(|m| m.role == "assistant" && m.status == "done" && !m.content.trim().is_empty())
    .map(|m| {
      format!(
        "- **{}**：{}",
        m.sender_name,
        m.content.trim().chars().take(480).collect::<String>()
      )
    })
    .collect();
  if replies.is_empty() {
    return None;
  }
  Some(format!("### Topik: {q}\n{}", replies.join("\n")))
}

pub async fn execute_openai_api_turn<F>(
  agent: &ExternalAgentRecord,
  system_prompt: &str,
  user_prompt: &str,
  mut on_partial: F,
) -> Result<String, String>
where
  F: FnMut(String),
{
  let base = agent
    .base_url
    .as_deref()
    .unwrap_or("https://api.openai.com/v1")
    .trim()
    .trim_end_matches('/');
  let endpoint = if base.ends_with("/chat/completions") {
    base.to_string()
  } else {
    format!("{base}/chat/completions")
  };
  let model = agent
    .model
    .as_deref()
    .unwrap_or("gpt-4o-mini")
    .trim();
  let mut messages = Vec::new();
  if !system_prompt.trim().is_empty() {
    messages.push(serde_json::json!({ "role": "system", "content": system_prompt }));
  }
  messages.push(serde_json::json!({ "role": "user", "content": user_prompt }));
  let body = serde_json::json!({
    "model": model,
    "messages": messages,
    "stream": true
  });
  let client = reqwest::Client::builder()
    .timeout(Duration::from_secs(120))
    .build()
    .map_err(|e| e.to_string())?;
  let mut req = client.post(&endpoint).json(&body);
  if let Some(key) = &agent.api_key {
    if !key.trim().is_empty() {
      req = req.bearer_auth(key.trim());
    }
  }
  let resp = req.send().await.map_err(|e| format!("API 请求失败：{e}"))?;
  if !resp.status().is_success() {
    let code = resp.status().as_u16();
    let txt = resp.text().await.unwrap_or_default();
    return Err(format!(
      "API 返回 HTTP {code}：{}",
      txt.chars().take(180).collect::<String>()
    ));
  }

  let mut full = String::new();
  let mut buf = String::new();
  let mut stream = resp.bytes_stream();
  while let Some(chunk) = stream.next().await {
    let bytes = chunk.map_err(|e| e.to_string())?;
    buf.push_str(&String::from_utf8_lossy(&bytes));
    while let Some(pos) = buf.find('\n') {
      let line = buf[..pos].trim().to_string();
      buf = buf[pos + 1..].to_string();
      if let Some(data) = line.strip_prefix("data:") {
        let d = data.trim();
        if d == "[DONE]" || d.is_empty() {
          continue;
        }
        if let Ok(val) = serde_json::from_str::<Value>(d) {
          if let Some(delta) = val
            .pointer("/choices/0/delta/content")
            .and_then(|v| v.as_str())
          {
            full.push_str(delta);
            on_partial(full.clone());
          }
        }
      }
    }
  }
  if full.trim().is_empty() {
    return Err("API 未返回有效文本内容".into());
  }
  Ok(full)
}

pub async fn execute_local_cli_turn<F>(
  agent: &ExternalAgentRecord,
  full_prompt: &str,
  mut on_partial: F,
) -> Result<String, String>
where
  F: FnMut(String),
{
  let cmd_name = agent
    .command
    .as_deref()
    .map(str::trim)
    .filter(|s| !s.is_empty())
    .ok_or_else(|| "未配置本地 CLI 命令".to_string())?;
  let mut args: Vec<String> = Vec::new();
  let mut substituted = false;
  for a in &agent.args {
    if a.contains("{{prompt}}") {
      args.push(a.replace("{{prompt}}", full_prompt));
      substituted = true;
    } else {
      args.push(a.clone());
    }
  }
  if !substituted {
    args.push(full_prompt.to_string());
  }
  let mut cmd = Command::new(cmd_name);
  cmd.args(&args);
  if let Some(wd) = &agent.workdir {
    if !wd.trim().is_empty() {
      cmd.current_dir(wd.trim());
    }
  }
  let output = tokio::time::timeout(Duration::from_secs(120), cmd.output())
    .await
    .map_err(|_| "本地 CLI 执行超时".to_string())?
    .map_err(|e| format!("启动 CLI 失败：{e}"))?;
  let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
  let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
  if !output.status.success() && stdout.is_empty() {
    return Err(if stderr.is_empty() {
      format!("CLI 退出码 {:?}", output.status.code())
    } else {
      stderr
    });
  }
  on_partial(stdout.clone());
  Ok(stdout)
}

pub async fn execute_plugin_webhook(
  action: &PluginWebhookAction,
  input: &str,
  account: &str,
  url_str: &str,
) -> Result<String, String> {
  if !action.url.starts_with("https://") && !action.url.starts_with("http://127.0.0.1") && !action.url.starts_with("http://localhost") {
    return Err("Webhook 仅允许 HTTPS 或本机回环地址".into());
  }
  let client = reqwest::Client::builder()
    .timeout(Duration::from_secs(20))
    .build()
    .map_err(|e| e.to_string())?;
  let method = reqwest::Method::from_bytes(action.method.to_uppercase().as_bytes())
    .unwrap_or(reqwest::Method::POST);
  let mut req = client.request(method, &action.url);
  if let Some(hdrs) = &action.headers {
    for (k, v) in hdrs {
      req = req.header(k, v);
    }
  }
  if let Some(tpl) = &action.body_template {
    let rendered = tpl
      .replace("{{input}}", input)
      .replace("{{account}}", account)
      .replace("{{url}}", url_str);
    req = req
      .header("Content-Type", "application/json")
      .body(rendered);
  }
  let resp = req.send().await.map_err(|e| format!("Webhook 请求失败：{e}"))?;
  let txt = resp.text().await.unwrap_or_default();
  Ok(txt)
}

pub fn slugify_skill_name(raw: &str) -> String {
  let out: String = raw
    .trim()
    .to_lowercase()
    .chars()
    .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
    .collect();
  let trimmed = out.trim_matches('-').to_string();
  if trimmed.is_empty() {
    format!("skill-{}", &uuid::Uuid::new_v4().to_string()[..6])
  } else {
    trimmed
  }
}

pub fn parse_skill_markdown(
  raw: &str,
  fallback_name: &str,
  source_path: Option<String>,
) -> SkillRecord {
  let mut name = fallback_name.to_string();
  let mut description = String::new();
  let mut category = "Kustom".to_string();
  let mut scope = "global".to_string();
  let mut body = raw.trim().to_string();

  if let Some(rest) = raw.trim_start().strip_prefix("---") {
    if let Some(end) = rest.find("\n---") {
      let fm = &rest[..end];
      body = rest[end + 4..].trim().to_string();
      for line in fm.lines() {
        if let Some((k, v)) = line.split_once(':') {
          let val = v.trim().trim_matches('"').trim_matches('\'').to_string();
          match k.trim().to_lowercase().as_str() {
            "name" | "title" if !val.is_empty() => name = val,
            "description" => description = val,
            "category" if !val.is_empty() => category = val,
            "scope" if !val.is_empty() => scope = val,
            _ => {}
          }
        }
      }
    }
  }
  SkillRecord {
    id: uuid::Uuid::new_v4().to_string(),
    slug: slugify_skill_name(&name),
    name,
    description,
    category,
    content: body,
    enabled: true,
    scope,
    source_path,
    plugin_id: None,
    updated_at_ms: now_ms(),
  }
}

pub fn serialize_skill_markdown(sk: &SkillRecord) -> String {
  format!(
    "---\nname: {}\ndescription: {}\ncategory: {}\nscope: {}\n---\n\n{}\n",
    sk.name, sk.description, sk.category, sk.scope, sk.content
  )
}

pub fn scan_local_skills_directory(dir: &Path) -> Vec<SkillRecord> {
  let mut out = Vec::new();
  let Ok(entries) = fs::read_dir(dir) else {
    return out;
  };
  for entry in entries.flatten() {
    let p = entry.path();
    if p.is_file() && p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("md")) {
      if let Ok(raw) = fs::read_to_string(&p) {
        let fb = p.file_stem().and_then(|s| s.to_str()).unwrap_or("skill");
        out.push(parse_skill_markdown(&raw, fb, Some(p.to_string_lossy().to_string())));
      }
    } else if p.is_dir() {
      let candidate = p.join("SKILL.md");
      if candidate.is_file() {
        if let Ok(raw) = fs::read_to_string(&candidate) {
          let fb = p.file_name().and_then(|s| s.to_str()).unwrap_or("skill");
          out.push(parse_skill_markdown(
            &raw,
            fb,
            Some(candidate.to_string_lossy().to_string()),
          ));
        }
      }
    }
  }
  out
}

pub fn validate_custom_plugin_manifest(raw: &str) -> Result<PluginRecord, String> {
  let mut pl: PluginRecord =
    serde_json::from_str(raw).map_err(|_| "插件清单 JSON 格式无效".to_string())?;
  if pl.id.trim().is_empty() || pl.name.trim().is_empty() {
    return Err("插件必须包含 id 与 name 字段".into());
  }
  pl.builtin = false;
  pl.updated_at_ms = now_ms();
  if let Some(whs) = &pl.webhooks {
    for w in whs {
      if !w.url.starts_with("https://")
        && !w.url.starts_with("http://127.0.0.1")
        && !w.url.starts_with("http://localhost")
      {
        return Err(format!("插件 Webhook「{}」仅允许 HTTPS 或 localhost", w.name));
      }
    }
  }
  Ok(pl)
}

// ---- Mode Produksi Otomatis: parsing laporan baku ----
// Cermin persis parseProductionReport di src/shared/production.ts
// (diuji di Node). Jaga keduanya tetap sinkron.

#[derive(Debug, Clone, Default)]
pub struct ProductionReport {
  pub progress: String,
  /// done | continue | failed | needs_check
  pub status: Option<String>,
  pub items: Vec<String>,
  pub link: Option<String>,
  pub next: String,
}

fn clean_report_line(raw: &str) -> String {
  let mut s = raw.trim().to_string();
  loop {
    let t = s.trim_start_matches(['-', '*', '>', '#', ' ']).to_string();
    if t == s { break; }
    s = t;
  }
  // buang penomoran "1. " / "2) "
  let bytes = s.as_bytes();
  let mut i = 0;
  while i < bytes.len() && bytes[i].is_ascii_digit() { i += 1; }
  if i > 0 && i + 1 < bytes.len() && (bytes[i] == b'.' || bytes[i] == b')') && bytes[i + 1] == b' ' {
    s = s[i + 2..].trim_start().to_string();
  }
  s.replace("**", "").trim().to_string()
}

fn extract_drive_url(text: &str) -> Option<String> {
  // Hanya URL drive.google.com/docs.google.com yang sah sebagai LINK;
  // teks non-URL atau URL situs lain dianggap tanpa link.
  for token in text.split_whitespace() {
    let token = token.trim_start_matches(['(', '<', '[', '"', '\'']);
    let lower = token.to_lowercase();
    let is_drive = [
      "https://drive.google.com/",
      "http://drive.google.com/",
      "https://docs.google.com/",
      "http://docs.google.com/",
    ]
    .iter()
    .any(|prefix| lower.starts_with(prefix));
    if !is_drive {
      continue;
    }
    let end = token
      .find(|c: char| c == ')' || c == '>' || c == ']')
      .unwrap_or(token.len());
    return Some(token[..end].trim_end_matches(['.', ',', ';']).to_string());
  }
  None
}

fn classify_production_status(val: &str) -> Option<String> {
  let v = val.to_lowercase();
  let has = |phrases: &[&str]| phrases.iter().any(|p| v.contains(p));
  // Negasi dan "perlu cek" WAJIB dicek sebelum kata selesai/done:
  // "belum selesai", "tidak berhasil", "incomplete", "undone" dan
  // "not done" semuanya mengandung kata selesai/done/complete tetapi
  // artinya justru belum selesai. Cermin classifyStatus di production.ts.
  if has(&["perlu cek", "needs check", "needs_check", "needs-check", "tidak jelas", "ragu"]) {
    return Some("needs_check".into());
  }
  if has(&[
    "belum selesai",
    "belum tuntas",
    "belum berhasil",
    "belum done",
    "belum complete",
    "tidak selesai",
    "tidak tuntas",
    "not done",
    "not complete",
    "not completed",
    "not finished",
    "incomplete",
    "undone",
    "unfinished",
  ]) {
    return Some("continue".into());
  }
  if has(&["tidak berhasil", "unsuccessful", "gagal", "failed", "failure", "error"]) {
    return Some("failed".into());
  }
  let done_word = v
    .split(|c: char| !c.is_alphanumeric())
    .any(|w| w == "done");
  if done_word || has(&["selesai", "tuntas", "complete", "completed", "berhasil", "finished"]) {
    return Some("done".into());
  }
  if has(&["lanjut", "continue", "belum", "proses", "in progress", "ongoing"]) {
    return Some("continue".into());
  }
  None
}

pub fn parse_production_report(text: &str) -> ProductionReport {
  let mut out = ProductionReport::default();
  for raw_line in text.lines() {
    let line = clean_report_line(raw_line);
    let upper = line.to_uppercase();
    let mut matched = false;
    for key in ["PROGRES", "PROGRESS", "STATUS", "ITEM", "LINK", "BERIKUTNYA", "NEXT"] {
      if upper.strip_prefix(key).is_none()
        || !line.chars().take(key.len()).all(|c| c.is_ascii_alphabetic())
      {
        continue;
      }
      // Nilai diambil dari string asli sesudah pemisah pertama (termasuk
      // pemisah " - "), jadi label tidak terpotong di ":" berikutnya dan
      // URL tidak berubah jadi huruf besar.
      let rest = line[key.len()..].trim_start();
      let Some(val) = rest
        .strip_prefix(':')
        .or_else(|| rest.strip_prefix('：'))
        .or_else(|| rest.strip_prefix('-'))
      else {
        continue;
      };
      let orig_val = val.trim().to_string();
      match key {
        "PROGRES" | "PROGRESS" => out.progress = orig_val,
        "ITEM" => {
          if !orig_val.is_empty() {
            out.items.push(orig_val);
          }
        }
        "LINK" => {
          if let Some(url) = extract_drive_url(&orig_val) {
            out.link = Some(url);
          }
        }
        "BERIKUTNYA" | "NEXT" => out.next = orig_val,
        "STATUS" => {
          // STATUS tak dikenal tidak menimpa status valid sebelumnya.
          if let Some(classified) = classify_production_status(&orig_val) {
            out.status = Some(classified);
          }
        }
        _ => {}
      }
      matched = true;
      break;
    }
    if matched {
      // Baris baku (termasuk PROGRES) tidak pernah dipanen URL-nya.
      continue;
    }
    if out.link.is_none() {
      out.link = extract_drive_url(&line);
    }
  }
  out
}

pub fn fill_production_template(
  template: &str,
  item: &str,
  nomor: i32,
  target: i32,
  folder: &str,
  progres: &str,
) -> String {
  template
    .replace("{item}", item)
    .replace("{nomor}", &nomor.to_string())
    .replace("{target}", &target.to_string())
    .replace("{folder}", folder)
    .replace("{progres}", progres)
}

/// Indeks pekerja berikutnya dalam rotasi, melewati yang dikecualikan.
/// -1 bila tidak ada. Cermin nextWorkerIndex di production.ts.
pub fn next_worker_index(total: usize, after_index: i32, excluded: &[usize]) -> i32 {
  if total == 0 {
    return -1;
  }
  for step in 1..=total as i32 {
    let idx = ((after_index + step) % total as i32 + total as i32) % total as i32;
    if !excluded.contains(&(idx as usize)) {
      return idx;
    }
  }
  -1
}
