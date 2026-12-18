use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_ms() -> i64 {
  SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map(|d| d.as_millis() as i64)
    .unwrap_or(0)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaDetail {
  pub plan_label: String,
  pub plan_value: String,
  pub plan_subtext: Option<String>,
  pub plan_used_percent: Option<i32>,
  pub extra_label: Option<String>,
  pub extra_value: Option<String>,
  pub extra_subtext: Option<String>,
  pub extra_used_percent: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MuseAccountRecord {
  pub id: String,
  pub alias: String,
  pub email: Option<String>,
  pub display_name: Option<String>,
  #[serde(default)]
  pub note: String,
  #[serde(default = "now_ms")]
  pub created_at_ms: i64,
  #[serde(default)]
  pub auto_alias: bool,
  pub proxy_url: Option<String>,
  pub timezone: Option<String>,
  pub avatar_url: Option<String>,
  pub quota_text: Option<String>,
  pub quota_percent: Option<i32>,
  pub quota_detail: Option<QuotaDetail>,
  #[serde(default = "default_unknown")]
  pub auth_state: String,
  pub cookie_expires_at_ms: Option<i64>,
  #[serde(default)]
  pub cookie_session_only: bool,
  pub last_synced_at_ms: Option<i64>,
  #[serde(default)]
  pub pinned: bool,
  #[serde(default)]
  pub tags: Vec<String>,
  #[serde(default)]
  pub email_locked: bool,
  /// Diagnostik Play/Save video: matikan injeksi non-esensial
  /// (RUNTIME/NET_HOOK/suspend/RAF) untuk akun ini saja.
  #[serde(default)]
  pub diagnostic_bare_webview: bool,
  /// Diagnostik Play/Save video: identitas mobile (UA Android +
  /// userAgentData mobile) untuk akun ini saja.
  #[serde(default)]
  pub diagnostic_mobile_identity: bool,
}

fn default_unknown() -> String {
  "unknown".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberKey {
  pub kind: String,
  pub id: String,
}

impl MemberKey {
  pub fn key_id(&self) -> String {
    format!("{}:{}", self.kind, self.id)
  }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupSharedSkill {
  pub id: String,
  pub name: String,
  #[serde(default)]
  pub description: String,
  #[serde(default)]
  pub content: String,
  #[serde(default = "default_true")]
  pub enabled: bool,
  pub global_skill_id: Option<String>,
}

fn default_true() -> bool {
  true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupMemberRole {
  pub member: MemberKey,
  pub role: String,
}

fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
  T: Default + Deserialize<'de>,
  D: serde::Deserializer<'de>,
{
  let opt = Option::deserialize(deserializer)?;
  Ok(opt.unwrap_or_default())
}

fn deserialize_thread_bindings<'de, D>(deserializer: D) -> Result<HashMap<String, String>, D::Error>
where
  D: serde::Deserializer<'de>,
{
  let val = Option::<serde_json::Value>::deserialize(deserializer)?;
  let mut map = HashMap::new();
  match val {
    Some(serde_json::Value::Object(obj)) => {
      for (k, v) in obj {
        if let Some(url) = v.as_str() {
          map.insert(k, url.to_string());
        } else if let Some(url) = v.get("threadUrl").and_then(|u| u.as_str()) {
          map.insert(k, url.to_string());
        }
      }
    }
    Some(serde_json::Value::Array(arr)) => {
      for item in arr {
        let Some(url) = item.get("threadUrl").and_then(|v| v.as_str()) else {
          continue;
        };
        if let Some(member) = item.get("member") {
          let kind = member.get("kind").and_then(|v| v.as_str()).unwrap_or("muse");
          if let Some(id) = member.get("id").and_then(|v| v.as_str()) {
            map.insert(format!("{kind}:{id}"), url.to_string());
          }
        }
      }
    }
    _ => {}
  }
  Ok(map)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupChatMessage {
  pub id: String,
  pub role: String,
  pub sender: Option<MemberKey>,
  pub sender_name: String,
  #[serde(default)]
  pub content: String,
  #[serde(default = "now_ms")]
  pub created_at_ms: i64,
  #[serde(default = "default_done")]
  pub status: String,
  #[serde(default)]
  pub targets: Vec<MemberKey>,
  pub error: Option<String>,
  pub stage_label: Option<String>,
  #[serde(default, deserialize_with = "deserialize_null_default")]
  pub hop_depth: i32,
  pub auto_routed_channel: Option<String>,
}

fn default_done() -> String {
  "done".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupChatRecord {
  pub id: String,
  pub name: String,
  #[serde(default)]
  pub members: Vec<MemberKey>,
  #[serde(default = "now_ms")]
  pub created_at_ms: i64,
  #[serde(default)]
  pub messages: Vec<GroupChatMessage>,
  #[serde(default)]
  pub shared_context: String,
  #[serde(default)]
  pub shared_skills: Vec<GroupSharedSkill>,
  #[serde(default)]
  pub member_roles: Vec<GroupMemberRole>,
  #[serde(default = "default_parallel")]
  pub workflow_mode: String,
  #[serde(default = "default_hops")]
  pub max_relay_hops: i32,
  #[serde(default, deserialize_with = "deserialize_thread_bindings")]
  pub thread_bindings: HashMap<String, String>,
  #[serde(default)]
  pub production_config: GroupProductionConfig,
  #[serde(default)]
  pub production_state: GroupProductionState,
}


// ---- Mode Produksi Otomatis (mandor antrean per grup) ----
// Konfigurasi + state persisten di dalam GroupChatRecord supaya selamat
// dari restart aplikasi. Default mati: tidak jalan tanpa diaktifkan user.

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupProductionConfig {
  #[serde(default)]
  pub enabled: bool,
  #[serde(default)]
  pub schedule_enabled: bool,
  #[serde(default = "default_prod_start_time")]
  pub start_time: String,
  #[serde(default = "default_prod_target")]
  pub daily_target: i32,
  #[serde(default)]
  pub storyboard_member: Option<MemberKey>,
  #[serde(default)]
  pub worker_members: Vec<MemberKey>,
  #[serde(default = "default_prod_quota_threshold")]
  pub quota_threshold_percent: i32,
  #[serde(default = "default_prod_turn_timeout")]
  pub turn_timeout_mins: i32,
  #[serde(default = "default_prod_max_attempts")]
  pub max_attempts_per_item: i32,
  #[serde(default)]
  pub drive_folder: String,
  #[serde(default)]
  pub storyboard_task: String,
  #[serde(default)]
  pub video_task: String,
}

fn default_prod_start_time() -> String { "07:00".to_string() }
fn default_prod_target() -> i32 { 5 }
fn default_prod_quota_threshold() -> i32 { 92 }
fn default_prod_turn_timeout() -> i32 { 30 }
fn default_prod_max_attempts() -> i32 { 3 }

impl Default for GroupProductionConfig {
  fn default() -> Self {
    Self {
      enabled: false,
      schedule_enabled: false,
      start_time: default_prod_start_time(),
      daily_target: default_prod_target(),
      storyboard_member: None,
      worker_members: vec![],
      quota_threshold_percent: default_prod_quota_threshold(),
      turn_timeout_mins: default_prod_turn_timeout(),
      max_attempts_per_item: default_prod_max_attempts(),
      drive_folder: String::new(),
      storyboard_task: String::new(),
      video_task: String::new(),
    }
  }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupProductionItem {
  pub id: String,
  #[serde(default)]
  pub label: String,
  /// pending | working | done | needs_check
  #[serde(default = "default_prod_item_pending")]
  pub status: String,
  #[serde(default)]
  pub worker: Option<MemberKey>,
  #[serde(default)]
  pub link: String,
  #[serde(default)]
  pub attempts: i32,
  #[serde(default)]
  pub note: String,
}

fn default_prod_item_pending() -> String { "pending".to_string() }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupProductionState {
  /// idle | running | paused | stopped | done | needs_check
  #[serde(default = "default_prod_idle")]
  pub status: String,
  /// storyboard | production | done
  #[serde(default = "default_prod_phase")]
  pub phase: String,
  #[serde(default)]
  pub run_date: String,
  #[serde(default)]
  pub last_scheduled_date: String,
  #[serde(default)]
  pub items: Vec<GroupProductionItem>,
  #[serde(default)]
  pub current_item_id: Option<String>,
  #[serde(default)]
  pub current_worker: Option<MemberKey>,
  #[serde(default)]
  pub last_progress: String,
  #[serde(default)]
  pub summary: String,
  #[serde(default)]
  pub updated_at_ms: i64,
}

fn default_prod_idle() -> String { "idle".to_string() }
fn default_prod_phase() -> String { "storyboard".to_string() }

impl Default for GroupProductionState {
  fn default() -> Self {
    Self {
      status: default_prod_idle(),
      phase: default_prod_phase(),
      run_date: String::new(),
      last_scheduled_date: String::new(),
      items: vec![],
      current_item_id: None,
      current_worker: None,
      last_progress: String::new(),
      summary: String::new(),
      updated_at_ms: 0,
    }
  }
}

fn default_parallel() -> String {
  "parallel".to_string()
}
fn default_hops() -> i32 {
  2
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalAgentRecord {
  pub id: String,
  pub kind: String,
  pub name: String,
  #[serde(default = "now_ms")]
  pub created_at_ms: i64,
  pub base_url: Option<String>,
  pub api_key: Option<String>,
  pub model: Option<String>,
  pub command: Option<String>,
  #[serde(default)]
  pub args: Vec<String>,
  pub workdir: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillRecord {
  pub id: String,
  pub name: String,
  pub slug: String,
  #[serde(default)]
  pub description: String,
  #[serde(default)]
  pub category: String,
  #[serde(default)]
  pub content: String,
  #[serde(default = "default_true")]
  pub enabled: bool,
  #[serde(default = "default_global")]
  pub scope: String,
  pub source_path: Option<String>,
  pub plugin_id: Option<String>,
  #[serde(default = "now_ms")]
  pub updated_at_ms: i64,
}

fn default_global() -> String {
  "global".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSlashCommand {
  pub command: String,
  pub title: String,
  #[serde(default)]
  pub description: String,
  pub template: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginWebhookAction {
  pub id: String,
  pub name: String,
  #[serde(default)]
  pub description: String,
  pub url: String,
  pub method: String,
  pub headers: Option<HashMap<String, String>>,
  pub body_template: Option<String>,
  pub insert_mode: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginBundledSkill {
  pub name: String,
  pub slug: Option<String>,
  #[serde(default)]
  pub description: String,
  pub category: Option<String>,
  pub content: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginRecord {
  pub id: String,
  pub name: String,
  pub version: String,
  #[serde(default)]
  pub description: String,
  #[serde(default)]
  pub author: String,
  #[serde(default)]
  pub builtin: bool,
  #[serde(default = "default_true")]
  pub enabled: bool,
  #[serde(default)]
  pub category: String,
  #[serde(default)]
  pub config: HashMap<String, serde_json::Value>,
  pub custom_css: Option<String>,
  pub slash_commands: Option<Vec<PluginSlashCommand>>,
  pub webhooks: Option<Vec<PluginWebhookAction>>,
  pub bundled_skills: Option<Vec<PluginBundledSkill>>,
  #[serde(default = "now_ms")]
  pub updated_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickPromptRecord {
  pub id: String,
  pub label: String,
  pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteAdapterConfig {
  pub id: String,
  pub name: String,
  #[serde(default)]
  pub host_patterns: Vec<String>,
  #[serde(default)]
  pub composer_selectors: Vec<String>,
  #[serde(default)]
  pub send_button_selectors: Vec<String>,
  #[serde(default)]
  pub stop_button_selectors: Vec<String>,
  #[serde(default)]
  pub message_list_selectors: Vec<String>,
  #[serde(default)]
  pub assistant_message_selectors: Vec<String>,
  #[serde(default)]
  pub new_chat_selectors: Vec<String>,
  pub new_chat_url: Option<String>,
  #[serde(default)]
  pub thread_url_patterns: Vec<String>,
  #[serde(default)]
  pub transient_status_words: Vec<String>,
  #[serde(default)]
  pub chat_api_patterns: Vec<String>,
  #[serde(default)]
  pub prefer_enter_submit: bool,
  #[serde(default)]
  pub async_agent: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteAdaptersSnapshot {
  pub adapters: Vec<SiteAdapterConfig>,
  pub has_overrides: bool,
  pub override_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebDavConfig {
  #[serde(default)]
  pub url: String,
  #[serde(default)]
  pub username: String,
  #[serde(default)]
  pub password: String,
  #[serde(default = "default_dav_file")]
  pub filename: String,
}

fn default_dav_file() -> String {
  "muse-switcher-sync.musebackup".to_string()
}

impl Default for WebDavConfig {
  fn default() -> Self {
    Self {
      url: String::new(),
      username: String::new(),
      password: String::new(),
      filename: default_dav_file(),
    }
  }
}

pub fn generate_random_hex(byte_count: usize) -> String {
  use rand::RngCore;
  let mut buf = vec![0u8; byte_count];
  rand::rngs::OsRng.fill_bytes(&mut buf);
  buf.iter().map(|b| format!("{:02x}", b)).collect()
}

pub fn generate_relay_e2ee_key() -> String {
  use base64::Engine;
  use rand::RngCore;
  let mut buf = [0u8; 32];
  rand::rngs::OsRng.fill_bytes(&mut buf);
  base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(buf)
}

fn default_relay_port() -> u16 {
  17420
}
fn default_relay_token() -> String {
  generate_random_hex(16)
}
fn default_relay_room() -> String {
  generate_random_hex(12)
}
fn default_relay_key() -> String {
  generate_relay_e2ee_key()
}
fn default_mobile_base_url() -> String {
  "https://lucaisgrowing.github.io/muse-switcher/mobile/".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelayConfig {
  #[serde(default)]
  pub enabled: bool,
  #[serde(default = "default_relay_port")]
  pub port: u16,
  #[serde(default = "default_relay_token")]
  pub token: String,
  #[serde(default)]
  pub relay_url: String,
  #[serde(default = "default_relay_room")]
  pub room_id: String,
  #[serde(default = "default_relay_key")]
  pub e2ee_key: String,
  #[serde(default = "default_mobile_base_url")]
  pub mobile_base_url: String,
}

impl Default for RelayConfig {
  fn default() -> Self {
    Self {
      enabled: false,
      port: default_relay_port(),
      token: default_relay_token(),
      relay_url: String::new(),
      room_id: default_relay_room(),
      e2ee_key: default_relay_key(),
      mobile_base_url: default_mobile_base_url(),
    }
  }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelayState {
  pub running: bool,
  pub port: u16,
  pub lan_urls: Vec<String>,
  pub pair_url: Option<String>,
  pub remote_connected: bool,
  pub remote_pair_url: Option<String>,
  pub last_client_at_ms: Option<i64>,
  pub connected_peers: usize,
  pub error: Option<String>,
}

impl RelayState {
  pub fn idle(port: u16) -> Self {
    Self {
      running: false,
      port,
      lan_urls: Vec::new(),
      pair_url: None,
      remote_connected: false,
      remote_pair_url: None,
      last_client_at_ms: None,
      connected_peers: 0,
      error: None,
    }
  }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
  #[serde(default = "default_system")]
  pub theme: String,
  #[serde(default = "default_true")]
  pub minimize_to_tray: bool,
  #[serde(default = "default_shortcut")]
  pub global_shortcut: String,
  #[serde(default)]
  pub auto_approve: bool,
  #[serde(default)]
  pub isolate_same_proxy_keep_alive: bool,
  #[serde(default = "default_warm_limit")]
  pub same_proxy_warm_limit: i32,
  #[serde(default = "default_true")]
  pub pause_background_connections: bool,
  #[serde(default = "default_true")]
  pub desktop_notifications: bool,
  #[serde(default = "default_sync_mins")]
  pub silent_sync_interval_mins: i32,
  #[serde(default)]
  pub skills_watch_dir: String,
  /// Folder tujuan unduhan dari chat; kosong = folder Downloads bawaan.
  #[serde(default)]
  pub download_dir: String,
  /// Link folder Drive bersama untuk hasil video; kosong = instruksi
  /// Drive tidak ditambahkan ke prompt produksi otomatis.
  #[serde(default = "default_drive_shared_link")]
  pub drive_shared_link: String,
  /// Teks instruksi hasil video ke Drive bersama; placeholder {folder}
  /// diganti drive_shared_link saat dipakai.
  #[serde(default = "default_drive_instruction")]
  pub drive_instruction: String,
  #[serde(default)]
  pub webdav: WebDavConfig,
  #[serde(default = "default_true")]
  pub auto_check_updates: bool,
  #[serde(default)]
  pub relay: RelayConfig,
}

fn default_system() -> String {
  "system".to_string()
}
fn default_shortcut() -> String {
  "CommandOrControl+Shift+M".to_string()
}
fn default_warm_limit() -> i32 {
  2
}
fn default_sync_mins() -> i32 {
  15
}
pub fn default_drive_shared_link() -> String {
  "https://drive.google.com/drive/folders/1-q9vJZKroDp8jXEh7N3wqasoKzLDMlGh".to_string()
}
pub fn default_drive_instruction() -> String {
  r#"Hasil video jangan diandalkan dari tombol Save/unduhan chat. Sesudah video selesai dibuat:

1. Upload berkas video final ke folder Drive bersama {folder}, subfolder 04-hasil.
2. Nama berkas harus sama dengan nama item/storyboard-nya, supaya tidak tertukar. Bila nama sama sudah ada, jangan menimpa diam-diam; laporkan sebagai perlu cek.
3. Atur tautan berkas menjadi siapa saja yang memiliki link dapat melihat. Link publik diperbolehkan untuk hasil ini.
4. Verifikasi berkasnya benar-benar ada di 04-hasil sebelum melapor selesai.
5. Pindahkan bahan/item yang sudah selesai ke 05-selesai dan perbarui file STATUS bersama.
6. Laporkan ke chat ini persis dengan format ini, baris pertama wajib PROGRES:

PROGRES: selesai <nama item>; hasil sudah di 04-hasil
ITEM: <nama item persis seperti nama berkas/storyboard>
STATUS: selesai
LINK: <link publik berkas video di Drive>
BERIKUTNYA: <item berikutnya atau antrean kosong>

Bila upload gagal, link tidak bisa dibuat, atau berkas tidak terverifikasi di Drive, jangan menulis STATUS selesai. Tulis:

PROGRES: <nama item> belum selesai; <sebab singkatnya>
ITEM: <nama item>
STATUS: perlu cek
LINK: -
BERIKUTNYA: tunggu pengecekan

Jangan mengulang membuat video yang berkasnya sudah ada di 04-hasil. Cek STATUS dan isi folder dulu sebelum mulai, supaya tidak dobel."#.to_string()
}

impl Default for AppSettings {
  fn default() -> Self {
    Self {
      theme: default_system(),
      minimize_to_tray: true,
      global_shortcut: default_shortcut(),
      auto_approve: false,
      isolate_same_proxy_keep_alive: false,
      same_proxy_warm_limit: 2,
      pause_background_connections: true,
      desktop_notifications: true,
      silent_sync_interval_mins: 15,
      skills_watch_dir: String::new(),
      download_dir: String::new(),
      drive_shared_link: default_drive_shared_link(),
      drive_instruction: default_drive_instruction(),
      webdav: WebDavConfig::default(),
      auto_check_updates: true,
      relay: RelayConfig::default(),
    }
  }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateState {
  pub status: String,
  pub current_version: String,
  pub latest_version: Option<String>,
  pub has_update: bool,
  pub release_title: Option<String>,
  pub release_notes: Option<String>,
  pub release_url: Option<String>,
  pub download_url: Option<String>,
  pub asset_name: Option<String>,
  pub asset_size: Option<i64>,
  pub published_at: Option<String>,
  pub checked_at_ms: Option<i64>,
  pub progress: f64,
  pub message: Option<String>,
}

impl UpdateState {
  pub fn initial(ver: &str) -> Self {
    Self {
      status: "idle".to_string(),
      current_version: ver.to_string(),
      latest_version: None,
      has_update: false,
      release_title: None,
      release_notes: None,
      release_url: None,
      download_url: None,
      asset_name: None,
      asset_size: None,
      published_at: None,
      checked_at_ms: None,
      progress: 0.0,
      message: None,
    }
  }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CookieSpec {
  pub name: String,
  pub value: String,
  pub domain: String,
  pub path: String,
  pub secure: bool,
  pub http_only: bool,
  pub same_site: Option<String>,
  pub expiration_date: Option<f64>,
  pub host_only: Option<bool>,
  pub session: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountPageError {
  pub account_id: String,
  pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountBotState {
  pub account_id: String,
  pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadItemRecord {
  pub id: String,
  pub filename: String,
  pub path: String,
  pub received_bytes: i64,
  pub total_bytes: i64,
  pub status: String,
  pub error: Option<String>,
  pub updated_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MuseStoreFile {
  #[serde(default = "default_store_ver")]
  pub version: i32,
  #[serde(default)]
  pub accounts: Vec<MuseAccountRecord>,
  pub last_active_account_id: Option<String>,
  #[serde(default)]
  pub group_chats: Vec<GroupChatRecord>,
  #[serde(default)]
  pub external_agents: Vec<ExternalAgentRecord>,
  #[serde(default)]
  pub skills: Vec<SkillRecord>,
  #[serde(default)]
  pub plugins: Vec<PluginRecord>,
  #[serde(default = "default_quick_prompts")]
  pub quick_prompts: Vec<QuickPromptRecord>,
  #[serde(default)]
  pub site_adapter_overrides: Vec<SiteAdapterConfig>,
  #[serde(default)]
  pub settings: AppSettings,
}

fn default_store_ver() -> i32 {
  3
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagerSnapshot {
  pub platform: String,
  pub app_version: String,
  pub active_section: String,
  pub accounts: Vec<MuseAccountRecord>,
  pub active_account_id: Option<String>,
  pub warm_account_ids: Vec<String>,
  pub account_errors: Vec<AccountPageError>,
  pub account_bot_states: Vec<AccountBotState>,
  pub syncing_account_ids: Vec<String>,
  pub group_chats: Vec<GroupChatRecord>,
  pub active_group_id: Option<String>,
  pub external_agents: Vec<ExternalAgentRecord>,
  pub skills: Vec<SkillRecord>,
  pub plugins: Vec<PluginRecord>,
  pub quick_prompts: Vec<QuickPromptRecord>,
  pub site_adapters: SiteAdaptersSnapshot,
  pub settings: AppSettings,
  pub global_shortcut_active: bool,
  pub global_shortcut_error: Option<String>,
  pub notice: Option<String>,
  pub user_data_dir: String,
  pub skills_dir: String,
  pub update_state: UpdateState,
  pub downloads: Vec<DownloadItemRecord>,
  pub relay_state: RelayState,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyTestResult {
  pub ok: bool,
  pub status_code: Option<i32>,
  pub latency_ms: i64,
  pub message: String,
}

fn default_backup_version() -> i32 {
  1
}
fn default_backup_kdf() -> String {
  "pbkdf2-sha256".to_string()
}
fn default_backup_iterations() -> u32 {
  120_000
}
fn default_backup_cipher() -> String {
  "AES-256-GCM".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupPayload {
  #[serde(default = "default_backup_version")]
  pub version: i32,
  #[serde(default = "now_ms")]
  pub exported_at_ms: i64,
  #[serde(default)]
  pub accounts: Vec<MuseAccountRecord>,
  #[serde(default)]
  pub account_cookies: HashMap<String, Vec<CookieSpec>>,
  #[serde(default)]
  pub group_chats: Vec<GroupChatRecord>,
  #[serde(default)]
  pub external_agents: Vec<ExternalAgentRecord>,
  #[serde(default)]
  pub skills: Vec<SkillRecord>,
  #[serde(default)]
  pub plugins: Vec<PluginRecord>,
  #[serde(default)]
  pub site_adapter_overrides: Vec<SiteAdapterConfig>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupSummary {
  #[serde(default)]
  pub account_count: usize,
  #[serde(default)]
  pub cookie_account_count: usize,
  #[serde(default)]
  pub group_count: usize,
  #[serde(default)]
  pub skill_count: usize,
  #[serde(default)]
  pub plugin_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupEnvelope {
  pub format: String,
  #[serde(default = "default_backup_version")]
  pub version: i32,
  #[serde(default = "default_backup_kdf")]
  pub kdf: String,
  #[serde(default = "default_backup_iterations")]
  pub iterations: u32,
  #[serde(default = "default_backup_cipher")]
  pub cipher: String,
  pub salt: String,
  pub iv: String,
  pub tag: String,
  pub ciphertext: String,
  #[serde(default = "now_ms", alias = "createdAtMs")]
  pub exported_at_ms: i64,
  #[serde(default)]
  pub summary: BackupSummary,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncImportSummary {
  pub added_accounts: usize,
  pub updated_accounts: usize,
  pub imported_cookie_accounts: usize,
  pub merged_groups: usize,
  pub merged_external_agents: usize,
  pub merged_skills: usize,
  pub merged_plugins: usize,
  /// Catatan penolakan/peringatan impor (mis. proxy/timezone backup yang
  /// tidak valid dan tidak dipasang apa adanya).
  #[serde(default)]
  pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebDavTestResult {
  pub ok: bool,
  pub status_code: Option<i32>,
  pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebDavPushResult {
  pub ok: bool,
  pub remote_url: String,
  pub account_count: usize,
  pub size_bytes: usize,
}

pub fn default_quick_prompts() -> Vec<QuickPromptRecord> {
  vec![
    QuickPromptRecord {
      id: "qp-summary".into(),
      label: "Ringkasan Poin".into(),
      content: "Ringkas isi di atas menjadi 3-5 kesimpulan inti, lalu daftar langkah berikutnya:".into(),
    },
    QuickPromptRecord {
      id: "qp-verify".into(),
      label: "Periksa Sumber".into(),
      content: "Periksa satu per satu fakta kunci dan sumber data pada kesimpulan di atas, tandai yang belum pasti:".into(),
    },
    QuickPromptRecord {
      id: "qp-table".into(),
      label: "Jadikan Tabel".into(),
      content: "Susun informasi di atas menjadi tabel perbandingan Markdown terstruktur, tonjolkan perbedaan dan kesimpulannya:".into(),
    },
    QuickPromptRecord {
      id: "qp-continue".into(),
      label: "Perdalam".into(),
      content: "Lanjutkan alur pikir saat ini lebih detail, tambahkan rencana yang bisa dijalankan dan risiko potensialnya:".into(),
    },
  ]
}

pub fn default_skills(ts: i64) -> Vec<SkillRecord> {
  vec![
    SkillRecord {
      id: "skill-research-brief".into(),
      name: "Ringkasan Riset Mendalam".into(),
      slug: "research-brief".into(),
      description: "Kesimpulan dulu, lalu keluaran per bagian: fakta, sumber data, perbandingan kompetitor, risiko, dan saran.".into(),
      category: "Riset & Analisis".into(),
      content: "# Standar Ringkasan Riset Mendalam\n- Awali dengan kesimpulan inti maksimal 3 kalimat.\n- Bedakan [fakta terverifikasi] dan [inferensi wajar]; kesimpulan kunci sertakan sumber atau dasarnya.\n- Sebutkan minimal 2 pandangan berlawanan atau risiko potensial.\n- Akhiri dengan daftar langkah berikutnya yang bisa dijalankan.".into(),
      enabled: true,
      scope: "global".into(),
      source_path: None,
      plugin_id: None,
      updated_at_ms: ts,
    },
    SkillRecord {
      id: "skill-code-reviewer".into(),
      name: "Tinjauan Kode Ketat".into(),
      slug: "code-reviewer".into(),
      description: "Menemukan celah keamanan, race condition konkurensi, dan cacat kasus tepi menurut prioritas P0/P1/P2, lalu memberi patch perbaikan minimal.".into(),
      category: "Teknik & Pengembangan".into(),
      content: "# Daftar Periksa Tinjauan Kode Ketat\n- Kelompokkan menurut P0 (penghambat/keamanan), P1 (cacat logika/performa), P2 (keterawatan).\n- Fokus periksa batas nilai kosong, kunci konkurensi, eskalasi izin, error yang tertelan, dan kebocoran sumber daya.\n- Tiap masalah sertakan lokasi kode persisnya dan solusi perbaikan minimal yang layak.".into(),
      enabled: true,
      scope: "global".into(),
      source_path: None,
      plugin_id: None,
      updated_at_ms: ts,
    },
    SkillRecord {
      id: "skill-concise-cn".into(),
      name: "Ungkapan Bahasa Indonesia Ringkas".into(),
      slug: "concise-cn".into(),
      description: "Buang kata kosong dan basa-basi, langsung ke poin, utamakan kalimat pendek dan daftar terstruktur.".into(),
      category: "Menulis & Tata Letak".into(),
      content: "# Batasan Ungkapan Ringkas\n- Dilarang basa-basi pembuka dan mengulang pertanyaan.\n- Utamakan daftar bernomor dan tabel Markdown untuk informasi rumit.\n- Bila premis kunci pertanyaan hilang, beri jawaban bawaan terbaik dulu, lalu tambahkan 1-2 pertanyaan klarifikasi.".into(),
      enabled: true,
      scope: "global".into(),
      source_path: None,
      plugin_id: None,
      updated_at_ms: ts,
    },
  ]
}

pub fn default_builtin_plugins(ts: i64) -> Vec<PluginRecord> {
  let mut p1_cfg = HashMap::new();
  p1_cfg.insert("preferSingleAllow".into(), serde_json::json!(true));
  p1_cfg.insert("cooldownMs".into(), serde_json::json!(4000));
  p1_cfg.insert("extraDangerKeywords".into(), serde_json::json!(""));

  let mut p2_cfg = HashMap::new();
  p2_cfg.insert("triggerPrefix".into(), serde_json::json!("/"));

  let mut p3_cfg = HashMap::new();
  p3_cfg.insert("includeTimestamp".into(), serde_json::json!(true));

  let mut p4_cfg = HashMap::new();
  p4_cfg.insert("wideChat".into(), serde_json::json!(true));

  let mut p5_cfg = HashMap::new();
  p5_cfg.insert("intervalMins".into(), serde_json::json!(15));
  p5_cfg.insert("isolateSameProxy".into(), serde_json::json!(false));

  vec![
    PluginRecord {
      id: "builtin-auto-approve".into(),
      name: "Penjaga Konfirmasi Otorisasi Otomatis Muse".into(),
      version: "1.0.0".into(),
      description: "Memantau popup otorisasi tool/operasi web Muse dan otomatis mengeklik Izinkan Sekali; operasi berisiko tinggi seperti hapus, pembayaran, dan keluar akun dilewati.".into(),
      author: "Muse Switcher".into(),
      builtin: true,
      enabled: false,
      category: "automation".into(),
      config: p1_cfg,
      custom_css: None,
      slash_commands: None,
      webhooks: None,
      bundled_skills: None,
      updated_at_ms: ts,
    },
    PluginRecord {
      id: "builtin-quick-skill-palette".into(),
      name: "Perintah Cepat Skill di Halaman (/slash)".into(),
      version: "1.0.0".into(),
      description: "Ketik / di kotak obrolan Muse untuk memicu pelengkapan perintah cepat Skill global dan plugin, kembangkan templat skill sekali klik, dan suntik cepat dari bilah atas.".into(),
      author: "Muse Switcher".into(),
      builtin: true,
      enabled: true,
      category: "prompt".into(),
      config: p2_cfg,
      custom_css: None,
      slash_commands: Some(vec![
        PluginSlashCommand {
          command: "summary".into(),
          title: "Ringkasan Poin".into(),
          description: "Ringkas isi saat ini menjadi 3-5 kesimpulan inti".into(),
          template: "Ringkas isi berikut menjadi 3-5 kesimpulan inti, lalu daftar hal yang perlu dilakukan:\n\n{{input}}".into(),
        },
        PluginSlashCommand {
          command: "translate".into(),
          title: "Terjemah Indonesia-Inggris".into(),
          description: "Kenali bahasa otomatis dan beri terjemahan yang alami dan lancar".into(),
          template: "Terjemahkan isi berikut secara alami dan lancar (Indonesia ke Inggris, Inggris ke Indonesia), jaga ketepatan istilahnya:\n\n{{input}}".into(),
        },
      ]),
      webhooks: None,
      bundled_skills: None,
      updated_at_ms: ts,
    },
    PluginRecord {
      id: "builtin-conversation-exporter".into(),
      name: "Ekspor Percakapan Muse ke Markdown".into(),
      version: "1.0.0".into(),
      description: "Ambil seluruh riwayat pesan sesi Muse saat ini sekali klik dan ekspor sebagai berkas Markdown terstruktur.".into(),
      author: "Muse Switcher".into(),
      builtin: true,
      enabled: true,
      category: "automation".into(),
      config: p3_cfg,
      custom_css: None,
      slash_commands: None,
      webhooks: None,
      bundled_skills: None,
      updated_at_ms: ts,
    },
    PluginRecord {
      id: "builtin-custom-theme-css".into(),
      name: "Peningkatan Tata Letak & Gaya Halaman Muse".into(),
      version: "1.0.0".into(),
      description: "Suntikkan CSS kustom dengan aman ke halaman Muse (mis. obrolan layar lebar, tata letak ringkas, sembunyikan banner berlebih).".into(),
      author: "Muse Switcher".into(),
      builtin: true,
      enabled: false,
      category: "ui".into(),
      config: p4_cfg,
      custom_css: Some("/* Peningkatan baca layar lebar Muse */\nmain [class*='max-w-'] { max-width: 1080px !important; }".into()),
      slash_commands: None,
      webhooks: None,
      bundled_skills: None,
      updated_at_ms: ts,
    },
    PluginRecord {
      id: "builtin-quota-keepalive".into(),
      name: "Jaga Aktif Latar & Periksa Kuota Otomatis".into(),
      version: "1.0.0".into(),
      description: "Periksa berkala keabsahan sesi dan kuota langganan/ekstra akun Muse yang sudah login, dukung siaga latar untuk ganti cepat dan isolasi proxy yang sama bila dipilih.".into(),
      author: "Muse Switcher".into(),
      builtin: true,
      enabled: true,
      category: "automation".into(),
      config: p5_cfg,
      custom_css: None,
      slash_commands: None,
      webhooks: None,
      bundled_skills: None,
      updated_at_ms: ts,
    },
  ]
}

pub fn ensure_builtin_plugins(existing: Vec<PluginRecord>) -> Vec<PluginRecord> {
  let defaults = default_builtin_plugins(now_ms());
  let mut by_id: HashMap<String, PluginRecord> = HashMap::new();
  for p in &existing {
    by_id.insert(p.id.clone(), p.clone());
  }
  let mut out = Vec::new();
  for def in defaults {
    if let Some(mut prev) = by_id.remove(&def.id) {
      prev.builtin = true;
      // Existing installs keep the old Chinese builtin plugin name and
      // description in the store file. Refresh them only when the name is
      // still exactly the old Chinese default; user-renamed plugins and
      // their config/enabled state are left untouched.
      const OLD_BUILTIN_NAMES: [&str; 5] = [
        "Muse 自动授权确认守护",
        "页内 Skill 快捷指令 (/slash)",
        "Muse 对话导出 Markdown",
        "Muse 页面布局与样式增强",
        "后台保活与额度自动巡检",
      ];
      if OLD_BUILTIN_NAMES.contains(&prev.name.as_str()) {
        prev.name = def.name.clone();
        prev.description = def.description.clone();
        prev.slash_commands = def.slash_commands.clone();
        if prev.custom_css.as_deref().is_some_and(|css| css.contains("宽屏阅读增强")) {
          prev.custom_css = def.custom_css.clone();
        }
      }
      for (k, v) in def.config {
        prev.config.entry(k).or_insert(v);
      }
      out.push(prev);
    } else {
      out.push(def);
    }
  }
  for custom in existing {
    if !custom.builtin {
      out.push(custom);
    }
  }
  out
}

pub fn builtin_site_adapters() -> Vec<SiteAdapterConfig> {
  let sv = |items: &[&str]| items.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
  vec![
    SiteAdapterConfig {
      id: "muse".into(),
      name: "Muse · Meta".into(),
      host_patterns: sv(&["muse.ai", "*.muse.ai"]),
      composer_selectors: sv(&["textarea[placeholder*=\"消息\"]", "textarea[placeholder*=\"Message\" i]", "textarea"]),
      send_button_selectors: sv(&["button[aria-label*=\"发送\"]", "button[title*=\"发送\"]", "button[aria-label*=\"Send\" i]", "button[type=\"submit\"]"]),
      stop_button_selectors: sv(&["button[aria-label*=\"停止\"]", "button[aria-label*=\"Stop\" i]", "button[data-testid*=\"stop\" i]"]),
      message_list_selectors: sv(&["[data-testid=\"message-list\"]"]),
      assistant_message_selectors: sv(&["[data-message-author-role=\"assistant\"]", "[data-testid*=\"assistant\" i]"]),
      new_chat_selectors: sv(&["button[aria-label*=\"新对话\"]", "button[aria-label*=\"New chat\" i]", "a[aria-label*=\"New chat\" i]"]),
      new_chat_url: Some("https://muse.ai/".into()),
      thread_url_patterns: sv(&["/c/", "/chat/", "/thread/", "/s/"]),
      transient_status_words: sv(&[
        "正在预热", "预热中", "空闲中", "已连接", "连接中", "正在连接", "仍在发送中", "发送中",
        "努力工作中", "工作中", "努力思考中", "检索中", "正在检索", "正在回复", "回复中",
        "正在分析", "分析中", "正在查询", "查询中", "正在处理", "处理中", "正在生成", "生成中",
        "正在准备", "准备中", "搜索中", "正在搜索", "正在搜索网页", "正在联网搜索",
        "Researching channels", "Researching", "Searching", "加载中", "待命中",
      ]),
      chat_api_patterns: sv(&["/api/", "/events", "/chat", "/view"]),
      prefer_enter_submit: false,
      async_agent: true,
    },
    SiteAdapterConfig {
      id: "generic".into(),
      name: "Adapter Umum Cadangan".into(),
      host_patterns: sv(&["*"]),
      composer_selectors: sv(&["textarea", "[contenteditable=\"true\"]", "[role=\"textbox\"]"]),
      send_button_selectors: sv(&["button[data-testid*=\"send\" i]", "button[aria-label*=\"Send\" i]", "button[aria-label*=\"发送\"]", "button[type=\"submit\"]"]),
      stop_button_selectors: sv(&["button[aria-label*=\"Stop\" i]", "button[aria-label*=\"停止\"]", "button[data-testid*=\"stop\" i]", "[aria-busy=\"true\"]"]),
      message_list_selectors: sv(&["[data-testid=\"message-list\"]", "[data-testid*=\"chat-messages\" i]"]),
      assistant_message_selectors: sv(&["[data-message-author-role=\"assistant\"]", "[data-role=\"assistant\"]"]),
      new_chat_selectors: sv(&["button[aria-label*=\"New chat\" i]", "button[aria-label*=\"新对话\"]"]),
      new_chat_url: None,
      thread_url_patterns: sv(&["/c/", "/chat/", "/app/", "/s/", "cid="]),
      transient_status_words: vec![],
      chat_api_patterns: sv(&["/api/", "/chat", "/conversation", "/completion", "/stream"]),
      prefer_enter_submit: false,
      async_agent: false,
    },
  ]
}

pub fn merge_site_adapters(overrides: &[SiteAdapterConfig]) -> Vec<SiteAdapterConfig> {
  let mut result = builtin_site_adapters();
  for ov in overrides {
    if let Some(idx) = result.iter().position(|a| a.id == ov.id) {
      result[idx] = ov.clone();
    } else if let Some(g_idx) = result.iter().position(|a| a.id == "generic") {
      result.insert(g_idx, ov.clone());
    } else {
      result.push(ov.clone());
    }
  }
  result
}

pub fn resolve_adapter_for_host(overrides: &[SiteAdapterConfig], host: &str) -> SiteAdapterConfig {
  let h = host.trim().to_lowercase();
  let adapters = merge_site_adapters(overrides);
  for a in &adapters {
    if a.id == "generic" {
      continue;
    }
    for pat in &a.host_patterns {
      let p = pat.trim().to_lowercase();
      if p == "*" {
        return a.clone();
      }
      if let Some(suf) = p.strip_prefix("*.") {
        if h == suf || h.ends_with(&format!(".{suf}")) {
          return a.clone();
        }
      } else if h == p {
        return a.clone();
      }
    }
  }
  adapters
    .into_iter()
    .find(|a| a.id == "generic")
    .unwrap_or_else(|| builtin_site_adapters().remove(1))
}

pub fn create_default_store() -> MuseStoreFile {
  let ts = now_ms();
  MuseStoreFile {
    version: 3,
    accounts: vec![],
    last_active_account_id: None,
    group_chats: vec![],
    external_agents: vec![],
    skills: default_skills(ts),
    plugins: default_builtin_plugins(ts),
    quick_prompts: default_quick_prompts(),
    site_adapter_overrides: vec![],
    settings: AppSettings::default(),
  }
}

pub fn load_store(path: &Path) -> MuseStoreFile {
  let Ok(raw) = fs::read_to_string(path) else {
    return create_default_store();
  };
  let Ok(mut parsed) = serde_json::from_str::<MuseStoreFile>(&raw) else {
    return create_default_store();
  };
  parsed.plugins = ensure_builtin_plugins(parsed.plugins);
  if parsed.skills.is_empty() {
    parsed.skills = default_skills(now_ms());
  } else {
    // Existing installs keep their seeded skills in the store file, so the
    // Indonesian default_skills() above would never reach them. Replace a
    // seeded skill only when it is still byte-for-byte the old Chinese
    // default (same id, name, and content); anything the user edited,
    // renamed, or created themselves is left untouched. Slug, enabled
    // state, and scope are preserved.
    const OLD_SEED_FINGERPRINTS: [(&str, &str, &str); 3] = [
      (
        "skill-research-brief",
        "深度调研简报",
        "# 深度调研简报规范\n- 开篇先给出 3 句以内的核心结论。\n- 区分【已核实事实】与【合理推断】，关键结论标注来源或依据。\n- 至少列出 2 条反面观点或潜在风险。\n- 结尾附带可执行的下一步行动清单。",
      ),
      (
        "skill-code-reviewer",
        "严格代码评审",
        "# 严格代码评审清单\n- 按 P0（阻断/安全）、P1（逻辑缺陷/性能）、P2（可维护性）分级。\n- 重点核查空值边界、并发锁、鉴权越权、错误吞没与资源泄漏。\n- 每条问题给出具体代码位置与最小可行修复方案。",
      ),
      (
        "skill-concise-cn",
        "精炼中文表达",
        "# 精炼表达约束\n- 禁止开场寒暄和复述问题。\n- 优先用编号列表与 Markdown 表格表达复杂信息。\n- 若问题存在关键前提缺失，先给最优默认答案，再补充 1~2 个澄清问题。",
      ),
    ];
    let defaults = default_skills(now_ms());
    for sk in parsed.skills.iter_mut() {
      let untouched_seed = OLD_SEED_FINGERPRINTS
        .iter()
        .any(|(id, name, content)| sk.id == *id && sk.name == *name && sk.content == *content);
      if untouched_seed {
        if let Some(def) = defaults.iter().find(|d| d.id == sk.id) {
          sk.name = def.name.clone();
          sk.description = def.description.clone();
          sk.category = def.category.clone();
          sk.content = def.content.clone();
        }
      }
    }
  }
  if parsed.quick_prompts.is_empty() {
    parsed.quick_prompts = default_quick_prompts();
  } else {
    // Same untouched-seed migration for the default quick prompts.
    const OLD_QP_FINGERPRINTS: [(&str, &str, &str); 4] = [
      ("qp-summary", "总结要点", "请将上述内容提炼为 3~5 条核心结论，并列出下一步行动项："),
      ("qp-verify", "核查来源", "请逐条核查上述结论中的关键事实与数据来源，标出不确定项："),
      ("qp-table", "转成表格", "请把上述信息整理为结构化 Markdown 对比表格，突出差异与结论："),
      ("qp-continue", "继续深入", "请顺着当前思路继续展开细节，补充可执行方案与潜在风险："),
    ];
    let defaults = default_quick_prompts();
    for qp in parsed.quick_prompts.iter_mut() {
      let untouched = OLD_QP_FINGERPRINTS
        .iter()
        .any(|(id, label, content)| qp.id == *id && qp.label == *label && qp.content == *content);
      if untouched {
        if let Some(def) = defaults.iter().find(|d| d.id == qp.id) {
          qp.label = def.label.clone();
          qp.content = def.content.clone();
        }
      }
    }
  }
  // Migrate untouched Chinese default account aliases, keeping the number.
  // Aliases the user renamed themselves do not match the exact default
  // pattern ("待登录账号 N" / "Muse 账号 N") and are left alone.
  for acc in parsed.accounts.iter_mut() {
    for (old_prefix, new_prefix) in [
      ("待登录账号", "Akun Belum Login"),
      ("Muse 账号", "Akun Muse"),
    ] {
      if let Some(rest) = acc.alias.strip_prefix(old_prefix) {
        let rest = rest.trim();
        if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
          acc.alias = format!("{new_prefix} {rest}");
        }
      }
    }
  }
  // Stored group-chat rows from before the localization: own sender name
  // and review stage labels.
  for g in parsed.group_chats.iter_mut() {
    for m in g.messages.iter_mut() {
      if m.role == "user" && m.sender_name == "我" {
        m.sender_name = "Saya".into();
      }
      if let Some(stage) = m.stage_label.as_deref() {
        m.stage_label = Some(
          match stage {
            "方案初稿" => "Draf Awal",
            "交叉评审" => "Tinjauan Silang",
            "综合定稿" => "Final Terpadu",
            other => other,
          }
          .to_string(),
        );
      }
    }
  }
  for sk in parsed.skills.iter_mut() {
    if sk.category == "自定义" {
      sk.category = "Kustom".into();
    }
  }
  if let Some(pl) = parsed.plugins.iter_mut().find(|p| p.id == "builtin-auto-approve") {
    pl.enabled = parsed.settings.auto_approve;
  }
  parsed
}

pub fn save_store_atomic(store: &MuseStoreFile, path: &Path) {
  if let Some(dir) = path.parent() {
    let _ = fs::create_dir_all(dir);
  }
  let Ok(json) = serde_json::to_string_pretty(store) else {
    return;
  };
  let tmp = path.with_extension(format!("tmp.{}", uuid::Uuid::new_v4()));
  if fs::write(&tmp, json).is_ok() {
    if fs::rename(&tmp, path).is_err() {
      let _ = fs::copy(&tmp, path);
      let _ = fs::remove_file(&tmp);
    }
  }
}
