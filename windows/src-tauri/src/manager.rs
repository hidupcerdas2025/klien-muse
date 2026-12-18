use crate::crypto_backup::{
  decrypt_backup_envelope, encrypt_backup_payload, extract_email_hint_from_cookies,
  format_cookies_export, is_muse_allowed_cookie_domain, normalize_account_proxy,
  parse_cookie_input, parse_legacy_chrome_export, pull_encrypted_webdav, push_encrypted_webdav,
  summarize_cookie_expiry, test_proxy_connection, test_webdav_connection,
};
use crate::group_engine::{
  build_group_member_prompt, build_review_stage_instruction, evaluate_account_quota,
  execute_local_cli_turn, execute_openai_api_turn, execute_plugin_webhook,
  fill_production_template, next_worker_index, parse_at_mentions, parse_production_report,
  parse_skill_markdown, scan_local_skills_directory, serialize_skill_markdown,
  slugify_skill_name, summarize_latest_round, validate_custom_plugin_manifest, AccountQuotaEval,
  EligibleMember,
};
use crate::models::{
  ensure_builtin_plugins, generate_random_hex, generate_relay_e2ee_key, load_store,
  merge_site_adapters, now_ms, resolve_adapter_for_host, save_store_atomic, AccountBotState,
  AccountPageError, BackupPayload, CookieSpec, DownloadItemRecord, ExternalAgentRecord,
  GroupChatMessage, GroupChatRecord, GroupMemberRole, GroupProductionConfig, GroupProductionItem,
  GroupProductionState, GroupSharedSkill, ManagerSnapshot, MemberKey,
  MuseAccountRecord, MuseStoreFile, PluginSlashCommand, QuickPromptRecord, QuotaDetail, RelayState,
  SiteAdapterConfig, SiteAdaptersSnapshot, SkillRecord, SyncImportSummary, UpdateState,
  WebDavConfig,
};
use crate::muse_scripts;
use crate::proxy_bridge::{needs_bridge, start_bridge, BridgeHandle};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, LogicalPosition, LogicalSize, Manager};
use tokio::sync::Mutex;
use url::Url;

const SIDEBAR_WIDTH: f64 = 284.0;
const TOP_BAR_HEIGHT: f64 = 44.0;
const ACCOUNT_SUBBAR_HEIGHT: f64 = 78.0;
const SPLIT_HEADER_HEIGHT: f64 = 32.0;
const SPLIT_DIVIDER_WIDTH: f64 = 6.0;
const MAX_WARM_VIEWS: usize = 8;
const AUTO_ROUTE_COOLDOWN_MS: i64 = 45_000;
const DEFAULT_TURN_TIMEOUT_SECS: u64 = 180;

struct WarmEntry {
  account_id: String,
  webview_label: String,
  ready: bool,
  is_foreground: bool,
  last_used_ms: i64,
}

struct InnerState {
  user_data_dir: PathBuf,
  store_path: PathBuf,
  skills_dir: PathBuf,
  store: MuseStoreFile,
  active_section: String,
  active_account_id: Option<String>,
  active_group_id: Option<String>,
  modal_open: bool,
  sidebar_collapsed: bool,
  mini_mode: bool,
  pre_mini_size: Option<(f64, f64)>,
  split_secondary_account_id: Option<String>,
  split_ratio: f64,
  active_zoom: HashMap<String, f64>,
  notice: Option<String>,
  update_state: UpdateState,
  warm_pool: HashMap<String, WarmEntry>,
  proxy_bridges: HashMap<String, BridgeHandle>,
  account_errors: HashMap<String, String>,
  account_bot_states: HashMap<String, String>,
  syncing_account_ids: HashSet<String>,
  typed_email_hints: HashMap<String, String>,
  busy_members: HashSet<String>,
  in_flight_group_counts: HashMap<String, usize>,
  active_member_turns: HashSet<String>,
  cooldown_until_ms: HashMap<String, i64>,
  last_assigned_ms: HashMap<String, i64>,
  sticky_channel_account: HashMap<String, MemberKey>,
  production_loops: HashSet<String>,
  group_context_synced: HashMap<String, String>,
  downloads: Vec<DownloadItemRecord>,
  pending_dl_by_url: HashMap<String, VecDeque<(String, PathBuf)>>,
  relay_state: RelayState,
}

static POPUP_COUNTER: AtomicU64 = AtomicU64::new(0);
// Label webview akun wajib unik per pembuatan: sesudah sakelar
// diagnostik/proxy/timezone diubah, webview lama ditutup lalu akun
// langsung dibuka ulang dengan label lama yang sama ("acc-{id}").
// Penutupan child webview bersifat asinkron dan labelnya bisa masih
// terdaftar, sehingga add_child gagal dan akun stuck tidak bisa
// dibuka sampai aplikasi direstart. Counter ini membuat label baru
// selalu berbeda; semua pemakai label membaca entry.webview_label.
static ACCOUNT_VIEW_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Kredensial acak jembatan proxy satu akun (lihat proxy_bridge).
/// Hanya hidup di memori selama webview akun itu ada; tidak pernah
/// masuk log/notice/UI dan berganti tiap jembatan dimulai ulang.
#[derive(Clone)]
struct BridgeAuth {
  port: u16,
  username: String,
  password: String,
}

/// Registry popup per akun: account_id -> label jendela popup yang
/// sedang terbuka. Mutex sinkron terpisah dari InnerState karena
/// callback new-window/destroyed berjalan sinkron di thread utama dan
/// tidak boleh menunggu Mutex async. Semua jalur yang mengeluarkan
/// akun dari warm pool (evict, hapus akun, bersihkan sesi, ganti
/// konfigurasi proxy/timezone, impor backup) menutup popup akun itu
/// lebih dulu lewat close_account_popups, supaya popup tidak tertinggal
/// memakai profil/jembatan yang sudah dimatikan.
type PopupRegistry = Arc<std::sync::Mutex<HashMap<String, HashSet<String>>>>;

fn register_popup(popups: &PopupRegistry, account_id: &str, label: &str) {
  if let Ok(mut reg) = popups.lock() {
    reg
      .entry(account_id.to_string())
      .or_default()
      .insert(label.to_string());
  }
}

fn unregister_popup(popups: &PopupRegistry, account_id: &str, label: &str) {
  if let Ok(mut reg) = popups.lock() {
    if let Some(labels) = reg.get_mut(account_id) {
      labels.remove(label);
      if labels.is_empty() {
        reg.remove(account_id);
      }
    }
  }
}

/// Tutup semua popup akun ini dan kosongkan registry-nya. Label basi
/// (jendela sudah ditutup user sebelum event Destroyed sempat
/// terdaftar) dilewati diam-diam.
fn close_account_popups(app: &AppHandle, popups: &PopupRegistry, account_id: &str) {
  let labels: Vec<String> = popups
    .lock()
    .ok()
    .and_then(|mut reg| reg.remove(account_id))
    .map(|set| set.into_iter().collect())
    .unwrap_or_default();
  for label in labels {
    if let Some(window) = app.get_webview_window(&label) {
      let _ = window.close();
    }
  }
}

/// Pasang handler BasicAuthenticationRequested WebView2 yang menjawab
/// tantangan 407 jembatan proxy lokal dengan token acak akun ini.
///
/// Kredensial tidak bisa ditaruh di --proxy-server/proxy_url (Chromium
/// menolak proxy URL ber-username:password), jadi satu-satunya jalur
/// adalah event ini. Handler hanya menjawab bila URI tantangan persis
/// jembatan akun ini (http://127.0.0.1:<port>); tantangan autentikasi
/// situs biasa dibiarkan ke dialog bawaan WebView2 supaya token
/// jembatan tidak pernah terkirim ke situs. Mengembalikan false bila
/// handler gagal dipasang — pemanggil wajib membatalkan webview akun
/// berproxy daripada membiarkannya gagal/dialihkan diam-diam.
fn install_bridge_auth_handler(
  platform: tauri::webview::PlatformWebview,
  auth: &BridgeAuth,
) -> bool {
  #[cfg(windows)]
  {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_10;
    use webview2_com::BasicAuthenticationRequestedEventHandler;
    use windows_core::{Interface as _, PCWSTR, PWSTR};

    let port = auth.port;
    let username = auth.username.clone();
    let password = auth.password.clone();
    let handler = BasicAuthenticationRequestedEventHandler::create(Box::new(
      move |_sender, args| {
        let Some(args) = args else {
          return Ok(());
        };
        let mut uri = PWSTR::null();
        unsafe { args.Uri(&mut uri)? };
        let uri_text = unsafe { uri.to_string() }.unwrap_or_default();
        let is_bridge = Url::parse(&uri_text)
          .map(|u| {
            u.scheme() == "http"
              && u.host_str() == Some("127.0.0.1")
              && u.port() == Some(port)
          })
          .unwrap_or(false);
        if !is_bridge {
          return Ok(());
        }
        let response = unsafe { args.Response()? };
        let user_w: Vec<u16> = username.encode_utf16().chain(std::iter::once(0)).collect();
        let pass_w: Vec<u16> = password.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
          response.SetUserName(PCWSTR::from_raw(user_w.as_ptr()))?;
          response.SetPassword(PCWSTR::from_raw(pass_w.as_ptr()))?;
        }
        Ok(())
      },
    ));
    unsafe {
      let Ok(core) = platform.controller().CoreWebView2() else {
        return false;
      };
      let Ok(core10) = core.cast::<ICoreWebView2_10>() else {
        return false;
      };
      let mut token = 0i64;
      core10
        .add_BasicAuthenticationRequested(&handler, &mut token)
        .is_ok()
    }
  }
  #[cfg(not(windows))]
  {
    let _ = (platform, auth);
    false
  }
}

/// Hasil satu giliran anggota. Timeout sesudah prompt terkirim dibedakan
/// dari kegagalan biasa: agen lama mungkin masih bekerja, jadi mode
/// produksi tidak boleh mengestafetkan item yang sama secara otomatis
/// (anti-dobel) dan teks parsial timeout tidak dianggap selesai.
enum MemberTurnOutcome {
  Reply(String),
  Failed,
  TimeoutAfterSend,
}

/// URL yang boleh dibuka jendela popup akun: HTTPS saja, plus about:blank
/// (alur OAuth sering membuka about:blank dulu lalu mengarahkannya).
/// Skema lain (file:, javascript:, data:, aplikasi eksternal) ditolak.
fn is_direct_media_url(url: &Url) -> bool {
  let path = url.path().to_ascii_lowercase();
  [
    ".mp4", ".m4v", ".webm", ".mov", ".mp3", ".m4a", ".wav", ".ogg", ".oga",
    ".pdf", ".png", ".jpg", ".jpeg", ".gif", ".webp",
  ]
  .iter()
  .any(|ext| path.ends_with(ext))
}

fn popup_url_allowed(url: &Url) -> bool {
  // blob: diizinkan agar tautan unduhan/pratinjau video/file di chat yang
  // dibuka sebagai jendela baru tetap bisa diputar/diunduh di popup
  // (blob terikat origin akun yang sama, popup memakai profil yang sama).
  // about:srcdoc dipakai iframe pratinjau pemutar; menolaknya membuat
  // preview video gagal diam-diam.
  if url.scheme() == "https"
    || url.scheme() == "blob"
    || url.as_str() == "about:blank"
    || url.as_str() == "about:srcdoc"
  {
    return true;
  }
  // File media langsung lewat http (mis. tautan video/file chat lama)
  // diizinkan supaya preview/unduhan tetap jalan; permintaan tetap
  // keluar lewat proxy/jembatan akun yang sama. Halaman http biasa
  // tetap ditolak (dengan notice, lihat notify_blocked_navigation).
  if url.scheme() == "http" && is_direct_media_url(url) {
    return true;
  }
  // data: hanya untuk media/dokumen pratinjau (video/audio/gambar/PDF),
  // bukan data:text/html yang bisa jadi halaman phishing di popup akun.
  if url.scheme() == "data" {
    let mime = url.path().split([';', ',']).next().unwrap_or("").to_ascii_lowercase();
    return mime.starts_with("video/")
      || mime.starts_with("audio/")
      || mime.starts_with("image/")
      || mime == "application/pdf";
  }
  false
}

/// Validasi sederhana nama timezone IANA (mis. "Asia/Tokyo",
/// "America/Indiana/Indianapolis", "Etc/GMT+9", "UTC"). Karakter aneh,
/// spasi, dan wilayah yang tidak dikenal ditolak; dipakai saat impor
/// backup supaya timezone rusak/berbahaya tidak dipasang apa adanya.
fn valid_iana_timezone(raw: &str) -> bool {
  let tz = raw.trim();
  if tz.is_empty() || tz.len() > 64 {
    return false;
  }
  if matches!(
    tz,
    "UTC" | "GMT" | "EST" | "MST" | "HST" | "CST6CDT" | "EST5EDT" | "MST7MDT"
      | "PST8PDT" | "Factory"
  ) {
    return true;
  }
  let parts: Vec<&str> = tz.split('/').collect();
  if parts.len() < 2 || parts.len() > 3 {
    return false;
  }
  if !matches!(
    parts[0],
    "Africa" | "America" | "Antarctica" | "Arctic" | "Asia" | "Atlantic"
      | "Australia" | "Europe" | "Indian" | "Pacific" | "Etc" | "US"
      | "Canada" | "Brazil" | "Chile" | "Mexico"
  ) {
    return false;
  }
  parts.iter().all(|part| {
    !part.is_empty()
      && part
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '.'))
      && part.chars().next().map(|c| c.is_ascii_alphabetic()).unwrap_or(false)
  })
}

/// Normalisasi timezone ejaan Indonesia/umum ke IANA. Log live
/// 2026-12-18: user menulis "Asia/Singapura" (ejaan Indonesia),
/// Intl menolaknya dan patch tidak dipasang diam-diam ke
/// Asia/Jakarta. Sekarang ejaan umum dikoreksi saat simpan dan
/// saat dipakai; yang tetap tidak dikenal ditolak bersuara.
fn normalize_timezone(raw: Option<&str>) -> Result<Option<String>, String> {
  let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
    return Ok(None);
  };
  // Kota/negara ejaan Indonesia -> segmen IANA.
  fn alias(seg: &str) -> &str {
    match seg {
      "singapura" => "Singapore", "tokio" | "jepang" => "Tokyo",
      "hongkong" | "hong_kong" => "Hong_Kong", "peking" | "beijing" => "Shanghai",
      "hanoi" | "saigon" => "Ho_Chi_Minh", "rangoon" => "Yangon",
      "dacca" => "Dhaka", "calcutta" | "bombay" | "mumbai" | "delhi" => "Kolkata",
      "moskow" => "Moscow", "roma" => "Rome", "wina" => "Vienna",
      "praha" => "Prague", "warsawa" => "Warsaw", "athena" => "Athens",
      "lisboa" => "Lisbon", "kopenhagen" => "Copenhagen",
      "brussel" => "Brussels", "kairo" => "Cairo",
      "new_york" => "New_York", "los_angeles" => "Los_Angeles",
      "kuala_lumpur" => "Kuala_Lumpur", "ho_chi_minh" => "Ho_Chi_Minh",
      "sao_paulo" => "Sao_Paulo", "buenos_aires" => "Buenos_Aires",
      "mexico_city" => "Mexico_City", "port_moresby" => "Port_Moresby",
      "addis_ababa" => "Addis_Ababa", "dar_es_salaam" => "Dar_es_Salaam",
      _ => "",
    }
  }
  fn region_alias(seg: &str) -> &str {
    match seg {
      "eropa" => "Europe", "amerika" => "America", "afrika" => "Africa",
      "pasifik" => "Pacific", "atlantik" => "Atlantic",
      "asia" => "Asia", "europe" => "Europe", "america" => "America",
      "africa" => "Africa", "australia" => "Australia",
      "pacific" => "Pacific", "atlantic" => "Atlantic", "indian" => "Indian",
      "antarctica" => "Antarctica", "arctic" => "Arctic", "etc" => "Etc",
      _ => "",
    }
  }
  let cleaned = raw.replace(' ', "_");
  let lower = cleaned.to_ascii_lowercase();
  // Nama kota tunggal yang umum -> zona penuh.
  let bare = match lower.as_str() {
    "singapura" | "singapore" => Some("Asia/Singapore"),
    "tokio" | "tokyo" | "jepang" => Some("Asia/Tokyo"),
    "jakarta" => Some("Asia/Jakarta"), "makassar" => Some("Asia/Makassar"),
    "jayapura" => Some("Asia/Jayapura"), "bangkok" => Some("Asia/Bangkok"),
    "kuala_lumpur" => Some("Asia/Kuala_Lumpur"),
    "hongkong" | "hong_kong" => Some("Asia/Hong_Kong"),
    "seoul" => Some("Asia/Seoul"), "shanghai" => Some("Asia/Shanghai"),
    "taipei" => Some("Asia/Taipei"), "manila" => Some("Asia/Manila"),
    "dubai" => Some("Asia/Dubai"), "karachi" => Some("Asia/Karachi"),
    "kolkata" => Some("Asia/Kolkata"), "dhaka" => Some("Asia/Dhaka"),
    "london" => Some("Europe/London"), "paris" => Some("Europe/Paris"),
    "berlin" => Some("Europe/Berlin"), "moskow" | "moscow" => Some("Europe/Moscow"),
    "sydney" => Some("Australia/Sydney"), "perth" => Some("Australia/Perth"),
    "auckland" => Some("Pacific/Auckland"),
    "new_york" => Some("America/New_York"),
    "los_angeles" => Some("America/Los_Angeles"),
    "utc" => Some("UTC"), "gmt" => Some("GMT"),
    _ => None,
  };
  if let Some(z) = bare {
    return Ok(Some(z.to_string()));
  }
  let parts: Vec<String> = cleaned
    .split('/')
    .enumerate()
    .map(|(i, part)| {
      let low = part.to_ascii_lowercase();
      if i == 0 {
        let r = region_alias(&low);
        if !r.is_empty() { return r.to_string(); }
      }
      let a = alias(&low);
      if !a.is_empty() { return a.to_string(); }
      // Segmen lain: kapitalisasi tiap kata (asia/singapore,
      // america/new_york yang belum dikenal alias).
      low.split('_')
        .map(|w| {
          let mut c = w.chars();
          match c.next() {
            Some(f) => f.to_ascii_uppercase().to_string() + c.as_str(),
            None => String::new(),
          }
        })
        .collect::<Vec<_>>()
        .join("_")
    })
    .collect();
  let normalized = parts.join("/");
  if valid_iana_timezone(&normalized) {
    Ok(Some(normalized))
  } else {
    Err(format!(
      "Timezone \"{raw}\" tidak dikenal. Pakai nama IANA, misalnya Asia/Singapore, Asia/Tokyo, Asia/Jakarta."
    ))
  }
}

/// Jam mulai produksi wajib format HH:MM 00:00-23:59.
fn valid_hhmm(raw: &str) -> bool {
  let bytes = raw.as_bytes();
  if bytes.len() != 5 || bytes[2] != b':' {
    return false;
  }
  let digit = |b: u8| b.is_ascii_digit();
  if !digit(bytes[0]) || !digit(bytes[1]) || !digit(bytes[3]) || !digit(bytes[4]) {
    return false;
  }
  let hour = (bytes[0] - b'0') * 10 + (bytes[1] - b'0');
  let minute = (bytes[3] - b'0') * 10 + (bytes[4] - b'0');
  hour <= 23 && minute <= 59
}

/// Argumen browser WebView2 untuk webview akun dan popup-nya.
///
/// `--autoplay-policy=no-user-gesture-required`: pratinjau video di chat
/// biasanya memanggil play() sesudah fetch URL/blob selesai, yaitu di luar
/// jendela user-gesture klik thumbnail, sehingga kebijakan autoplay bawaan
/// WebView2 (profil segar tanpa media-engagement) menolaknya dan video
/// tidak pernah jalan. Argumen ini mengizinkannya seperti browser biasa
/// yang sudah mengenal situsnya.
///
/// PENTING: menyetel additional_browser_args MENGGANTIKAN argumen bawaan
/// wry, bukan menambah. Jadi argumen bawaan wry
/// (--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection) dan
/// --proxy-server dari proxy_url harus ditulis ulang di sini, kalau tidak
/// akun berproxy diam-diam keluar lewat IP rumah.
/// User agent browser desktop biasa (Chrome Windows) untuk webview
/// akun + popup, tanpa penanda Edg/WebView2. Log kemampuan
/// 2026-12-18: UA bawaan WebView2 berakhiran Edg/159 dan brands
/// memuat "Microsoft Edge WebView2"; di browser HP user video chat
/// bisa diputar+diunduh, di webview ini situs tidak membuat pemutar
/// dan Save tidak meminta URL. Versi mayor mengikuti Chromium
/// WebView2 terpasang saat log diambil; samakan dengan brands di
/// muse_scripts::IDENTITY_INIT_JS bila naik mayor.
const ACCOUNT_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) \
  AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36";

/// UA mobile diagnostik (sakelar per akun, default mati): menguji
/// apakah situs hanya memberi pemutar/Save video ke mobile, karena
/// di browser HP bisa sedangkan webview desktop tidak, walau tanpa
/// proxy. Risiko tata letak chat jadi mobile.
const ACCOUNT_USER_AGENT_MOBILE: &str = "Mozilla/5.0 (Linux; Android 14; Pixel 8) \
  AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Mobile Safari/537.36";

fn account_browser_args(proxy_url: Option<&Url>) -> String {
  let mut args = String::from(
    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection \
     --autoplay-policy=no-user-gesture-required",
  );
  if let Some(px) = proxy_url {
    if let Some(host) = px.host_str() {
      // Chromium tidak mengenal skema socks5h; petakan ke socks5
      // (resolusi DNS sisi proxy adalah perilaku bawaan SOCKS5 Chromium).
      let scheme = if px.scheme() == "socks5h" { "socks5" } else { px.scheme() };
      let port = px.port().unwrap_or(match scheme {
        "socks5" => 1080,
        "https" => 443,
        _ => 80,
      });
      // host_str() IPv6 sudah berbentuk "[::1]"; lepas kurungnya dulu
      // supaya tidak jadi kurung dobel "[[::1]]".
      let bare_host = host.trim_start_matches('[').trim_end_matches(']');
      let host_part = if bare_host.contains(':') {
        format!("[{bare_host}]")
      } else {
        bare_host.to_string()
      };
      args.push_str(&format!(" --proxy-server={scheme}://{host_part}:{port}"));
    }
  }
  args
}

/// Izin media yang selalu diizinkan di webview akun/popup: autoplay
/// (pratinjau video/audio chat), akses sistem kunci media (DRM/EME bila
/// pemutar memintanya), dan unduhan otomatis beruntun (unduh file chat).
/// Izin lain (kamera, mikrofon, lokasi, dll.) tetap perilaku bawaan
/// WebView2 yang meminta persetujuan user.
fn media_permission_response(
  kind: tauri::webview::PermissionKind,
) -> tauri::webview::PermissionResponse {
  use tauri::webview::{PermissionKind, PermissionResponse};
  match kind {
    PermissionKind::Autoplay
    | PermissionKind::MediaKeySystemAccess
    | PermissionKind::AutomaticDownloads
    // Save dari menu video/file chat memakai File System Access
    // (showSaveFilePicker); izin bawaan WebView2 tidak punya UI
    // persetujuan sehingga picker ditolak diam-diam dan Save gagal
    // tanpa pemberitahuan. Picker tetap memilih berkas oleh user.
    | PermissionKind::FileSystemAccess => PermissionResponse::Allow,
    _ => PermissionResponse::Default,
  }
}

/// Notice kegagalan yang terlihat user (sumber Mandarin, diterjemahkan
/// kamus i18n EN/ID seperti notice lain). Dipakai supaya penolakan
/// navigasi/popup tidak lagi diam-diam. Hanya skema yang disebut,
/// bukan URL penuh (bisa memuat token tautan unduhan).
/// Log diagnostik unduhan ke %TEMP%\muse-switcher-download.log
/// (pola log jembatan proxy). Hanya skema+host, jalur shim, nama
/// berkas, ukuran, dan hasil — tanpa URL penuh bertoken, tanpa
/// kredensial, tanpa isi berkas. Dipakai satu putaran diagnosis
/// berikutnya bila Save video chat masih gagal: baris shim dari
/// halaman disedot probe (lihat drain_save_log), baris backend dari
/// handler unduhan/navigasi/popup ditulis langsung di sini.
static DOWNLOAD_LOG_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn download_log(line: &str) {
  let _guard = DOWNLOAD_LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
  let path = std::env::temp_dir().join("muse-switcher-download.log");
  if std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0) > 1024 * 1024 {
    let _ = std::fs::OpenOptions::new()
      .write(true)
      .truncate(true)
      .open(&path);
  }
  if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
    use std::io::Write as _;
    let _ = writeln!(f, "{} {line}", now_ms());
  }
}

/// Skema+host saja untuk log; path/query URL unduhan bisa memuat token.
fn url_scheme_host(url: &Url) -> String {
  format!(
    "{}://{}",
    url.scheme(),
    url.host_str().unwrap_or("")
  )
}

/// Catat navigasi yang DIIZINKAN ke host selain muse.ai / file media
/// langsung: jalur Save situs bisa berupa navigasi anchor https tanpa
/// atribut download yang sebelumnya tidak terlihat di log sama sekali.
/// Hanya skema+host; navigasi muse.ai biasa tidak dicatat agar log
/// tidak banjir.
fn log_allowed_navigation(url: &Url) {
  let host = url.host_str().unwrap_or("");
  let is_muse = host == "muse.ai" || host.ends_with(".muse.ai");
  if !is_muse && matches!(url.scheme(), "https" | "http") {
    download_log(&format!("navigasi diizinkan {}", url_scheme_host(url)));
  }
}

fn notify_notice(mgr: &Arc<AppManager>, app: &AppHandle, msg: String) {
  let mgr_c = Arc::clone(mgr);
  let app_c = app.clone();
  tauri::async_runtime::spawn(async move {
    {
      let mut st = mgr_c.inner.lock().await;
      st.notice = Some(msg);
    }
    mgr_c.emit_snapshot(&app_c).await;
  });
}

fn notify_blocked_navigation(mgr: &Arc<AppManager>, app: &AppHandle, url: &Url) {
  // about:/blob:/data: media yang ditolak adalah urusan internal
  // pemutar; yang perlu dijelaskan ke user adalah tautan http/skema
  // eksternal yang benar-benar dia klik.
  download_log(&format!(
    "navigasi ditolak {}",
    url_scheme_host(url)
  ));
  if matches!(url.scheme(), "about" | "blob") {
    return;
  }
  notify_notice(
    mgr,
    app,
    format!(
      "已阻止打开不安全链接（{}），下载/预览未执行",
      url.scheme()
    ),
  );
}

/// Buka permintaan new-window dari webview akun sebagai jendela popup Tauri
/// yang membawa sesi akun yang sama: data directory (cookie/storage),
/// proxy efektif (termasuk jembatan lokal), dan timezone akun itu.
/// Tanpa handler ini, wry/WebView2 menolak semua window.open/target=_blank
/// secara bawaan, sehingga tautan connect konektor (mis. Google Drive)
/// tidak pernah terbuka. Popup tidak mendapat capability IPC apa pun
/// (capability hanya untuk webview "manager"), dan navigasinya dibatasi
/// HTTPS/about:blank. window.close() dari halaman connect menutup popup
/// ini dan mengembalikan fokus ke webview akun seperti di browser biasa.
fn open_account_popup(
  mgr: Arc<AppManager>,
  app: &AppHandle,
  account_id: String,
  popups: PopupRegistry,
  url: Url,
  features: tauri::webview::NewWindowFeatures,
  profile_dir: PathBuf,
  proxy_url: Option<Url>,
  bridge_auth: Option<BridgeAuth>,
  timezone: Option<String>,
  mobile_identity: bool,
) -> tauri::webview::NewWindowResponse<tauri::Wry> {
  if !popup_url_allowed(&url) {
    download_log(&format!(
      "popup ditolak {} akun={account_id}",
      url_scheme_host(&url)
    ));
    notify_blocked_navigation(&mgr, app, &url);
    return tauri::webview::NewWindowResponse::Deny;
  }
  download_log(&format!(
    "popup dibuka {} akun={account_id}",
    url_scheme_host(&url)
  ));
  // Akun berproxy (jembatan bertoken): popup TIDAK boleh mulai memuat
  // URL jaringan sebelum handler token terpasang, kalau tidak
  // permintaan pertama kena 407 dan unduhan/preview/connect gagal.
  // Popup ditahan di about:blank, handler dipasang, baru dinavigasikan
  // ke tujuan di jendela yang sama sehingga relasi opener OAuth tetap
  // utuh. Target blob:/data: tidak menyentuh jaringan (tidak ada 407)
  // dan harus dimuat langsung agar blob opener tetap ter-resolve.
  let hold_for_bridge = bridge_auth.is_some()
    && matches!(url.scheme(), "https" | "http");
  let initial_url = if hold_for_bridge {
    Url::parse("about:blank").unwrap()
  } else {
    url.clone()
  };
  let n = POPUP_COUNTER.fetch_add(1, Ordering::SeqCst);
  let label = format!("acc-popup-{n}");
  // Daftarkan sebelum build supaya evict/hapus akun yang terjadi
  // bersamaan tetap menemukan dan menutup popup ini.
  register_popup(&popups, &account_id, &label);
  let browser_args = account_browser_args(proxy_url.as_ref());
  let mut builder = tauri::WebviewWindowBuilder::new(
    app,
    label.clone(),
    tauri::WebviewUrl::External(initial_url),
  )
  .title("Muse Switcher")
  .inner_size(980.0, 760.0)
  .min_inner_size(480.0, 420.0)
  .data_directory(profile_dir.clone())
  // window_features membawa environment WebView2 opener; di Windows
  // popup wajib memakai environment yang sama dengan webview akun agar
  // sesi/cookie dan proxy-nya sama persis.
  .window_features(features)
  // Argumen sama persis dengan webview akun (autoplay + proxy) agar
  // environment WebView2 popup konsisten dengan opener-nya.
  .additional_browser_args(&browser_args)
  // Identitas browser desktop biasa, sama dengan webview akun:
  // UA tanpa Edg/WebView2 + brands JS selaras, dipasang paling awal
  // sebelum skrip situs membaca navigator.
  .user_agent(if mobile_identity { ACCOUNT_USER_AGENT_MOBILE } else { ACCOUNT_USER_AGENT })
  .initialization_script_for_all_frames(if mobile_identity {
    muse_scripts::MOBILE_IDENTITY_INIT_JS
  } else {
    muse_scripts::IDENTITY_INIT_JS
  });
  // Timezone akun dipasang SEBELUM shim Save: log kemampuan di shim
  // membaca Intl saat shim jalan, jadi urutan lama (timezone sesudah
  // shim) membuat log selalu menunjukkan timezone sistem PC.
  // Wajib for_all_frames seperti identitas/shim: skrip main-frame-only
  // terbukti tidak terpasang sebelum shim membaca Intl (log kemampuan
  // PR #37 tetap tz=Asia/Jakarta walau kolom akun Asia/Singapore),
  // sedangkan skrip for_all_frames terbukti jalan berurutan.
  if let Some(tz) = timezone.as_deref().filter(|t| !t.trim().is_empty()) {
    let used = normalize_timezone(Some(tz)).ok().flatten()
      .unwrap_or_else(|| tz.trim().to_string());
    download_log(&format!("timezone akun input={} dipakai={used} popup akun={account_id}", tz.trim()));
    builder = builder
      .initialization_script_for_all_frames(&muse_scripts::timezone_override_js(&used));
  }
  builder = builder
  // Shim Save yang sama dengan webview akun: popup penampil/unduhan
  // sebelumnya tidak punya skrip injeksi apa pun, jadi Save di popup
  // tidak pernah sampai handler unduhan. Shim hanya aktif di host
  // muse.ai / frame turunan muse.ai, halaman OAuth tidak disentuh.
  .initialization_script_for_all_frames(muse_scripts::SAVE_SHIM_INIT_JS)
  .on_permission_request(|_wv, kind| media_permission_response(kind))
  .on_navigation({
    let mgr_nav = Arc::clone(&mgr);
    let app_nav = app.clone();
    move |u| {
      let allowed = popup_url_allowed(u);
      if allowed {
        log_allowed_navigation(u);
      } else {
        notify_blocked_navigation(&mgr_nav, &app_nav, u);
      }
      allowed
    }
  })
  .on_document_title_changed(|window, title| {
    if !title.trim().is_empty() {
      let _ = window.set_title(&title);
    }
  });
  if let Some(px) = &proxy_url {
    builder = builder.proxy_url(px.clone());
  }
  // Unduhan dari popup (mis. tautan video/file chat yang membuka jendela
  // baru) memakai handler yang sama dengan webview akun: simpan ke folder
  // unduhan pilihan user dan tampil di daftar unduhan aplikasi. Tanpa ini
  // unduhan di popup gagal diam-diam karena tidak ada UI simpan WebView2.
  // Popup tetap keluar lewat proxy/jembatan akun yang sama (proxy_url di
  // atas), jadi unduhan tidak jatuh ke IP rumah.
  let mgr_dl = Arc::clone(&mgr);
  let app_dl = app.clone();
  builder = builder.on_download(move |_wv, event| {
    mgr_dl.handle_download_event(&app_dl, event)
  });
  // Popup di dalam popup (mis. langkah OAuth berikutnya) diperlakukan sama.
  let mgr_nested = Arc::clone(&mgr);
  let app_nested = app.clone();
  let account_nested = account_id.clone();
  let popups_nested = Arc::clone(&popups);
  let profile_nested = profile_dir;
  let proxy_nested = proxy_url;
  let bridge_nested = bridge_auth.clone();
  let tz_nested = timezone;
  let mobile_nested = mobile_identity;
  builder = builder.on_new_window(move |u, f| {
    open_account_popup(
      Arc::clone(&mgr_nested),
      &app_nested,
      account_nested.clone(),
      Arc::clone(&popups_nested),
      u,
      f,
      profile_nested.clone(),
      proxy_nested.clone(),
      bridge_nested.clone(),
      tz_nested.clone(),
      mobile_nested,
    )
  });
  match builder.build() {
    Ok(window) => {
      // Popup memakai token jembatan yang sama dengan webview akunnya.
      // Bila ditahan di about:blank, navigasi ke tujuan hanya sesudah
      // handler token terkonfirmasi terpasang di callback ini; gagal
      // pasang = popup ditutup dengan notice, bukan dibiarkan kena 407
      // atau jatuh ke IP rumah.
      if let Some(auth) = bridge_auth {
        let win_c = window.clone();
        let mgr_c = Arc::clone(&mgr);
        let app_c = app.clone();
        let target = url.clone();
        let queued = window.with_webview(move |platform| {
          let installed = install_bridge_auth_handler(platform, &auth);
          if installed {
            if hold_for_bridge && win_c.navigate(target).is_err() {
              notify_notice(
                &mgr_c,
                &app_c,
                "打开下载/预览窗口失败，请重试".to_string(),
              );
              let _ = win_c.close();
            }
          } else {
            notify_notice(
              &mgr_c,
              &app_c,
              "本地代理桥启动失败：无法监听本地端口，账号视图未打开以避免直连"
                .to_string(),
            );
            let _ = win_c.close();
          }
        });
        if queued.is_err() {
          notify_notice(
            &mgr,
            app,
            "打开下载/预览窗口失败，请重试".to_string(),
          );
          let _ = window.close();
        }
      }
      // Popup yang ditutup user (atau window.close() dari halaman
      // connect) dibersihkan dari registry.
      let reg = Arc::clone(&popups);
      let acc = account_id.clone();
      let lbl = label.clone();
      window.on_window_event(move |event| {
        if matches!(event, tauri::WindowEvent::Destroyed) {
          unregister_popup(&reg, &acc, &lbl);
        }
      });
      tauri::webview::NewWindowResponse::Create { window }
    }
    Err(_) => {
      unregister_popup(&popups, &account_id, &label);
      notify_notice(&mgr, app, "打开下载/预览窗口失败，请重试".to_string());
      tauri::webview::NewWindowResponse::Deny
    }
  }
}

pub struct AppManager {
  inner: Mutex<InnerState>,
  /// Popup terbuka per akun (lihat PopupRegistry).
  popup_registry: PopupRegistry,
  /// Cache folder unduhan pilihan user (kosong = Downloads bawaan).
  /// Handler download berjalan sinkron, jadi tidak bisa menunggu Mutex
  /// async InnerState; cache ini diperbarui saat pengaturan diubah.
  download_dir_cache: std::sync::Mutex<String>,
}

impl AppManager {
  pub fn new(app_version: &str) -> Self {
    let base = dirs::data_dir()
      .unwrap_or_else(|| PathBuf::from("."))
      .join("MuseSwitcher");
    let skills_dir = base.join("skills");
    let _ = fs::create_dir_all(&skills_dir);
    let store_path = base.join("muse-switcher-store.json");
    let store = load_store(&store_path);
    let active_account_id = store
      .last_active_account_id
      .clone()
      .filter(|id| store.accounts.iter().any(|a| &a.id == id))
      .or_else(|| store.accounts.first().map(|a| a.id.clone()));
    let active_group_id = store.group_chats.first().map(|g| g.id.clone());
    let initial_download_dir = store.settings.download_dir.clone();

    Self {
      inner: Mutex::new(InnerState {
        user_data_dir: base,
        store_path,
        skills_dir,
        store,
        active_section: "accounts".into(),
        active_account_id,
        active_group_id,
        modal_open: false,
        sidebar_collapsed: false,
        mini_mode: false,
        pre_mini_size: None,
        split_secondary_account_id: None,
        split_ratio: 0.5,
        active_zoom: HashMap::new(),
        notice: None,
        update_state: UpdateState::initial(app_version),
        warm_pool: HashMap::new(),
        proxy_bridges: HashMap::new(),
        account_errors: HashMap::new(),
        account_bot_states: HashMap::new(),
        syncing_account_ids: HashSet::new(),
        typed_email_hints: HashMap::new(),
        busy_members: HashSet::new(),
        in_flight_group_counts: HashMap::new(),
        active_member_turns: HashSet::new(),
        cooldown_until_ms: HashMap::new(),
        last_assigned_ms: HashMap::new(),
        sticky_channel_account: HashMap::new(),
        production_loops: HashSet::new(),
        group_context_synced: HashMap::new(),
        downloads: Vec::new(),
        pending_dl_by_url: HashMap::new(),
        relay_state: RelayState::idle(17420),
      }),
      download_dir_cache: std::sync::Mutex::new(initial_download_dir),
      popup_registry: Arc::new(std::sync::Mutex::new(HashMap::new())),
    }
  }

  pub async fn minimize_to_tray_enabled(&self) -> bool {
    self.inner.lock().await.store.settings.minimize_to_tray
  }

  fn make_snapshot_locked(st: &InnerState) -> ManagerSnapshot {
    let adapters = merge_site_adapters(&st.store.site_adapter_overrides);
    let ov_json = if st.store.site_adapter_overrides.is_empty() {
      String::new()
    } else {
      serde_json::to_string_pretty(&st.store.site_adapter_overrides).unwrap_or_default()
    };
    ManagerSnapshot {
      platform: if cfg!(windows) { "win32" } else { "darwin" }.into(),
      app_version: st.update_state.current_version.clone(),
      active_section: st.active_section.clone(),
      accounts: st.store.accounts.clone(),
      active_account_id: st.active_account_id.clone(),
      warm_account_ids: st
        .warm_pool
        .iter()
        .filter(|(k, e)| e.ready || Some((*k).clone()) == st.active_account_id)
        .map(|(k, _)| k.clone())
        .collect(),
      account_errors: st
        .account_errors
        .iter()
        .map(|(k, v)| AccountPageError {
          account_id: k.clone(),
          message: v.clone(),
        })
        .collect(),
      account_bot_states: st
        .account_bot_states
        .iter()
        .map(|(k, v)| AccountBotState {
          account_id: k.clone(),
          status: v.clone(),
        })
        .collect(),
      syncing_account_ids: st.syncing_account_ids.iter().cloned().collect(),
      group_chats: st.store.group_chats.clone(),
      active_group_id: st.active_group_id.clone(),
      external_agents: st.store.external_agents.clone(),
      skills: st.store.skills.clone(),
      plugins: st.store.plugins.clone(),
      quick_prompts: st.store.quick_prompts.clone(),
      site_adapters: SiteAdaptersSnapshot {
        adapters,
        has_overrides: !st.store.site_adapter_overrides.is_empty(),
        override_json: ov_json,
      },
      settings: st.store.settings.clone(),
      global_shortcut_active: false,
      global_shortcut_error: None,
      notice: st.notice.clone(),
      user_data_dir: st.user_data_dir.to_string_lossy().to_string(),
      skills_dir: st.skills_dir.to_string_lossy().to_string(),
      update_state: st.update_state.clone(),
      downloads: st.downloads.clone(),
      relay_state: st.relay_state.clone(),
    }
  }

  fn emit_snapshot_value(app: &AppHandle, snap: &ManagerSnapshot) {
    if let Some(mgr_wv) = app.get_webview("manager") {
      if let Ok(json) = serde_json::to_string(snap) {
        let js = format!("window.__museOnSnapshot && window.__museOnSnapshot({json});");
        let _ = mgr_wv.eval(&js);
      }
    }
  }

  async fn emit_snapshot(&self, app: &AppHandle) -> ManagerSnapshot {
    let snap = {
      let st = self.inner.lock().await;
      Self::make_snapshot_locked(&st)
    };
    Self::emit_snapshot_value(app, &snap);
    snap
  }

  async fn persist_and_emit(&self, app: &AppHandle) -> ManagerSnapshot {
    let snap = {
      let st = self.inner.lock().await;
      save_store_atomic(&st.store, &st.store_path);
      Self::make_snapshot_locked(&st)
    };
    Self::emit_snapshot_value(app, &snap);
    snap
  }

  fn stage_bounds_for_window(app: &AppHandle, sidebar_collapsed: bool, mini_mode: bool) -> (f64, f64, f64, f64) {
    let (win_w, win_h) = app
      .get_window("main")
      .and_then(|w| {
        let sz = w.inner_size().ok()?;
        let sf = w.scale_factor().ok().unwrap_or(1.0).max(0.5);
        Some(((sz.width as f64) / sf, (sz.height as f64) / sf))
      })
      .unwrap_or((1360.0, 880.0));
    let left_w = if sidebar_collapsed || mini_mode { 0.0 } else { SIDEBAR_WIDTH };
    let top_inset = if mini_mode { TOP_BAR_HEIGHT } else { TOP_BAR_HEIGHT + ACCOUNT_SUBBAR_HEIGHT };
    let w = (win_w - left_w).max(200.0);
    let h = (win_h - top_inset).max(200.0);
    (left_w, top_inset, w, h)
  }

  fn apply_layout_locked(app: &AppHandle, st: &mut InnerState) {
    let (win_w, win_h) = app
      .get_window("main")
      .and_then(|w| {
        let sz = w.inner_size().ok()?;
        let sf = w.scale_factor().ok().unwrap_or(1.0).max(0.5);
        Some(((sz.width as f64) / sf, (sz.height as f64) / sf))
      })
      .unwrap_or((1360.0, 880.0));

    if let Some(mgr_wv) = app.get_webview("manager") {
      let _ = mgr_wv.set_bounds(tauri::Rect {
        position: LogicalPosition::new(0.0, 0.0).into(),
        size: LogicalSize::new(win_w, win_h).into(),
      });
    }

    let show_stage =
      st.active_section == "accounts" && !st.modal_open && st.active_account_id.is_some();
    let (left_w, top_inset, stage_w, stage_h) =
      Self::stage_bounds_for_window(app, st.sidebar_collapsed, st.mini_mode);
    let split_active = show_stage
      && !st.mini_mode
      && st.split_secondary_account_id.as_deref().is_some_and(|sid| {
        st.active_account_id.as_deref() != Some(sid)
          && st.store.accounts.iter().any(|a| a.id == sid)
      });

    let (pane_top, pane_h, left_pane_w, right_pane_x, right_pane_w) = if split_active {
      let pt = top_inset + SPLIT_HEADER_HEIGHT;
      let ph = (stage_h - SPLIT_HEADER_HEIGHT).max(160.0);
      let usable_w = (stage_w - SPLIT_DIVIDER_WIDTH).max(240.0);
      let lw = (usable_w * st.split_ratio.clamp(0.28, 0.72)).round();
      let rw = (usable_w - lw).max(120.0);
      (pt, ph, lw, left_w + lw + SPLIT_DIVIDER_WIDTH, rw)
    } else {
      (top_inset, stage_h, stage_w, left_w, stage_w)
    };

    for (acc_id, entry) in st.warm_pool.iter_mut() {
      let is_primary = show_stage && st.active_account_id.as_deref() == Some(acc_id.as_str());
      let is_secondary =
        split_active && st.split_secondary_account_id.as_deref() == Some(acc_id.as_str());
      let should_show = is_primary || is_secondary;
      let Some(wv) = app.get_webview(&entry.webview_label) else {
        continue;
      };
      if should_show {
        let became_fg = !entry.is_foreground;
        let (bx, bw) = if is_secondary {
          (right_pane_x, right_pane_w)
        } else {
          (left_w, left_pane_w)
        };
        let _ = wv.set_bounds(tauri::Rect {
          position: LogicalPosition::new(bx, pane_top).into(),
          size: LogicalSize::new(bw, pane_h).into(),
        });
        let _ = wv.show();
        entry.is_foreground = true;
        let _ = wv.eval("window.__museSetBgSuspended && window.__museSetBgSuspended(false);");
        if became_fg && entry.ready {
          let _ = wv.eval(muse_scripts::FOREGROUND_RESUME_REFLOW_JS);
        }
      } else {
        entry.is_foreground = false;
        let _ = wv.hide();
        let is_group_working = st.busy_members.contains(&format!("muse:{acc_id}"));
        if !is_group_working && st.store.settings.pause_background_connections {
          let _ = wv.eval("window.__museSetBgSuspended && window.__museSetBgSuspended(true);");
        }
      }
    }
  }

  pub async fn recompute_bounds(&self, app: &AppHandle) {
    let mut st = self.inner.lock().await;
    Self::apply_layout_locked(app, &mut st);
  }

  async fn eval_json(wv: &tauri::Webview, js: &str) -> Option<Value> {
    let (tx, rx) = tokio::sync::oneshot::channel::<String>();
    let cell = Arc::new(std::sync::Mutex::new(Some(tx)));
    let inner = Arc::clone(&cell);
    wv.eval_with_callback(js, move |raw| {
      if let Some(sender) = inner.lock().unwrap().take() {
        let _ = sender.send(raw);
      }
    })
    .ok()?;
    let raw = tokio::time::timeout(Duration::from_millis(5000), rx)
      .await
      .ok()?
      .ok()?;
    if let Ok(inner_str) = serde_json::from_str::<String>(&raw) {
      if let Ok(v) = serde_json::from_str::<Value>(&inner_str) {
        return Some(v);
      }
    }
    serde_json::from_str::<Value>(&raw).ok()
  }

  /// Folder tujuan unduhan efektif: pilihan user di Pengaturan bila
  /// terisi dan bisa dibuat, selain itu folder Downloads bawaan.
  fn effective_download_dir(&self) -> PathBuf {
    let chosen = self
      .download_dir_cache
      .lock()
      .map(|g| g.trim().to_string())
      .unwrap_or_default();
    if !chosen.is_empty() {
      let dir = PathBuf::from(&chosen);
      if fs::create_dir_all(&dir).is_ok() {
        return dir;
      }
    }
    let dl_dir = dirs::download_dir().unwrap_or_else(|| std::env::temp_dir());
    let _ = fs::create_dir_all(&dl_dir);
    dl_dir
  }

  fn set_download_dir_cache(&self, dir: &str) {
    if let Ok(mut g) = self.download_dir_cache.lock() {
      *g = dir.to_string();
    }
  }

  /// Nama file aman dari server: buang komponen path (anti traversal),
  /// karakter terlarang Windows, karakter kontrol, titik/spasi di ujung,
  /// dan nama cadangan Windows (CON, PRN, AUX, NUL, COM1-9, LPT1-9).
  fn sanitize_download_filename(suggested: &str) -> String {
    let base = suggested
      .trim()
      .rsplit(['/', '\\'])
      .next()
      .unwrap_or("")
      .trim();
    let clean: String = base
      .chars()
      .map(|c| match c {
        ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
        c if (c as u32) < 0x20 => '_',
        _ => c,
      })
      .collect();
    let trimmed = clean.trim().trim_end_matches(['.', ' ']).trim_start_matches('.');
    if trimmed.is_empty() {
      return format!("muse-file-{}", now_ms());
    }
    let stem_upper = trimmed
      .split('.')
      .next()
      .unwrap_or("")
      .to_ascii_uppercase();
    let reserved = matches!(
      stem_upper.as_str(),
      "CON" | "PRN" | "AUX" | "NUL"
    ) || (stem_upper.len() == 4
      && (stem_upper.starts_with("COM") || stem_upper.starts_with("LPT"))
      && stem_upper[3..].chars().all(|c| c.is_ascii_digit() && c != '0'));
    if reserved {
      format!("_{trimmed}")
    } else {
      trimmed.to_string()
    }
  }

  /// Reservasi nama tujuan unduhan: buat file placeholder kosong dengan
  /// create_new supaya dua unduhan bernama sama yang berjalan bersamaan
  /// tidak memilih tujuan yang sama dan saling menimpa. WebView menulis
  /// isi unduhan ke path tujuan ini (menimpa placeholder kosong).
  fn reserve_downloads_dest(dl_dir: &std::path::Path, suggested: &str) -> PathBuf {
    let safe = Self::sanitize_download_filename(suggested);
    let first = dl_dir.join(&safe);
    let stem = first
      .file_stem()
      .and_then(|s| s.to_str())
      .unwrap_or("muse-file")
      .to_string();
    let ext = first
      .extension()
      .and_then(|s| s.to_str())
      .map(|s| s.to_string());
    for n in 0..999 {
      let candidate = if n == 0 {
        first.clone()
      } else {
        match &ext {
          Some(e) => dl_dir.join(format!("{stem} ({n}).{e}")),
          None => dl_dir.join(format!("{stem} ({n})")),
        }
      };
      match fs::OpenOptions::new().write(true).create_new(true).open(&candidate) {
        Ok(_) => return candidate,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
        // Folder tidak bisa ditulis dsb.: kembalikan kandidat apa adanya,
        // unduhan akan gagal dengan error yang terlihat, bukan diam-diam
        // pindah nama tanpa henti.
        Err(_) => return candidate,
      }
    }
    match &ext {
      Some(e) => dl_dir.join(format!("{stem}-{}.{e}", now_ms())),
      None => dl_dir.join(format!("{stem}-{}", now_ms())),
    }
  }

  fn normalized_proxy_key(acc: &MuseAccountRecord) -> String {
    acc
      .proxy_url
      .as_deref()
      .unwrap_or("")
      .trim()
      .to_lowercase()
  }

  fn effective_warm_limit(st: &InnerState) -> usize {
    if st.store.settings.isolate_same_proxy_keep_alive {
      return 1;
    }
    st.store.settings.same_proxy_warm_limit.clamp(1, MAX_WARM_VIEWS as i32) as usize
  }

  /// Perlindungan evict bersama untuk ketiga jalur pengeluaran webview
  /// dari warm pool (reclaim idle, batas akun seproxy, batas warm pool):
  /// akun aktif, split, foreground, sedang sibuk (giliran grup), sedang
  /// sinkron, atau bot working/needs_auth tidak boleh ditutup paksa.
  fn account_view_protected(st: &InnerState, account_id: &str) -> bool {
    if st.active_account_id.as_deref() == Some(account_id) {
      return true;
    }
    if st.split_secondary_account_id.as_deref() == Some(account_id) {
      return true;
    }
    if st
      .warm_pool
      .get(account_id)
      .map(|e| e.is_foreground)
      .unwrap_or(false)
    {
      return true;
    }
    if st.busy_members.contains(&format!("muse:{account_id}")) {
      return true;
    }
    if st.syncing_account_ids.contains(account_id) {
      return true;
    }
    matches!(
      st.account_bot_states.get(account_id).map(String::as_str),
      Some("working") | Some("needs_auth")
    )
  }

  fn reclaim_idle_background_views_locked(
    app: &AppHandle,
    popups: &PopupRegistry,
    st: &mut InnerState,
    force_all: bool,
  ) -> usize {
    if !force_all && !st.store.settings.pause_background_connections {
      return 0;
    }
    let now = now_ms();
    let threshold_ms: i64 = if force_all { 0 } else { 4 * 60 * 1000 };
    let to_evict: Vec<String> = st
      .warm_pool
      .iter()
      .filter(|(acc_id, entry)| {
        if Self::account_view_protected(st, acc_id) {
          return false;
        }
        force_all || (now - entry.last_used_ms >= threshold_ms)
      })
      .map(|(k, _)| k.clone())
      .collect();
    let count = to_evict.len();
    for id in to_evict {
      Self::close_account_view_locked(app, popups, st, &id);
    }
    count
  }

  fn release_same_proxy_peers_locked(
    app: &AppHandle,
    popups: &PopupRegistry,
    st: &mut InnerState,
    target_id: &str,
    reserving: bool,
  ) {
    let Some(target) = st.store.accounts.iter().find(|a| a.id == target_id).cloned() else {
      return;
    };
    let limit = Self::effective_warm_limit(st);
    let tp = Self::normalized_proxy_key(&target);
    let extra = if reserving && !st.warm_pool.contains_key(target_id) {
      1
    } else {
      0
    };
    loop {
      let same_group: Vec<String> = st
        .warm_pool
        .keys()
        .filter(|id| {
          st.store
            .accounts
            .iter()
            .find(|a| &a.id == *id)
            .map(Self::normalized_proxy_key)
            .unwrap_or_default()
            == tp
        })
        .cloned()
        .collect();
      if same_group.len() + extra <= limit {
        break;
      }
      let victim = same_group
        .into_iter()
        .filter(|id| id != target_id && !Self::account_view_protected(st, id))
        .min_by_key(|id| st.warm_pool.get(id).map(|e| e.last_used_ms).unwrap_or(0));
      let Some(vid) = victim else { break };
      Self::close_account_view_locked(app, popups, st, &vid);
    }
  }

  // Tutup popup akun lebih dulu, lalu webview akun (bila ada), lalu
  // matikan jembatan proxy-nya. Semua jalur yang mengeluarkan akun
  // dari warm_pool wajib lewat sini supaya popup tidak tertinggal
  // memakai profil/jembatan yang sudah dimatikan dan listener
  // loopback tidak bocor.
  fn close_account_view_locked(
    app: &AppHandle,
    popups: &PopupRegistry,
    st: &mut InnerState,
    account_id: &str,
  ) {
    close_account_popups(app, popups, account_id);
    if let Some(rem) = st.warm_pool.remove(account_id) {
      if let Some(wv) = app.get_webview(&rem.webview_label) {
        let _ = wv.hide();
        if let Err(e) = wv.close() {
          download_log(&format!(
            "tutup webview akun {account_id} gagal: {e}"
          ));
        }
      }
    }
    if let Some(bridge) = st.proxy_bridges.remove(account_id) {
      bridge.shutdown();
    }
  }

  /// Hapus folder profil akun dengan percobaan ulang singkat:
  /// webview/popup yang baru ditutup bisa masih mengunci berkas
  /// WebView2 sesaat. Hasil akhir dikembalikan apa adanya supaya
  /// pemanggil melaporkan kegagalan dengan jujur, bukan mengklaim
  /// profil/sesi sudah bersih padahal foldernya masih ada.
  async fn remove_profile_dir(prof_dir: &PathBuf) -> Result<(), String> {
    let mut last_err = String::new();
    for attempt in 0..10 {
      if !prof_dir.exists() {
        return Ok(());
      }
      match fs::remove_dir_all(prof_dir) {
        Ok(()) => return Ok(()),
        Err(e) => {
          last_err = e.to_string();
          if attempt < 9 {
            tokio::time::sleep(Duration::from_millis(200)).await;
          }
        }
      }
    }
    if prof_dir.exists() {
      Err(last_err)
    } else {
      Ok(())
    }
  }

  async fn ensure_account_view(
    self: &Arc<Self>,
    app: &AppHandle,
    account_id: &str,
    foreground: bool,
  ) -> Result<String, String> {
    let (existing_label, acc, profile_dir, sidebar_collapsed, mini_mode) = {
      let mut st = self.inner.lock().await;
      let acc = st
        .store
        .accounts
        .iter()
        .find(|a| a.id == account_id)
        .cloned()
        .ok_or_else(|| "Account not found".to_string())?;
      if let Some(entry) = st.warm_pool.get_mut(account_id) {
        let lbl = entry.webview_label.clone();
        if app.get_webview(&lbl).is_some() {
          entry.last_used_ms = now_ms();
          if foreground {
            Self::apply_layout_locked(app, &mut st);
          }
          return Ok(lbl);
        }
        // Entri warm_pool menunjuk webview yang sudah tidak ada
        // (mis. tertutup di luar jalur close_account_view_locked):
        // jangan kembalikan label mati yang membuat akun stuck
        // kosong; buang entri + jembatannya dan buat ulang di bawah.
        st.warm_pool.remove(account_id);
        if let Some(bridge) = st.proxy_bridges.remove(account_id) {
          bridge.shutdown();
        }
        download_log(&format!(
          "webview akun {account_id} entri warm mati dibuang, dibuat ulang"
        ));
      }
      Self::release_same_proxy_peers_locked(app, &self.popup_registry, &mut st, account_id, true);
      while st.warm_pool.len() >= MAX_WARM_VIEWS {
        let victim = st
          .warm_pool
          .iter()
          .filter(|(k, _)| {
            k.as_str() != account_id && !Self::account_view_protected(&st, k)
          })
          .min_by_key(|(_, e)| e.last_used_ms)
          .map(|(k, _)| k.clone());
        let Some(vid) = victim else { break };
        Self::close_account_view_locked(app, &self.popup_registry, &mut st, &vid);
      }
      let prof = st.user_data_dir.join("profiles").join(&acc.id);
      let _ = fs::create_dir_all(&prof);
      (None::<String>, acc, prof, st.sidebar_collapsed, st.mini_mode)
    };
    let _ = existing_label;

    let main_win = app
      .get_window("main")
      .ok_or_else(|| "Main window not found".to_string())?;
    let (left_w, top_inset, stage_w, stage_h) =
      Self::stage_bounds_for_window(app, sidebar_collapsed, mini_mode);

    let popup_profile_dir = profile_dir.clone();
    let popup_timezone = acc.timezone.clone();
    let popup_mobile_identity = acc.diagnostic_mobile_identity;
    // Proxy berusername/password (socks5/socks5h/http) tidak diteruskan
    // autentikasinya oleh WebView2, jadi akun diarahkan ke jembatan proxy
    // lokal 127.0.0.1 yang meneruskan dengan autentikasi yang benar.
    // Jembatan dimulai sebelum webview dibuat dan webview dibuka di
    // about:blank dulu: handler token jembatan harus terpasang sebelum
    // navigasi pertama menantang 407. Bila jembatan gagal dimulai,
    // pembuatan webview dibatalkan dengan notice yang jelas — akun
    // berproxy tidak boleh jatuh ke IP rumah.
    let mut bridge_handle: Option<BridgeHandle> = None;
    let mut bridge_auth: Option<BridgeAuth> = None;
    let mut effective_proxy: Option<Url> = None;
    if let Some(px) = acc.proxy_url.as_deref().filter(|s| !s.trim().is_empty()) {
      match Url::parse(px) {
        Ok(parsed_px) if needs_bridge(&parsed_px) => match start_bridge(&parsed_px).await {
          Ok(handle) => {
            bridge_auth = Some(BridgeAuth {
              port: handle.port,
              username: handle.username.clone(),
              password: handle.password.clone(),
            });
            effective_proxy =
              Url::parse(&format!("http://127.0.0.1:{}", handle.port)).ok();
            bridge_handle = Some(handle);
          }
          Err(msg) => {
            let mut st = self.inner.lock().await;
            st.notice = Some(msg.clone());
            drop(st);
            self.emit_snapshot(app).await;
            return Err(msg);
          }
        },
        Ok(parsed_px) => {
          effective_proxy = Some(parsed_px);
        }
        Err(_) => {
          let msg = "Invalid proxy address; account view was not opened to avoid a direct connection".to_string();
          let mut st = self.inner.lock().await;
          st.notice = Some(msg.clone());
          drop(st);
          self.emit_snapshot(app).await;
          return Err(msg);
        }
      }
    }
    if bridge_auth.is_some() && effective_proxy.is_none() {
      if let Some(bridge) = bridge_handle.take() {
        bridge.shutdown();
      }
      let msg = "Local proxy bridge failed to start: could not listen on a local port; account view was not opened to avoid a direct connection".to_string();
      let mut st = self.inner.lock().await;
      st.notice = Some(msg.clone());
      drop(st);
      self.emit_snapshot(app).await;
      return Err(msg);
    }

    // Pembuatan webview sesudah ganti konfigurasi bisa gagal sesaat
    // dengan error state WebView2 (mis. HRESULT 0x8007139F "group or
    // resource is not in the correct state") karena webview lama
    // belum selesai ditutup. Coba lagi otomatis beberapa kali dengan
    // jeda singkat dan label unik baru tiap percobaan; jembatan proxy
    // (beserta tokennya) tetap yang sama dan tidak ada fallback ke
    // IP PC/rumah. Jalur klik akun manual memakai retry yang sama
    // karena sama-sama lewat ensure_account_view ini.
    let mut create_attempt = 0u32;
    let (wv, label) = loop {
      create_attempt += 1;
      let view_n = ACCOUNT_VIEW_COUNTER.fetch_add(1, Ordering::SeqCst);
      let label = format!("acc-{}-{view_n}", acc.id);
      let initial_url = if bridge_auth.is_some() {
        Url::parse("about:blank").unwrap()
      } else {
        Url::parse("https://muse.ai/").unwrap()
      };
      let mut builder = tauri::webview::WebviewBuilder::new(
        label.clone(),
        tauri::WebviewUrl::External(initial_url),
      )
      .data_directory(profile_dir.clone())
      .focused(foreground)
      // Identitas browser desktop biasa: UA tanpa Edg/WebView2 dan
      // brands JS selaras, dipasang paling awal sebelum skrip situs.
      .user_agent(if acc.diagnostic_mobile_identity {
        ACCOUNT_USER_AGENT_MOBILE
      } else {
        ACCOUNT_USER_AGENT
      })
      .initialization_script_for_all_frames(if acc.diagnostic_mobile_identity {
        muse_scripts::MOBILE_IDENTITY_INIT_JS
      } else {
        muse_scripts::IDENTITY_INIT_JS
      });
      // Timezone akun sebelum shim Save supaya log kemampuan dan situs
      // membaca timezone akun (mis. Asia/Tokyo), bukan sistem PC.
      // Wajib for_all_frames seperti identitas/shim: skrip main-frame-only
      // terbukti tidak terpasang sebelum shim membaca Intl (log kemampuan
      // PR #37 tetap tz=Asia/Jakarta walau kolom akun Asia/Singapore),
      // sedangkan skrip for_all_frames terbukti jalan berurutan.
      if let Some(tz) = acc.timezone.as_deref().filter(|s| !s.trim().is_empty()) {
        let used = normalize_timezone(Some(tz)).ok().flatten()
          .unwrap_or_else(|| tz.trim().to_string());
        download_log(&format!("timezone akun input={} dipakai={used} akun={}", tz.trim(), acc.id));
        builder = builder
          .initialization_script_for_all_frames(&muse_scripts::timezone_override_js(&used));
      } else {
        download_log(&format!("timezone akun input=kosong akun={}", acc.id));
      }
      // Diagnostik Play/Save: mode polos mematikan injeksi
      // non-esensial (RAF/suspend/NET_HOOK/RUNTIME termasuk hook
      // Turbopack+fetch kuota) untuk akun ini saja, menyisakan
      // identitas+timezone+shim Save. Bila video jalan di mode ini,
      // injeksi kita tersangka; bila tetap gagal, tersangka sisa
      // header jaringan/identitas desktop-vs-mobile. Kuota/identitas
      // akun tidak terbarui selama mode polos menyala.
      download_log(&format!(
        "mode diagnostik akun={} polos={} mobile={}",
        acc.id, acc.diagnostic_bare_webview, acc.diagnostic_mobile_identity
      ));
      if !acc.diagnostic_bare_webview {
        builder = builder
          .initialization_script(muse_scripts::BACKGROUND_RAF_INIT_JS)
          .initialization_script(muse_scripts::BACKGROUND_SUSPEND_INIT_JS)
          .initialization_script(muse_scripts::NET_HOOK_INIT_JS);
      }
      builder = builder
        .initialization_script_for_all_frames(muse_scripts::SAVE_SHIM_INIT_JS);
      if !acc.diagnostic_bare_webview {
        builder = builder.initialization_script(muse_scripts::RUNTIME_INIT_JS);
      }
      if let Some(px) = &effective_proxy {
        builder = builder.proxy_url(px.clone());
      }

      // Argumen browser: izinkan autoplay pratinjau video chat, dengan
      // argumen bawaan wry + --proxy-server ditulis ulang (lihat
      // account_browser_args) supaya proxy/jembatan tidak hilang.
      let browser_args = account_browser_args(effective_proxy.as_ref());
      let mgr_nav = Arc::clone(self);
      let app_nav = app.clone();
      builder = builder
        .additional_browser_args(&browser_args)
        .on_permission_request(|_wv, kind| media_permission_response(kind))
        // Navigasi webview akun dibatasi seperti popup: https, about:blank,
        // blob, data media, dan file media http langsung. Halaman http/
        // file/skema lain ditolak dengan notice supaya halaman akun tidak
        // bisa diarahkan keluar jalur aman/proxy dan user tahu sebabnya.
        .on_navigation(move |u| {
          let allowed = popup_url_allowed(u);
          if allowed {
            log_allowed_navigation(u);
          } else {
            notify_blocked_navigation(&mgr_nav, &app_nav, u);
          }
          allowed
        });

      // Tautan connect konektor/OAuth dan target=_blank lain dari halaman
      // akun dibuka sebagai popup bersesi akun yang sama (lihat
      // open_account_popup); tanpa ini permintaan new-window ditolak diam-diam.
      let app_popup = app.clone();
      let mgr_popup = Arc::clone(self);
      let popup_account_id = acc.id.clone();
      let popup_registry = Arc::clone(&self.popup_registry);
      let popup_bridge_auth = bridge_auth.clone();
      let popup_profile_dir = popup_profile_dir.clone();
      let popup_timezone = popup_timezone.clone();
      let popup_effective_proxy = effective_proxy.clone();
      builder = builder.on_new_window(move |u, f| {
        open_account_popup(
          Arc::clone(&mgr_popup),
          &app_popup,
          popup_account_id.clone(),
          Arc::clone(&popup_registry),
          u,
          f,
          popup_profile_dir.clone(),
          popup_effective_proxy.clone(),
          popup_bridge_auth.clone(),
          popup_timezone.clone(),
          popup_mobile_identity,
        )
      });

      let mgr_dl = Arc::clone(self);
      let app_dl = app.clone();
      builder = builder.on_download(move |_wv, event| {
        mgr_dl.handle_download_event(&app_dl, event)
      });

      let mgr_load = Arc::clone(self);
      let app_load = app.clone();
      let acc_id_load = acc.id.clone();
      builder = builder.on_page_load(move |_wv, payload| {
        // about:blank awal akun berproxy bukan tanda siap: hanya halaman
        // https (muse.ai) yang menandai ready + probe + sinkron plugin.
        if matches!(payload.event(), tauri::webview::PageLoadEvent::Finished)
          && payload.url().scheme() == "https"
        {
          let mgr_c = Arc::clone(&mgr_load);
          let app_c = app_load.clone();
          let aid = acc_id_load.clone();
          tauri::async_runtime::spawn(async move {
            {
              let mut st = mgr_c.inner.lock().await;
              if let Some(e) = st.warm_pool.get_mut(&aid) {
                e.ready = true;
              }
            }
            mgr_c.sync_plugins_to_account(&app_c, &aid).await;
            mgr_c.probe_account_view(&app_c, &aid).await;
          });
        }
      });
      match main_win.add_child(
        builder,
        LogicalPosition::new(left_w, top_inset),
        LogicalSize::new(stage_w, stage_h),
      ) {
        Ok(wv) => break (wv, label),
        Err(e) => {
          let err_text = e.to_string();
          let retryable = err_text.contains("0x8007139F")
            || err_text.contains("not in the correct state")
            || err_text.contains("failed to create webview");
          // Bersihkan sisa percobaan gagal: webview setengah jadi
          // berlabel ini ditutup, entri warm_pool berlabel sama
          // dibuang; jembatan proxy dipertahankan untuk percobaan
          // berikutnya dan hanya dimatikan bila akhirnya menyerah.
          if let Some(stale) = app.get_webview(&label) {
            let _ = stale.close();
          }
          {
            let mut st = self.inner.lock().await;
            let stale_entry = st
              .warm_pool
              .get(&acc.id)
              .map(|entry| entry.webview_label == label)
              .unwrap_or(false);
            if stale_entry {
              st.warm_pool.remove(&acc.id);
            }
          }
          download_log(&format!(
            "pembuatan webview akun {} percobaan {create_attempt} gagal: {err_text}",
            acc.id
          ));
          if retryable && create_attempt < 4 {
            tokio::time::sleep(Duration::from_millis(350 * u64::from(create_attempt))).await;
            continue;
          }
          if let Some(bridge) = bridge_handle.take() {
            bridge.shutdown();
          }
          return Err(format!("Failed to create account view: {e}"));
        }
      }
    };

    if !foreground {
      let _ = wv.hide();
    }

    // Akun berproxy: pasang handler token jembatan dan tunggu
    // konfirmasinya sebelum navigasi ke muse.ai. Gagal pasang =
    // webview ditutup dan jembatan dimatikan dengan notice jelas,
    // bukan dibiarkan menantang 407 tanpa jawaban atau jalan direct.
    if let Some(auth) = bridge_auth.clone() {
      let (tx, rx) = std::sync::mpsc::channel::<bool>();
      let queued = wv.with_webview(move |platform| {
        let _ = tx.send(install_bridge_auth_handler(platform, &auth));
      });
      let installed = if queued.is_ok() {
        tokio::task::spawn_blocking(move || {
          rx.recv_timeout(Duration::from_secs(5)).unwrap_or(false)
        })
        .await
        .unwrap_or(false)
      } else {
        false
      };
      let navigated = installed
        && wv
          .navigate(Url::parse("https://muse.ai/").unwrap())
          .is_ok();
      if !navigated {
        let _ = wv.close();
        if let Some(bridge) = bridge_handle.take() {
          bridge.shutdown();
        }
        let msg = "Local proxy bridge failed to start: could not listen on a local port; account view was not opened to avoid a direct connection".to_string();
        let mut st = self.inner.lock().await;
        st.notice = Some(msg.clone());
        drop(st);
        self.emit_snapshot(app).await;
        return Err(msg);
      }
    }

    {
      let mut st = self.inner.lock().await;
      if let Some(existing) = st.warm_pool.get(&acc.id) {
        // ensure_account_view lain menang balapan: tutup webview dan
        // jembatan yang baru dibuat ini, pakai yang sudah ada.
        let lbl = existing.webview_label.clone();
        drop(st);
        if let Some(bridge) = bridge_handle.take() {
          bridge.shutdown();
        }
        let _ = wv.close();
        return Ok(lbl);
      }
      if let Some(handle) = bridge_handle.take() {
        if let Some(old) = st.proxy_bridges.insert(acc.id.clone(), handle) {
          old.shutdown();
        }
      }
      st.warm_pool.insert(
        acc.id.clone(),
        WarmEntry {
          account_id: acc.id.clone(),
          webview_label: label.clone(),
          ready: false,
          is_foreground: foreground,
          last_used_ms: now_ms(),
        },
      );
      Self::apply_layout_locked(app, &mut st);
    }
    self.emit_snapshot(app).await;
    Ok(label)
  }

  fn handle_download_event(
    self: &Arc<Self>,
    app: &AppHandle,
    event: tauri::webview::DownloadEvent<'_>,
  ) -> bool {
    match event {
      tauri::webview::DownloadEvent::Requested { url, destination } => {
        let suggested = destination
          .file_name()
          .and_then(|n| n.to_str())
          .map(|s| s.to_string())
          .or_else(|| {
            url
              .path_segments()
              .and_then(|s| s.last())
              .filter(|s| !s.is_empty())
              .map(|s| s.to_string())
          })
          .unwrap_or_else(|| format!("muse-file-{}", now_ms()));
        download_log(&format!(
          "on_download diminta {} nama={suggested}",
          url_scheme_host(&url)
        ));
        let dl_dir = self.effective_download_dir();
        let dest = Self::reserve_downloads_dest(&dl_dir, &suggested);
        *destination = dest.clone();
        let dl_id = uuid::Uuid::new_v4().to_string();
        let url_key = url.as_str().to_string();
        let fname = dest
          .file_name()
          .and_then(|n| n.to_str())
          .unwrap_or("file")
          .to_string();
        let path_str = dest.to_string_lossy().to_string();
        let dir_str = dl_dir.to_string_lossy().to_string();
        let fname_notice = fname.clone();

        let mgr = Arc::clone(self);
        let app_c = app.clone();
        tauri::async_runtime::spawn(async move {
          {
            let mut st = mgr.inner.lock().await;
            st.pending_dl_by_url
              .entry(url_key)
              .or_default()
              .push_back((dl_id.clone(), dest.clone()));
            st.downloads.insert(
              0,
              DownloadItemRecord {
                id: dl_id.clone(),
                filename: fname,
                path: path_str,
                received_bytes: 0,
                total_bytes: 0,
                status: "downloading".into(),
                error: None,
                updated_at_ms: now_ms(),
              },
            );
            if st.downloads.len() > 12 {
              st.downloads.truncate(12);
            }
            st.notice = Some(format!("正在下载 {fname_notice} 到 {dir_str}"));
          }
          mgr.emit_snapshot(&app_c).await;
          // Poll on-disk file growth every 180ms while downloading so Telegram-style pill updates live!
          // Beri batas waktu pemantauan (4 jam) supaya polling tidak abadi
          // bila event Finished tidak pernah datang.
          let poll_started_ms = now_ms();
          loop {
            tokio::time::sleep(Duration::from_millis(180)).await;
            let mut changed = false;
            let still_active = {
              let mut st = mgr.inner.lock().await;
              if let Some(item) = st.downloads.iter_mut().find(|d| d.id == dl_id) {
                if item.status != "downloading" {
                  false
                } else if now_ms() - poll_started_ms > 4 * 60 * 60 * 1000 {
                  item.status = "error".into();
                  item.error = Some("Unduhan melewati batas waktu pemantauan (4 jam)".into());
                  item.updated_at_ms = now_ms();
                  changed = true;
                  false
                } else {
                  if let Ok(meta) = fs::metadata(&item.path) {
                    let sz = meta.len() as i64;
                    if sz != item.received_bytes {
                      item.received_bytes = sz;
                      item.updated_at_ms = now_ms();
                      changed = true;
                    }
                  }
                  true
                }
              } else {
                false
              }
            };
            if changed {
              mgr.emit_snapshot(&app_c).await;
            }
            if !still_active {
              break;
            }
          }
        });
        true
      }
      tauri::webview::DownloadEvent::Finished { url, path, success } => {
        download_log(&format!(
          "on_download selesai {} sukses={success} berkas={}",
          url_scheme_host(&url),
          path
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("-")
        ));
        let url_key = url.as_str().to_string();
        let mgr = Arc::clone(self);
        let app_c = app.clone();
        tauri::async_runtime::spawn(async move {
          {
            let mut st = mgr.inner.lock().await;
            let popped = st
              .pending_dl_by_url
              .get_mut(&url_key)
              .and_then(VecDeque::pop_front);
            if let Some((dl_id, planned)) = popped {
              let final_path = path.unwrap_or(planned);
              let done_name = final_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("file")
                .to_string();
              let done_dir = final_path
                .parent()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();
              let final_size = fs::metadata(&final_path).map(|m| m.len() as i64).unwrap_or(0);
              let was_canceled = st
                .downloads
                .iter()
                .find(|d| d.id == dl_id)
                .map(|d| d.status == "canceled")
                .unwrap_or(false);
              if !was_canceled {
                st.notice = Some(if success {
                  format!("下载完成：{done_name}（{done_dir}）")
                } else {
                  format!("下载失败：{done_name}（网络或代理中断，请重试）")
                });
              }
              if let Some(item) = st.downloads.iter_mut().find(|d| d.id == dl_id) {
                if was_canceled {
                  // Dibatalkan user: status tidak ditimpa done/error dan
                  // notice selesai/gagal tidak ditampilkan.
                } else {
                  item.path = final_path.to_string_lossy().to_string();
                  if success {
                    item.status = "done".into();
                    item.received_bytes = final_size.max(item.received_bytes);
                    item.total_bytes = final_size.max(item.total_bytes);
                    item.error = None;
                  } else {
                    item.status = "error".into();
                    item.error = Some("下载未完成（网络或代理中断，请重试）".into());
                  }
                  item.updated_at_ms = now_ms();
                }
              }
            }
          }
          mgr.emit_snapshot(&app_c).await;
        });
        true
      }
      _ => true,
    }
  }

  async fn sync_plugins_to_account(&self, app: &AppHandle, account_id: &str) {
    let (label, js) = {
      let st = self.inner.lock().await;
      let Some(entry) = st.warm_pool.get(account_id) else {
        return;
      };
      let auto_pl = st.store.plugins.iter().find(|p| p.id == "builtin-auto-approve");
      let auto_enabled =
        st.store.settings.auto_approve || auto_pl.map(|p| p.enabled).unwrap_or(false);
      let prefer_single_allow = auto_pl
        .and_then(|p| p.config.get("preferSingleAllow"))
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
      let cooldown_ms = auto_pl
        .and_then(|p| p.config.get("cooldownMs"))
        .and_then(|v| v.as_i64())
        .unwrap_or(4000);
      let extra_danger = auto_pl
        .and_then(|p| p.config.get("extraDangerKeywords"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
      let slash_enabled = st
        .store
        .plugins
        .iter()
        .find(|p| p.id == "builtin-quick-skill-palette")
        .map(|p| p.enabled)
        .unwrap_or(true);
      let mut slash_items: Vec<PluginSlashCommand> = Vec::new();
      if slash_enabled {
        for sk in &st.store.skills {
          if sk.enabled && sk.scope != "group_chat" {
            slash_items.push(PluginSlashCommand {
              command: sk.slug.clone(),
              title: sk.name.clone(),
              description: sk.description.clone(),
              template: sk.content.clone(),
            });
          }
        }
        for pl in &st.store.plugins {
          if pl.enabled {
            if let Some(cmds) = &pl.slash_commands {
              slash_items.extend(cmds.clone());
            }
          }
        }
      }
      let css_blocks: String = st
        .store
        .plugins
        .iter()
        .filter(|p| p.enabled)
        .filter_map(|p| p.custom_css.as_deref())
        .filter(|c| !c.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n");
      let js = format!(
        "(() => {{ window.__museAutoApprove = {}; window.__museAutoApprovePreferAlways = {}; window.__museAutoApproveCooldownMs = {}; window.__museAutoApproveExtraDanger = {}; window.__museSlashEnabled = {}; window.__museSlashItems = {}; let st = document.getElementById('__muse_plugin_css__'); if (!st) {{ st = document.createElement('style'); st.id = '__muse_plugin_css__'; (document.head || document.documentElement).appendChild(st); }} st.textContent = {}; }})();",
        if auto_enabled { "true" } else { "false" },
        if prefer_single_allow { "false" } else { "true" },
        cooldown_ms,
        serde_json::to_string(extra_danger).unwrap_or_else(|_| "\"\"".into()),
        if slash_enabled { "true" } else { "false" },
        serde_json::to_string(&slash_items).unwrap_or_else(|_| "[]".into()),
        serde_json::to_string(&css_blocks).unwrap_or_else(|_| "\"\"".into()),
      );
      (entry.webview_label.clone(), js)
    };
    if let Some(wv) = app.get_webview(&label) {
      let _ = wv.eval(&js);
    }
  }

  async fn sync_plugins_to_all(&self, app: &AppHandle) {
    let ids: Vec<String> = self.inner.lock().await.warm_pool.keys().cloned().collect();
    for id in ids {
      self.sync_plugins_to_account(app, &id).await;
    }
  }

  /// Sedot log diagnosis Save dari frame atas webview/popup ke berkas
  /// %TEMP%\muse-switcher-download.log. Baris berawalan NOTICE: dari
  /// shim diteruskan jadi notice aplikasi, karena notice di halaman
  /// bisa tertutup penampil video layar penuh.
  async fn drain_save_log(&self, app: &AppHandle, label: &str) {
    let Some(wv) = app.get_webview(label) else {
      return;
    };
    let Some(val) = Self::eval_json(
      &wv,
      "window.__museSaveLogDrain ? window.__museSaveLogDrain() : '[]'",
    )
    .await
    else {
      return;
    };
    let Some(lines) = val.as_array() else {
      return;
    };
    let mut notice: Option<String> = None;
    for line in lines.iter().filter_map(|v| v.as_str()) {
      download_log(&format!("[{label}] {line}"));
      if let Some(idx) = line.find("NOTICE: ") {
        notice = Some(line[idx + "NOTICE: ".len()..].to_string());
      }
    }
    if let Some(msg) = notice {
      let mut st = self.inner.lock().await;
      st.notice = Some(msg);
      drop(st);
      self.emit_snapshot(app).await;
    }
  }

  pub async fn probe_account_view(&self, app: &AppHandle, account_id: &str) {
    let label = {
      let st = self.inner.lock().await;
      match st.warm_pool.get(account_id) {
        Some(e) => e.webview_label.clone(),
        None => return,
      }
    };
    let Some(wv) = app.get_webview(&label) else {
      return;
    };
    let Some(obj) = Self::eval_json(&wv, muse_scripts::IDENTITY_PROBE_JS).await else {
      return;
    };

    let mut changed = false;
    {
      let mut st = self.inner.lock().await;
      let Some(idx) = st.store.accounts.iter().position(|a| a.id == account_id) else {
        return;
      };
      if let Some(typed) = obj.get("typed").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
        st.typed_email_hints.insert(account_id.into(), typed.into());
      }
      if let Some(pe) = obj.get("pageError").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
        if st.account_errors.get(account_id).map(String::as_str) != Some(pe) {
          st.account_errors.insert(account_id.into(), pe.into());
          changed = true;
        }
      } else if st.account_errors.remove(account_id).is_some() {
        changed = true;
      }

      let bot_status = obj
        .get("botStatus")
        .and_then(|v| v.as_str())
        .unwrap_or("idle");
      if st.account_bot_states.get(account_id).map(String::as_str) != Some(bot_status) {
        st.account_bot_states.insert(account_id.into(), bot_status.into());
        changed = true;
      }

      if obj.get("loggedOut").and_then(|v| v.as_bool()) == Some(true) {
        if st.store.accounts[idx].auth_state != "logged_out" {
          st.store.accounts[idx].auth_state = "logged_out".into();
          changed = true;
        }
      } else if obj.get("auth").and_then(|v| v.as_bool()) == Some(true) {
        if st.store.accounts[idx].auth_state != "authenticated" {
          st.store.accounts[idx].auth_state = "authenticated".into();
          changed = true;
        }
      }

      let email_auth = obj.get("emailAuthoritative").and_then(|v| v.as_bool()) == Some(true);
      let typed = if obj.get("auth").and_then(|v| v.as_bool()) == Some(true) {
        st.typed_email_hints.get(account_id).cloned()
      } else {
        None
      };
      let detected_email = obj
        .get("email")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(String::from)
        .or_else(|| typed.clone());
      if let Some(email) = detected_email {
        let is_authoritative = email_auth || (typed.as_deref() == Some(email.as_str()));
        let can_update = st.store.accounts[idx].email.is_none()
          || (is_authoritative && !st.store.accounts[idx].email_locked);
        if can_update && st.store.accounts[idx].email.as_deref() != Some(email.as_str()) {
          st.store.accounts[idx].email = Some(email.clone());
          if st.store.accounts[idx].auto_alias
            || st.store.accounts[idx].alias.starts_with("待登录账号")
            || st.store.accounts[idx].alias.starts_with("Muse 账号")
            || st.store.accounts[idx].alias.starts_with("Akun Belum Login")
            || st.store.accounts[idx].alias.starts_with("Akun Muse")
          {
            st.store.accounts[idx].alias = email;
            st.store.accounts[idx].auto_alias = true;
          }
          changed = true;
        }
      }

      if let Some(dn) = obj.get("displayName").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
        if st.store.accounts[idx].display_name.as_deref() != Some(dn) {
          st.store.accounts[idx].display_name = Some(dn.into());
          changed = true;
        }
      }
      if let Some(av) = obj.get("avatar").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
        if st.store.accounts[idx].avatar_url.as_deref() != Some(av) {
          st.store.accounts[idx].avatar_url = Some(av.into());
          changed = true;
        }
      }
      if let Some(qd_val) = obj.get("quotaDetail").filter(|v| !v.is_null()) {
        if let Ok(qd) = serde_json::from_value::<QuotaDetail>(qd_val.clone()) {
          if st.store.accounts[idx].quota_detail.as_ref() != Some(&qd) {
            st.store.accounts[idx].quota_text = obj
              .get("quotaText")
              .and_then(|v| v.as_str())
              .map(String::from)
              .or_else(|| Some(qd.plan_value.clone()));
            st.store.accounts[idx].quota_percent =
              obj.get("quotaPct").and_then(|v| v.as_i64()).map(|n| n as i32);
            st.store.accounts[idx].quota_detail = Some(qd);
            st.store.accounts[idx].last_synced_at_ms = Some(now_ms());
            changed = true;
          }
        }
      }
    }
    if changed {
      self.persist_and_emit(app).await;
    }
  }

  pub async fn probe_background_bot_status(&self, app: &AppHandle, account_id: &str) {
    let label = {
      let st = self.inner.lock().await;
      match st.warm_pool.get(account_id) {
        Some(e) if e.ready => e.webview_label.clone(),
        _ => return,
      }
    };
    let Some(wv) = app.get_webview(&label) else {
      return;
    };
    let Some(val) = Self::eval_json(&wv, muse_scripts::LIGHT_BOT_STATUS_PROBE_JS).await else {
      return;
    };
    let Some(status) = val.as_str() else { return };
    let changed = {
      let mut st = self.inner.lock().await;
      if st.account_bot_states.get(account_id).map(String::as_str) != Some(status) {
        st.account_bot_states.insert(account_id.into(), status.into());
        true
      } else {
        false
      }
    };
    if changed {
      self.emit_snapshot(app).await;
    }
  }

  pub async fn run_startup_tasks(self: &Arc<Self>, app: &AppHandle) {
    // Produksi "running" dari sesi sebelumnya tidak punya loop aktif
    // sesudah restart: turunkan jadi paused supaya tidak jadi hantu
    // (status berjalan tetapi tidak ada yang mengerjakan antrean).
    {
      let mut changed = false;
      {
        let mut st = self.inner.lock().await;
        let active_loops = st.production_loops.clone();
        for g in st.store.group_chats.iter_mut() {
          if g.production_state.status == "running" && !active_loops.contains(&g.id) {
            g.production_state.status = "paused".into();
            g.production_state.current_worker = None;
            g.production_state.current_item_id = None;
            g.production_state.summary =
              "Produksi terputus restart. Tekan Lanjutkan untuk meneruskan antrean (pekerja akan mengecek folder/STATUS dulu), atau Mulai untuk run baru."
                .into();
            g.production_state.updated_at_ms = now_ms();
            changed = true;
          }
        }
      }
      if changed {
        self.persist_and_emit(app).await;
      }
    }
    let (active, relay_cfg) = {
      let st = self.inner.lock().await;
      (st.active_account_id.clone(), st.store.settings.relay.clone())
    };
    if let Some(aid) = active {
      let _ = self.ensure_account_view(app, &aid, true).await;
    }
    if relay_cfg.enabled {
      crate::relay::apply_relay_config(Arc::clone(self), app.clone(), relay_cfg);
    }

    // 5s live probe loop (foreground + lightweight background needs_auth check)
    let mgr_probe = Arc::clone(self);
    let app_probe = app.clone();
    tauri::async_runtime::spawn(async move {
      loop {
        tokio::time::sleep(Duration::from_secs(5)).await;
        let (fg, bg_ids) = {
          let st = mgr_probe.inner.lock().await;
          let fg = st.active_account_id.clone();
          let bgs: Vec<String> = st
            .warm_pool
            .iter()
            .filter(|(k, e)| Some((*k).clone()) != fg && e.ready)
            .map(|(k, _)| k.clone())
            .collect();
          (fg, bgs)
        };
        if let Some(id) = fg.clone() {
          mgr_probe.probe_account_view(&app_probe, &id).await;
          let fg_label = {
            let st = mgr_probe.inner.lock().await;
            st.warm_pool.get(&id).map(|e| e.webview_label.clone())
          };
          if let Some(label) = fg_label {
            mgr_probe.drain_save_log(&app_probe, &label).await;
          }
        }
        let popup_labels: Vec<String> = mgr_probe
          .popup_registry
          .lock()
          .map(|reg| reg.values().flatten().cloned().collect())
          .unwrap_or_default();
        for label in popup_labels {
          mgr_probe.drain_save_log(&app_probe, &label).await;
        }
        for bg in bg_ids {
          mgr_probe.probe_background_bot_status(&app_probe, &bg).await;
        }
        let freed = {
          let mut st = mgr_probe.inner.lock().await;
          Self::reclaim_idle_background_views_locked(&app_probe, &mgr_probe.popup_registry, &mut st, false)
        };
        if freed > 0 {
          let _ = mgr_probe.emit_snapshot(&app_probe).await;
        }
      }
    });

    // Penjadwal Mode Produksi Otomatis (cek tiap 30 detik; hanya grup
    // yang diaktifkan + dijadwalkan user yang bisa jalan).
    let mgr_prod = Arc::clone(self);
    let app_prod = app.clone();
    tauri::async_runtime::spawn(async move {
      loop {
        mgr_prod.production_schedule_tick(&app_prod).await;
        tokio::time::sleep(Duration::from_secs(30)).await;
      }
    });
  }

  pub async fn perform_update_check(&self, app: &AppHandle, _silent: bool) -> ManagerSnapshot {
    // Update checks against the upstream GitHub repo are disabled in this
    // private build: report the current version without any network call.
    {
      let mut st = self.inner.lock().await;
      let ver = st.update_state.current_version.clone();
      st.update_state = crate::models::UpdateState::initial(&ver);
      st.update_state.status = "up_to_date".into();
      st.update_state.message = Some(format!("当前版本 v{ver}（自动检查更新已停用）"));
    }
    self.emit_snapshot(app).await
  }

  pub async fn dispatch(
    self: &Arc<Self>,
    app: &AppHandle,
    method: &str,
    args: Vec<Value>,
  ) -> Result<Value, String> {
    let arg0 = args.first().cloned().unwrap_or(Value::Null);
    let arg1 = args.get(1).cloned().unwrap_or(Value::Null);
    let arg2 = args.get(2).cloned().unwrap_or(Value::Null);

    match method {
      "getSnapshot" => {
        let st = self.inner.lock().await;
        Ok(serde_json::to_value(Self::make_snapshot_locked(&st)).unwrap_or(Value::Null))
      }

      "setSection" => {
        let sec = arg0.as_str().unwrap_or("accounts").to_string();
        let active_to_open = {
          let mut st = self.inner.lock().await;
          st.active_section = sec.clone();
          if sec == "accounts" {
            st.active_account_id.clone()
          } else {
            None
          }
        };
        if let Some(aid) = active_to_open {
          let _ = self.ensure_account_view(app, &aid, true).await;
        }
        {
          let mut st = self.inner.lock().await;
          Self::apply_layout_locked(app, &mut st);
        }
        Ok(serde_json::to_value(self.emit_snapshot(app).await).unwrap())
      }

      "setModalOpen" => {
        let open = arg0.as_bool().unwrap_or(false);
        {
          let mut st = self.inner.lock().await;
          st.modal_open = open;
          Self::apply_layout_locked(app, &mut st);
        }
        Ok(Value::Bool(true))
      }

      "setSidebarCollapsed" => {
        let collapsed = arg0.as_bool().unwrap_or(false);
        {
          let mut st = self.inner.lock().await;
          st.sidebar_collapsed = collapsed;
          Self::apply_layout_locked(app, &mut st);
        }
        Ok(Value::Bool(true))
      }

      "startWindowDrag" => {
        if let Some(win) = app.get_window("main") {
          let _ = win.start_dragging();
        }
        Ok(Value::Bool(true))
      }

      "toggleWindowZoom" => {
        if let Some(win) = app.get_window("main") {
          if win.is_maximized().unwrap_or(false) {
            let _ = win.unmaximize();
          } else {
            let _ = win.maximize();
          }
        }
        Ok(Value::Bool(true))
      }

      "setMiniMode" => {
        let next = arg0.as_bool().unwrap_or(false);
        let mut st = self.inner.lock().await;
        if next != st.mini_mode {
          st.mini_mode = next;
          if let Some(win) = app.get_window("main") {
            if next {
              if let (Ok(sz), Ok(sf)) = (win.inner_size(), win.scale_factor()) {
                let sf = sf.max(0.5);
                st.pre_mini_size = Some(((sz.width as f64) / sf, (sz.height as f64) / sf));
              }
              let _ = win.unmaximize();
              let _ = win.set_min_size(Some(tauri::Size::Logical(LogicalSize::new(360.0, 500.0))));
              let _ = win.set_size(tauri::Size::Logical(LogicalSize::new(420.0, 680.0)));
              let _ = win.set_always_on_top(true);
            } else {
              let _ = win.set_always_on_top(false);
              let _ = win.set_min_size(Some(tauri::Size::Logical(LogicalSize::new(980.0, 640.0))));
              let (rw, rh) = st.pre_mini_size.unwrap_or((1360.0, 880.0));
              let _ = win.set_size(tauri::Size::Logical(LogicalSize::new(rw, rh)));
            }
          }
          Self::apply_layout_locked(app, &mut st);
        }
        Ok(json!({ "mini": st.mini_mode }))
      }

      "setSplitView" => {
        let raw_id = arg0.as_str().unwrap_or("").trim().to_string();
        let raw_ratio = arg1.as_f64().unwrap_or(-1.0);
        let ensure_id: Option<String> = {
          let mut st = self.inner.lock().await;
          if raw_ratio > 0.0 {
            st.split_ratio = raw_ratio.clamp(0.28, 0.72);
          }
          if raw_id.is_empty() {
            st.split_secondary_account_id = None;
            None
          } else if st.store.accounts.iter().any(|a| a.id == raw_id)
            && st.active_account_id.as_deref() != Some(raw_id.as_str())
          {
            st.split_secondary_account_id = Some(raw_id.clone());
            Some(raw_id)
          } else {
            None
          }
        };
        if let Some(sec_id) = ensure_id {
          let _ = self.ensure_account_view(app, &sec_id, true).await;
        }
        let mut st = self.inner.lock().await;
        Self::apply_layout_locked(app, &mut st);
        Ok(json!({
          "secondaryAccountId": st.split_secondary_account_id,
          "ratio": st.split_ratio
        }))
      }

      "setActiveMuseZoom" => {
        let delta = arg0.as_f64().unwrap_or(0.0);
        let (acc_id, next_zoom) = {
          let mut st = self.inner.lock().await;
          let Some(id) = st.active_account_id.clone() else {
            return Ok(json!({ "zoomPercent": 100 }));
          };
          let cur = st.active_zoom.get(&id).copied().unwrap_or(1.0);
          let next = if delta == 0.0 { 1.0 } else { (cur + delta).clamp(0.6, 1.8) };
          st.active_zoom.insert(id.clone(), next);
          (id, next)
        };
        if let Some(wv) = self.active_muse_webview(app).await {
          let _ = wv.eval(&format!("document.documentElement.style.zoom = '{next_zoom:.2}';"));
        }
        let _ = acc_id;
        Ok(json!({ "zoomPercent": (next_zoom * 100.0).round() as i64 }))
      }

      "freeBackgroundMemory" => {
        let (freed, warm_count) = {
          let mut st = self.inner.lock().await;
          let f = Self::reclaim_idle_background_views_locked(app, &self.popup_registry, &mut st, true);
          (f, st.warm_pool.len())
        };
        if freed > 0 {
          let _ = self.emit_snapshot(app).await;
        }
        Ok(json!({ "freed": freed, "warmCount": warm_count }))
      }

      "scanScheduledTasks" => {
        let targets: Vec<(String, String, String)> = {
          let st = self.inner.lock().await;
          st.store
            .accounts
            .iter()
            .filter_map(|acc| {
              let entry = st.warm_pool.get(&acc.id)?;
              if !entry.ready {
                return None;
              }
              Some((acc.id.clone(), acc.alias.clone(), entry.webview_label.clone()))
            })
            .collect()
        };
        let mut results: Vec<Value> = Vec::new();
        for (acc_id, alias, label) in targets {
          let Some(wv) = app.get_webview(&label) else { continue };
          let val = Self::eval_json(&wv, muse_scripts::SCAN_SCHEDULED_TASKS_JS)
            .await
            .unwrap_or(Value::Null);
          let Some(arr) = val.get("tasks").and_then(|v| v.as_array()) else { continue };
          for (idx, item) in arr.iter().enumerate() {
            results.push(json!({
              "id": format!("{acc_id}_{idx}"),
              "accountId": acc_id,
              "accountAlias": alias,
              "title": item.get("title").and_then(|v| v.as_str()).unwrap_or(""),
              "schedule": item.get("schedule").and_then(|v| v.as_str()).unwrap_or(""),
              "status": item.get("status").and_then(|v| v.as_str()).unwrap_or(""),
            }));
          }
        }
        Ok(Value::Array(results))
      }

      "createAccount" => {
        let raw_alias = arg0.get("alias").and_then(|v| v.as_str()).unwrap_or("").trim();
        let note = arg0.get("note").and_then(|v| v.as_str()).unwrap_or("").chars().take(120).collect::<String>();
        let proxy_url = normalize_account_proxy(arg0.get("proxyUrl").and_then(|v| v.as_str()))?;
        let timezone_raw = arg0.get("timezone").and_then(|v| v.as_str());
        let timezone = normalize_timezone(timezone_raw)?;
        let tags: Vec<String> = arg0
          .get("tags")
          .and_then(|v| v.as_array())
          .map(|arr| arr.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).filter(|s| !s.is_empty()).collect())
          .unwrap_or_default();
        let pinned = arg0.get("pinned").and_then(|v| v.as_bool()).unwrap_or(false);
        let diagnostic_bare_webview = arg0.get("diagnosticBareWebview").and_then(|v| v.as_bool()).unwrap_or(false);
        let diagnostic_mobile_identity = arg0.get("diagnosticMobileIdentity").and_then(|v| v.as_bool()).unwrap_or(false);
        let ck_raw = arg0.get("cookieText").and_then(|v| v.as_str()).unwrap_or("").trim();
        let cookies = if ck_raw.is_empty() { vec![] } else { parse_cookie_input(ck_raw)? };
        let email_hint = if cookies.is_empty() { None } else { extract_email_hint_from_cookies(&cookies) };
        let (exp_ms, sess_only) = summarize_cookie_expiry(&cookies);

        let id = uuid::Uuid::new_v4().to_string();
        let new_id = {
          let mut st = self.inner.lock().await;
          let count = st.store.accounts.len() + 1;
          let alias = if !raw_alias.is_empty() {
            raw_alias.chars().take(48).collect()
          } else if let Some(em) = &email_hint {
            em.clone()
          } else if cookies.is_empty() {
            format!("Akun Belum Login {count}")
          } else {
            format!("Akun Muse {count}")
          };
          st.store.accounts.push(MuseAccountRecord {
            id: id.clone(),
            alias,
            email: email_hint,
            display_name: None,
            note,
            created_at_ms: now_ms(),
            auto_alias: raw_alias.is_empty(),
            proxy_url,
            timezone,
            avatar_url: None,
            quota_text: None,
            quota_percent: None,
            quota_detail: None,
            auth_state: if cookies.is_empty() { "unknown".into() } else { "authenticated".into() },
            cookie_expires_at_ms: exp_ms,
            cookie_session_only: sess_only,
            last_synced_at_ms: None,
            pinned,
            tags,
            email_locked: false,
            diagnostic_bare_webview,
            diagnostic_mobile_identity,
          });
          st.active_account_id = Some(id.clone());
          st.store.last_active_account_id = Some(id.clone());
          st.active_section = "accounts".into();
          st.notice = Some("已创建独立隔离 Muse 账号容器".into());
          id
        };
        let _ = self.ensure_account_view(app, &new_id, true).await;
        if !cookies.is_empty() {
          self.inject_cookies_via_js(app, &new_id, &cookies).await;
        }
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "selectAccount" => {
        let id = arg0.as_str().ok_or("缺少账号 ID")?.to_string();
        {
          let mut st = self.inner.lock().await;
          if !st.store.accounts.iter().any(|a| a.id == id) {
            return Err("账号不存在".into());
          }
          let prev_active = st.active_account_id.clone();
          if st.split_secondary_account_id.as_deref() == Some(id.as_str()) {
            st.split_secondary_account_id = prev_active.filter(|p| p != &id);
          }
          st.active_account_id = Some(id.clone());
          st.store.last_active_account_id = Some(id.clone());
          st.active_section = "accounts".into();
        }
        if let Err(e) = self.ensure_account_view(app, &id, true).await {
          let mut st = self.inner.lock().await;
          st.notice = Some(format!(
            "Failed to open account: {e}. Click the account again to retry; if it keeps failing, quit fully from the system tray and reopen the app."
          ));
        }
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "updateAccount" => {
        let id = arg0.get("accountId").and_then(|v| v.as_str()).ok_or("缺少 accountId")?.to_string();
        let mut needs_recreate = false;
        let mut imported_cookies: Vec<CookieSpec> = vec![];
        {
          let mut st = self.inner.lock().await;
          let idx = st.store.accounts.iter().position(|a| a.id == id).ok_or("账号不存在")?;
          if let Some(a) = arg0.get("alias").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
            let next: String = a.chars().take(48).collect();
            if next != st.store.accounts[idx].alias && !next.starts_with("待登录账号") && !next.starts_with("Akun Belum Login") {
              st.store.accounts[idx].alias = next;
              st.store.accounts[idx].auto_alias = false;
            }
          }
          if let Some(n) = arg0.get("note").and_then(|v| v.as_str()) {
            st.store.accounts[idx].note = n.chars().take(120).collect();
          }
          if arg0.get("email").is_some() {
            let raw_em = arg0.get("email").and_then(|v| v.as_str()).unwrap_or("").trim().to_lowercase();
            if raw_em.is_empty() {
              st.store.accounts[idx].email = None;
              st.store.accounts[idx].email_locked = false;
            } else if st.store.accounts[idx].email.as_deref() != Some(raw_em.as_str()) {
              st.store.accounts[idx].email = Some(raw_em.chars().take(120).collect());
              st.store.accounts[idx].email_locked = true;
            }
          }
          if let Some(tags_arr) = arg0.get("tags").and_then(|v| v.as_array()) {
            st.store.accounts[idx].tags = tags_arr
              .iter()
              .filter_map(|x| x.as_str().map(|s| s.trim().to_string()))
              .filter(|s| !s.is_empty())
              .collect();
          }
          if let Some(pin) = arg0.get("pinned").and_then(|v| v.as_bool()) {
            st.store.accounts[idx].pinned = pin;
          }
          if let Some(bare) = arg0.get("diagnosticBareWebview").and_then(|v| v.as_bool()) {
            if st.store.accounts[idx].diagnostic_bare_webview != bare {
              st.store.accounts[idx].diagnostic_bare_webview = bare;
              needs_recreate = true;
            }
          }
          if let Some(mobile) = arg0.get("diagnosticMobileIdentity").and_then(|v| v.as_bool()) {
            if st.store.accounts[idx].diagnostic_mobile_identity != mobile {
              st.store.accounts[idx].diagnostic_mobile_identity = mobile;
              needs_recreate = true;
            }
          }
          if arg0.get("proxyUrl").is_some() {
            let np = normalize_account_proxy(arg0.get("proxyUrl").and_then(|v| v.as_str()))?;
            if st.store.accounts[idx].proxy_url != np {
              st.store.accounts[idx].proxy_url = np;
              needs_recreate = true;
            }
          }
          if arg0.get("timezone").is_some() {
            let ntz = normalize_timezone(
              arg0.get("timezone").and_then(|v| v.as_str()),
            )?;
            if st.store.accounts[idx].timezone != ntz {
              st.store.accounts[idx].timezone = ntz;
              needs_recreate = true;
            }
          }
          if let Some(ck) = arg0.get("cookieText").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
            let parsed = parse_cookie_input(ck)?;
            let (exp, sess) = summarize_cookie_expiry(&parsed);
            st.store.accounts[idx].cookie_expires_at_ms = exp;
            st.store.accounts[idx].cookie_session_only = sess;
            st.store.accounts[idx].auth_state = "authenticated".into();
            if st.store.accounts[idx].email.is_none() {
              st.store.accounts[idx].email = extract_email_hint_from_cookies(&parsed);
            }
            imported_cookies = parsed;
          }
          if needs_recreate {
            Self::close_account_view_locked(app, &self.popup_registry, &mut st, &id);
          }
          st.notice = Some("已保存账号配置".into());
        }
        if needs_recreate || !imported_cookies.is_empty() {
          let is_fg = self.inner.lock().await.active_account_id.as_deref() == Some(id.as_str());
          if let Err(e) = self.ensure_account_view(app, &id, is_fg).await {
            let mut st = self.inner.lock().await;
            st.notice = Some(format!(
              "Configuration saved, but the account failed to reopen: {e}. Click the account again to retry; if it keeps failing, quit fully from the system tray and reopen the app."
            ));
          }
          if !imported_cookies.is_empty() {
            self.inject_cookies_via_js(app, &id, &imported_cookies).await;
          }
        }
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "togglePinAccount" => {
        let id = arg0.as_str().ok_or("缺少账号 ID")?;
        {
          let mut st = self.inner.lock().await;
          if let Some(a) = st.store.accounts.iter_mut().find(|a| a.id == id) {
            a.pinned = !a.pinned;
          }
        }
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "deleteAccount" => {
        let id = arg0.as_str().ok_or("缺少账号 ID")?.to_string();
        let prof_dir = {
          let mut st = self.inner.lock().await;
          Self::close_account_view_locked(app, &self.popup_registry, &mut st, &id);
          st.store.accounts.retain(|a| a.id != id);
          for g in &mut st.store.group_chats {
            g.members.retain(|m| !(m.kind == "muse" && m.id == id));
          }
          if st.split_secondary_account_id.as_deref() == Some(id.as_str()) {
            st.split_secondary_account_id = None;
          }
          if st.active_account_id.as_deref() == Some(id.as_str()) {
            st.active_account_id = st.store.accounts.first().map(|a| a.id.clone());
            st.store.last_active_account_id = st.active_account_id.clone();
          }
          st.account_errors.remove(&id);
          st.account_bot_states.remove(&id);
          st.notice = Some("已删除账号及其隔离数据目录".into());
          st.user_data_dir.join("profiles").join(&id)
        };
        if let Err(e) = Self::remove_profile_dir(&prof_dir).await {
          let mut st = self.inner.lock().await;
          st.notice = Some(format!(
            "Akun sudah dihapus dari daftar, tetapi folder profilnya gagal dihapus ({e}). Folder profiles/{id} masih ada; tutup aplikasi lalu hapus folder itu manual."
          ));
        }
        {
          let mut st = self.inner.lock().await;
          Self::apply_layout_locked(app, &mut st);
        }
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "reorderAccounts" => {
        if let Some(ids) = arg0.as_array() {
          let order: Vec<String> = ids.iter().filter_map(|v| v.as_str().map(String::from)).collect();
          let mut st = self.inner.lock().await;
          let mut map: HashMap<String, MuseAccountRecord> = st
            .store
            .accounts
            .drain(..)
            .map(|a| (a.id.clone(), a))
            .collect();
          for id in order {
            if let Some(a) = map.remove(&id) {
              st.store.accounts.push(a);
            }
          }
          for (_, rem) in map {
            st.store.accounts.push(rem);
          }
        }
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "clearAccountSession" => {
        let id = arg0.as_str().ok_or("缺少账号 ID")?.to_string();
        let prof_dir = {
          let mut st = self.inner.lock().await;
          Self::close_account_view_locked(app, &self.popup_registry, &mut st, &id);
          if let Some(a) = st.store.accounts.iter_mut().find(|a| a.id == id) {
            a.email = None;
            a.email_locked = false;
            a.avatar_url = None;
            a.quota_text = None;
            a.quota_percent = None;
            a.quota_detail = None;
            a.auth_state = "logged_out".into();
            a.cookie_expires_at_ms = None;
            a.cookie_session_only = false;
          }
          st.notice = Some("已清理该账号会话，请重新登录".into());
          st.user_data_dir.join("profiles").join(&id)
        };
        if let Err(e) = Self::remove_profile_dir(&prof_dir).await {
          let mut st = self.inner.lock().await;
          st.notice = Some(format!(
            "Folder profil gagal dihapus ({e}), jadi sesi akun ini mungkin belum bersih. Tutup aplikasi, hapus folder profiles/{id} manual, lalu buka lagi."
          ));
        }
        let is_fg = self.inner.lock().await.active_account_id.as_deref() == Some(id.as_str());
        let _ = self.ensure_account_view(app, &id, is_fg).await;
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "refreshAccountQuota" => {
        let target_id = arg0.as_str().filter(|s| !s.is_empty()).map(String::from);
        let ids: Vec<String> = {
          let st = self.inner.lock().await;
          if let Some(t) = target_id {
            vec![t]
          } else {
            st.warm_pool.keys().cloned().collect()
          }
        };
        for id in ids {
          if let Some(lbl) = self.inner.lock().await.warm_pool.get(&id).map(|e| e.webview_label.clone()) {
            if let Some(wv) = app.get_webview(&lbl) {
              let _ = wv.eval("window.__museRefreshBackendQuota && window.__museRefreshBackendQuota(true);");
            }
          }
          tokio::time::sleep(Duration::from_millis(400)).await;
          self.probe_account_view(app, &id).await;
        }
        Ok(serde_json::to_value(self.emit_snapshot(app).await).unwrap())
      }

      "copyAccountCookies" => {
        let id = arg0.as_str().ok_or("缺少账号 ID")?;
        let fmt = arg1.as_str().unwrap_or("netscape");
        let label = self.ensure_account_view(app, id, false).await?;
        let mut specs: Vec<CookieSpec> = Vec::new();
        if let Some(wv) = app.get_webview(&label) {
          if let Some(val) = Self::eval_json(&wv, "JSON.stringify(document.cookie || '')").await {
            if let Some(raw) = val.as_str() {
              if let Ok(parsed) = parse_cookie_input(raw) {
                specs = parsed;
              }
            }
          }
        }
        let formatted = format_cookies_export(&specs, fmt);
        if let Ok(mut cb) = arboard::Clipboard::new() {
          let _ = cb.set_text(formatted);
        }
        {
          let mut st = self.inner.lock().await;
          st.notice = Some(format!("已复制 {} 条 Cookie（{fmt}）", specs.len()));
        }
        self.emit_snapshot(app).await;
        Ok(json!({ "count": specs.len(), "format": fmt }))
      }

      "testProxy" => {
        let raw = arg0.as_str().unwrap_or("");
        let res = test_proxy_connection(raw).await;
        Ok(serde_json::to_value(res).unwrap())
      }

      "reloadActiveMuse" => {
        if let Some(wv) = self.active_muse_webview(app).await {
          let _ = wv.eval("location.reload();");
        }
        Ok(Value::Bool(true))
      }

      "navigateActiveMuse" => {
        let action = arg0.as_str().unwrap_or("home");
        if let Some(wv) = self.active_muse_webview(app).await {
          match action {
            "back" => { let _ = wv.eval("history.back();"); }
            "forward" => { let _ = wv.eval("history.forward();"); }
            _ => { let _ = wv.eval("location.href = 'https://muse.ai/';"); }
          }
        }
        Ok(Value::Bool(true))
      }

      "copyActiveMuseUrl" => {
        let url_str = self
          .active_muse_webview(app)
          .await
          .and_then(|wv| wv.url().ok())
          .map(|u| u.to_string())
          .unwrap_or_else(|| "https://muse.ai/".into());
        if let Ok(mut cb) = arboard::Clipboard::new() {
          let _ = cb.set_text(url_str.clone());
        }
        {
          let mut st = self.inner.lock().await;
          st.notice = Some("已复制当前 Muse 页面链接".into());
        }
        self.emit_snapshot(app).await;
        Ok(json!({ "url": url_str }))
      }

      "switchToBestQuotaAccount" => {
        let best_id = {
          let st = self.inner.lock().await;
          self.pick_best_quota_locked(&st, st.active_account_id.as_deref())
        };
        let Some(target) = best_id else {
          return Err("暂无其他可用账号".into());
        };
        {
          let mut st = self.inner.lock().await;
          st.active_account_id = Some(target.clone());
          st.store.last_active_account_id = Some(target.clone());
          st.active_section = "accounts".into();
          st.notice = Some("已自动切换到额度最充裕的账号".into());
        }
        let _ = self.ensure_account_view(app, &target, true).await;
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "continueConversationOnBestAccount" => {
        let mut excerpt = String::new();
        if let Some(wv) = self.active_muse_webview(app).await {
          let mut msgs: Vec<Value> = Self::eval_json(&wv, muse_scripts::RELAY_READ_CHAT_JS)
            .await
            .and_then(|v| v.get("messages").and_then(|m| m.as_array()).cloned())
            .unwrap_or_default();
          if msgs.is_empty() {
            msgs = Self::eval_json(&wv, muse_scripts::EXPORT_CONVERSATION_JS)
              .await
              .and_then(|v| v.get("messages").and_then(|m| m.as_array()).cloned())
              .unwrap_or_default();
          }
          let recent: Vec<String> = msgs
            .iter()
            .rev()
            .take(8)
            .rev()
            .filter_map(|m| {
              let role_raw = m.get("role").and_then(|r| r.as_str()).unwrap_or("message");
              let role = match role_raw {
                "user" => "Pengguna",
                "assistant" => "Muse",
                other => other,
              };
              let txt = m
                .get("content")
                .or_else(|| m.get("text"))
                .and_then(|t| t.as_str())
                .unwrap_or("")
                .trim();
              if txt.is_empty() {
                None
              } else {
                Some(format!("【{role}】{}", txt.chars().take(900).collect::<String>()))
              }
            })
            .collect();
          excerpt = recent.join("\n\n").chars().take(3600).collect();
        }
        if excerpt.trim().is_empty() {
          return Err("当前页面未提取到对话记录，请先在对话页使用续聊".into());
        }
        let best_id = {
          let st = self.inner.lock().await;
          self.pick_best_quota_locked(&st, st.active_account_id.as_deref())
        }
        .ok_or("暂无其他可用账号可接力续聊")?;
        let handoff = format!(
          "Tolong lanjutkan dari konteks di bawah ini (ini konteks percakapan yang baru dialihkan dari akun Muse lain):\n\n{excerpt}\n\nKonfirmasikan singkat bahwa kamu memahami konteksnya, lalu tunggu instruksi saya berikutnya."
        );
        if let Ok(mut cb) = arboard::Clipboard::new() {
          let _ = cb.set_text(handoff.clone());
        }
        {
          let mut st = self.inner.lock().await;
          st.active_account_id = Some(best_id.clone());
          st.store.last_active_account_id = Some(best_id.clone());
          st.active_section = "accounts".into();
          st.notice = Some("已切换至最充裕账号并填入交接上下文（同时已备份到剪贴板）".into());
        }
        let lbl = self.ensure_account_view(app, &best_id, true).await?;
        for _ in 0..24 {
          let is_ready = {
            let st = self.inner.lock().await;
            st.warm_pool.get(&best_id).map(|e| e.ready).unwrap_or(false)
          };
          if is_ready {
            break;
          }
          tokio::time::sleep(Duration::from_millis(250)).await;
        }
        tokio::time::sleep(Duration::from_millis(350)).await;
        if let Some(wv) = app.get_webview(&lbl) {
          let inject_js = muse_scripts::build_inject_composer_js(&handoff, false);
          for _ in 0..8 {
            if let Some(res) = Self::eval_json(&wv, &inject_js).await {
              if res.get("ok").and_then(|v| v.as_bool()) == Some(true) {
                break;
              }
            }
            tokio::time::sleep(Duration::from_millis(350)).await;
          }
        }
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "upsertQuickPrompt" => {
        let id = arg0.get("id").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).map(String::from);
        let label = arg0.get("label").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        let content = arg0.get("content").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        if label.is_empty() || content.is_empty() {
          return Err("标题和内容不能为空".into());
        }
        {
          let mut st = self.inner.lock().await;
          if let Some(eid) = id {
            if let Some(p) = st.store.quick_prompts.iter_mut().find(|x| x.id == eid) {
              p.label = label;
              p.content = content;
            }
          } else {
            st.store.quick_prompts.push(QuickPromptRecord {
              id: uuid::Uuid::new_v4().to_string(),
              label,
              content,
            });
          }
          st.notice = Some("已保存常用指令".into());
        }
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "deleteQuickPrompt" => {
        let id = arg0.as_str().ok_or("缺少指令 ID")?;
        {
          let mut st = self.inner.lock().await;
          st.store.quick_prompts.retain(|p| p.id != id);
          st.notice = Some("已删除常用指令".into());
        }
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "openMetaAccountCenter" => {
        let id = arg0.as_str().ok_or("缺少账号 ID")?.to_string();
        {
          let mut st = self.inner.lock().await;
          if let Some(a) = st.store.accounts.iter_mut().find(|a| a.id == id) {
            a.email_locked = false;
          }
          st.active_account_id = Some(id.clone());
          st.active_section = "accounts".into();
          st.notice = Some("已打开 Meta 账户中心（将自动同步真实登录邮箱）".into());
        }
        let lbl = self.ensure_account_view(app, &id, true).await?;
        if let Some(wv) = app.get_webview(&lbl) {
          let _ = wv.eval("location.href = 'https://accountscenter.meta.com/';");
        }
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "openMuseSpaces" => {
        let id = arg0.as_str().ok_or("缺少账号 ID")?.to_string();
        {
          let mut st = self.inner.lock().await;
          st.active_account_id = Some(id.clone());
          st.active_section = "accounts".into();
        }
        let lbl = self.ensure_account_view(app, &id, true).await?;
        if let Some(wv) = app.get_webview(&lbl) {
          let _ = wv.eval("location.href = 'https://muse.ai/spaces';");
        }
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "openExternalUrl" => {
        if let Some(u) = arg0.as_str().filter(|s| !s.is_empty()) {
          let _ = open::that(u);
        }
        Ok(Value::Bool(true))
      }

      "revealDownload" => {
        let p = arg0.as_str().unwrap_or("").trim();
        if !p.is_empty() && PathBuf::from(p).exists() {
          #[cfg(windows)]
          {
            let _ = std::process::Command::new("explorer")
              .arg(format!("/select,{p}"))
              .spawn();
          }
          #[cfg(not(windows))]
          {
            let _ = open::that(PathBuf::from(p).parent().unwrap_or(std::path::Path::new(".")));
          }
        } else {
          let _ = open::that(self.effective_download_dir());
        }
        Ok(Value::Bool(true))
      }

      "cancelDownload" => {
        let id = arg0.as_str().unwrap_or("");
        {
          let mut st = self.inner.lock().await;
          if let Some(d) = st.downloads.iter_mut().find(|x| x.id == id) {
            d.status = "canceled".into();
            d.updated_at_ms = now_ms();
          }
        }
        Ok(serde_json::to_value(self.emit_snapshot(app).await).unwrap())
      }

      "clearFinishedDownloads" => {
        {
          let mut st = self.inner.lock().await;
          st.downloads.retain(|d| d.status == "downloading");
        }
        Ok(serde_json::to_value(self.emit_snapshot(app).await).unwrap())
      }

      "pickDownloadDir" => {
        let current = self.effective_download_dir();
        let picked = rfd::FileDialog::new()
          .set_directory(&current)
          .pick_folder();
        if let Some(dir) = picked {
          let dir_str = dir.to_string_lossy().to_string();
          {
            let mut st = self.inner.lock().await;
            st.store.settings.download_dir = dir_str.clone();
            st.notice = Some(format!("下载文件夹已设为 {dir_str}"));
          }
          self.set_download_dir_cache(&dir_str);
          Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
        } else {
          Ok(serde_json::to_value(self.emit_snapshot(app).await).unwrap())
        }
      }

      "resetDownloadDir" => {
        {
          let mut st = self.inner.lock().await;
          st.store.settings.download_dir = String::new();
          st.notice = Some("下载文件夹已恢复为系统下载文件夹".into());
        }
        self.set_download_dir_cache("");
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "updateRelayConfig" => {
        let cfg = {
          let mut st = self.inner.lock().await;
          if let Some(en) = arg0.get("enabled").and_then(|v| v.as_bool()) {
            st.store.settings.relay.enabled = en;
          }
          if let Some(p) = arg0.get("port").and_then(|v| v.as_u64()) {
            if (1024..=65535).contains(&p) {
              st.store.settings.relay.port = p as u16;
            }
          }
          if let Some(u) = arg0.get("relayUrl").and_then(|v| v.as_str()) {
            let trimmed = u.trim();
            if trimmed.is_empty() {
              st.store.settings.relay.relay_url.clear();
            } else if let Some((ws_base, _)) = crate::relay::normalize_relay_base_url(trimmed) {
              st.store.settings.relay.relay_url = ws_base;
            } else {
              st.store.settings.relay.relay_url = trimmed.to_string();
            }
          }
          if let Some(m) = arg0.get("mobileBaseUrl").and_then(|v| v.as_str()) {
            let trimmed = m.trim();
            st.store.settings.relay.mobile_base_url = if trimmed.is_empty() {
              "https://lucaisgrowing.github.io/muse-switcher/mobile/".into()
            } else {
              trimmed.to_string()
            };
          }
          st.notice = Some(if st.store.settings.relay.enabled {
            "已开启手机互联（Muse Relay）".into()
          } else {
            "已关闭手机互联".into()
          });
          st.store.settings.relay.clone()
        };
        crate::relay::apply_relay_config(Arc::clone(self), app.clone(), cfg);
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "testRelayEndpoint" => {
        let raw_url = arg0
          .as_str()
          .map(|s| s.trim().to_string())
          .filter(|s| !s.is_empty())
          .unwrap_or_else(|| {
            // fallback handled below if empty
            String::new()
          });
        let target = if raw_url.is_empty() {
          self.inner.lock().await.store.settings.relay.relay_url.clone()
        } else {
          raw_url
        };
        Ok(crate::relay::test_relay_endpoint(&target).await)
      }

      "resetRelaySecrets" => {
        let cfg = {
          let mut st = self.inner.lock().await;
          st.store.settings.relay.token = generate_random_hex(16);
          st.store.settings.relay.room_id = generate_random_hex(12);
          st.store.settings.relay.e2ee_key = generate_relay_e2ee_key();
          st.notice = Some("已重置配对密钥，旧设备需重新扫码配对".into());
          st.store.settings.relay.clone()
        };
        crate::relay::apply_relay_config(Arc::clone(self), app.clone(), cfg);
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "injectTextToActiveMuse" => {
        let text = arg0.as_str().unwrap_or("");
        let auto_sub = arg1.as_bool().unwrap_or(false);
        let Some(wv) = self.active_muse_webview(app).await else {
          return Ok(json!({ "ok": false, "error": "当前未选中 Muse 账号" }));
        };
        let js = muse_scripts::build_inject_composer_js(text, auto_sub);
        let res = Self::eval_json(&wv, &js)
          .await
          .unwrap_or_else(|| json!({ "ok": false, "error": "注入失败" }));
        Ok(res)
      }

      "injectTextToAccount" => {
        let target_id = arg0.as_str().unwrap_or("").trim().to_string();
        let text = arg1.as_str().unwrap_or("");
        let auto_sub = arg2.as_bool().unwrap_or(false);
        if target_id.is_empty() {
          return Ok(json!({ "ok": false, "error": "缺少目标账号 ID" }));
        }
        let is_fg = {
          let st = self.inner.lock().await;
          st.active_account_id.as_deref() == Some(target_id.as_str())
            || st.split_secondary_account_id.as_deref() == Some(target_id.as_str())
        };
        let _ = self.ensure_account_view(app, &target_id, is_fg).await;
        let label_opt = {
          let st = self.inner.lock().await;
          st.warm_pool.get(&target_id).map(|e| e.webview_label.clone())
        };
        let Some(label) = label_opt else {
          return Ok(json!({ "ok": false, "error": "账号容器未就绪" }));
        };
        let Some(wv) = app.get_webview(&label) else {
          return Ok(json!({ "ok": false, "error": "账号视图不可用" }));
        };
        let js = muse_scripts::build_inject_composer_js(text, auto_sub);
        let res = Self::eval_json(&wv, &js)
          .await
          .unwrap_or_else(|| json!({ "ok": false, "error": "注入失败" }));
        Ok(res)
      }

      "readActiveMuseLatestReply" => {
        let active_id = { self.inner.lock().await.active_account_id.clone() };
        let Some(wv) = self.active_muse_webview(app).await else {
          return Ok(json!({ "ok": false, "text": "", "error": "当前未选中 Muse 账号" }));
        };
        let val = Self::eval_json(&wv, muse_scripts::RELAY_READ_CHAT_JS)
          .await
          .unwrap_or(Value::Null);
        let msgs = val.get("messages").and_then(|v| v.as_array()).cloned().unwrap_or_default();
        let latest = msgs
          .iter()
          .rev()
          .find(|m| m.get("role").and_then(|v| v.as_str()) == Some("assistant"))
          .or_else(|| msgs.last());
        let text = latest
          .and_then(|m| m.get("content").and_then(|v| v.as_str()))
          .unwrap_or("")
          .trim()
          .to_string();
        Ok(json!({ "ok": !text.is_empty(), "text": text, "accountId": active_id }))
      }

      "exportActiveConversation" => {
        let Some(wv) = self.active_muse_webview(app).await else {
          return Err("请先打开一个 Muse 账号会话".into());
        };
        let mut val = Self::eval_json(&wv, muse_scripts::RELAY_READ_CHAT_JS)
          .await
          .unwrap_or(Value::Null);
        let mut msgs = val.get("messages").and_then(|v| v.as_array()).cloned().unwrap_or_default();
        if msgs.is_empty() {
          val = Self::eval_json(&wv, muse_scripts::EXPORT_CONVERSATION_JS)
            .await
            .unwrap_or(Value::Null);
          msgs = val.get("messages").and_then(|v| v.as_array()).cloned().unwrap_or_default();
        }
        let clean_msgs: Vec<(String, String)> = msgs
          .iter()
          .filter_map(|m| {
            let role = m.get("role").and_then(|v| v.as_str()).unwrap_or("MESSAGE").to_uppercase();
            let txt = m
              .get("content")
              .or_else(|| m.get("text"))
              .and_then(|v| v.as_str())
              .unwrap_or("")
              .trim()
              .to_string();
            if txt.is_empty() { None } else { Some((role, txt)) }
          })
          .collect();
        if clean_msgs.is_empty() {
          return Err("当前页面未检测到可导出的对话消息".into());
        }
        let title = val
          .get("title")
          .and_then(|v| v.as_str())
          .filter(|s| !s.trim().is_empty())
          .unwrap_or("Ekspor Percakapan Muse");
        let url = val
          .get("url")
          .and_then(|v| v.as_str())
          .filter(|s| !s.trim().is_empty())
          .unwrap_or("https://muse.ai/");
        let mut md = format!("# {title}\n\n- Halaman: {url}\n\n---\n\n");
        for (role, txt) in &clean_msgs {
          md.push_str(&format!("### {role}\n\n{txt}\n\n"));
        }
        if let Some(save_path) = rfd::FileDialog::new()
          .set_file_name("muse-conversation.md")
          .add_filter("Markdown", &["md"])
          .save_file()
        {
          fs::write(&save_path, md).map_err(|e| format!("保存失败：{e}"))?;
          {
            let mut st = self.inner.lock().await;
            st.notice = Some(format!("已导出 {} 条对话", clean_msgs.len()));
          }
          self.emit_snapshot(app).await;
          return Ok(json!({ "savedPath": save_path.to_string_lossy(), "messageCount": clean_msgs.len() }));
        }
        Ok(json!({ "savedPath": Value::Null, "messageCount": clean_msgs.len() }))
      }

      // ---- Group Chat ----
      "selectGroupChat" => {
        let gid = arg0.as_str().map(String::from);
        {
          let mut st = self.inner.lock().await;
          st.active_group_id = gid;
          st.active_section = "groups".into();
          Self::apply_layout_locked(app, &mut st);
        }
        Ok(serde_json::to_value(self.emit_snapshot(app).await).unwrap())
      }

      "createGroupChat" => {
        let name = arg0.as_str().unwrap_or("").trim().to_string();
        let members: Vec<MemberKey> = serde_json::from_value(arg1).unwrap_or_default();
        if name.is_empty() || members.is_empty() {
          return Err("群聊名称和成员不能为空".into());
        }
        {
          let mut st = self.inner.lock().await;
          let gid = uuid::Uuid::new_v4().to_string();
          st.store.group_chats.insert(
            0,
            GroupChatRecord {
              id: gid.clone(),
              name,
              members,
              created_at_ms: now_ms(),
              messages: vec![],
              shared_context: String::new(),
              shared_skills: vec![],
              member_roles: vec![],
              workflow_mode: "parallel".into(),
              max_relay_hops: 2,
              thread_bindings: HashMap::new(),
              production_config: GroupProductionConfig::default(),
              production_state: GroupProductionState::default(),
            },
          );
          st.active_group_id = Some(gid);
          st.active_section = "groups".into();
          Self::apply_layout_locked(app, &mut st);
        }
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "updateGroupChat" => {
        let gid = arg0.as_str().ok_or("缺少群聊 ID")?;
        let name = arg1.as_str().unwrap_or("").trim().to_string();
        let members: Vec<MemberKey> = serde_json::from_value(arg2).unwrap_or_default();
        // Sama seperti createGroupChat: nama/anggota kosong ditolak,
        // bukan diam-diam mempertahankan nilai lama.
        if name.is_empty() || members.is_empty() {
          return Err("群聊名称和成员不能为空".into());
        }
        {
          let mut st = self.inner.lock().await;
          let g = st.store.group_chats.iter_mut().find(|x| x.id == gid).ok_or("群聊不存在")?;
          g.name = name;
          g.members = members;
          // Konfigurasi produksi hanya boleh menunjuk anggota grup kini.
          let members_now = g.members.clone();
          if let Some(sb) = &g.production_config.storyboard_member {
            if !members_now.contains(sb) {
              g.production_config.storyboard_member = None;
            }
          }
          g.production_config
            .worker_members
            .retain(|w| members_now.contains(w));
        }
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "deleteGroupChat" => {
        let gid = arg0.as_str().ok_or("缺少群聊 ID")?;
        {
          let mut st = self.inner.lock().await;
          st.store.group_chats.retain(|g| g.id != gid);
          if st.active_group_id.as_deref() == Some(gid) {
            st.active_group_id = st.store.group_chats.first().map(|g| g.id.clone());
          }
        }
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "updateGroupKnowledge" => {
        let gid = arg0.get("groupId").and_then(|v| v.as_str()).ok_or("缺少 groupId")?;
        let ctx = arg0.get("sharedContext").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let skills: Vec<GroupSharedSkill> = serde_json::from_value(arg0.get("sharedSkills").cloned().unwrap_or(json!([]))).unwrap_or_default();
        let roles: Vec<GroupMemberRole> = serde_json::from_value(arg0.get("memberRoles").cloned().unwrap_or(json!([]))).unwrap_or_default();
        {
          let mut st = self.inner.lock().await;
          let g = st.store.group_chats.iter_mut().find(|x| x.id == gid).ok_or("群聊不存在")?;
          g.shared_context = ctx;
          g.shared_skills = skills;
          g.member_roles = roles;
        }
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "appendGroupSharedContext" => {
        let gid = arg0.as_str().ok_or("缺少群聊 ID")?;
        let snippet = arg1.as_str().unwrap_or("").trim();
        if !snippet.is_empty() {
          let mut st = self.inner.lock().await;
          if let Some(g) = st.store.group_chats.iter_mut().find(|x| x.id == gid) {
            if !g.shared_context.trim().is_empty() {
              g.shared_context.push_str("\n\n");
            }
            g.shared_context.push_str(snippet);
          }
        }
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "pinLatestRoundConclusion" => {
        let gid = arg0.as_str().ok_or("缺少群聊 ID")?;
        {
          let mut st = self.inner.lock().await;
          let g = st.store.group_chats.iter_mut().find(|x| x.id == gid).ok_or("群聊不存在")?;
          let summary = summarize_latest_round(g).ok_or("当前没有可沉淀的完整回复")?;
          if !g.shared_context.trim().is_empty() {
            g.shared_context.push_str("\n\n");
          }
          g.shared_context.push_str(&summary);
          st.notice = Some("已将本轮结论沉淀至群聊共享上下文".into());
        }
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "updateGroupWorkflow" => {
        let gid = arg0.as_str().ok_or("缺少群聊 ID")?;
        let mode = arg1.as_str().unwrap_or("parallel").to_string();
        let hops = arg2.as_i64().unwrap_or(2).clamp(1, 5) as i32;
        {
          let mut st = self.inner.lock().await;
          let g = st.store.group_chats.iter_mut().find(|x| x.id == gid).ok_or("群聊不存在")?;
          g.workflow_mode = mode;
          g.max_relay_hops = hops;
        }
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "startGroupNewTopic" => {
        let gid = arg0.as_str().ok_or("缺少群聊 ID")?;
        let keep_ctx = arg1.as_bool().unwrap_or(true);
        {
          let mut st = self.inner.lock().await;
          let g = st.store.group_chats.iter_mut().find(|x| x.id == gid).ok_or("群聊不存在")?;
          g.messages.clear();
          g.thread_bindings.clear();
          if !keep_ctx {
            g.shared_context.clear();
          }
          st.group_context_synced.retain(|k, _| !k.starts_with(&format!("{gid}|")));
        }
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "sendGroupMessage" => {
        let gid = arg0.get("groupId").and_then(|v| v.as_str()).ok_or("缺少 groupId")?.to_string();
        let content = arg0.get("content").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        let targets: Option<Vec<MemberKey>> = arg0.get("targetMembers").and_then(|v| serde_json::from_value(v.clone()).ok());
        let auto_ch: Option<Vec<String>> = arg0.get("autoChannels").and_then(|v| serde_json::from_value(v.clone()).ok());
        let snap = self.send_group_message(app, gid, content, targets, auto_ch).await?;
        Ok(serde_json::to_value(snap).unwrap())
      }

      "retryGroupMessage" => {
        let gid = arg0.as_str().ok_or("缺少 groupId")?.to_string();
        let mid = arg1.as_str().ok_or("缺少 messageId")?.to_string();
        let snap = self.retry_group_message(app, gid, mid).await?;
        Ok(serde_json::to_value(snap).unwrap())
      }

      "updateGroupProduction" => {
        let gid = arg0.get("groupId").and_then(|v| v.as_str()).ok_or("缺少 groupId")?.to_string();
        let cfg: GroupProductionConfig = serde_json::from_value(
          arg0.get("config").cloned().unwrap_or(json!({})),
        )
        .map_err(|e| format!("Konfigurasi produksi tidak valid: {e}"))?;
        {
          let mut st = self.inner.lock().await;
          let g = st.store.group_chats.iter_mut().find(|x| x.id == gid).ok_or("群聊不存在")?;
          let mut cfg = cfg;
          cfg.daily_target = cfg.daily_target.clamp(1, 100);
          cfg.quota_threshold_percent = cfg.quota_threshold_percent.clamp(1, 100);
          cfg.turn_timeout_mins = cfg.turn_timeout_mins.clamp(1, 240);
          cfg.max_attempts_per_item = cfg.max_attempts_per_item.clamp(1, 10);
          if !valid_hhmm(&cfg.start_time) {
            cfg.start_time = "07:00".into();
          }
          // hanya anggota grup yang boleh jadi storyboard/pekerja
          let members = g.members.clone();
          if let Some(sb) = &cfg.storyboard_member {
            if !members.contains(sb) {
              cfg.storyboard_member = None;
            }
          }
          cfg.worker_members.retain(|w| members.contains(w));
          g.production_config = cfg;
        }
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "productionControl" => {
        let gid = arg0.as_str().ok_or("缺少 groupId")?.to_string();
        let action = arg1.as_str().unwrap_or("").to_string();
        match action.as_str() {
          "start" | "resume" => {
            let fresh = action == "start";
            {
              let mut st = self.inner.lock().await;
              let g = st.store.group_chats.iter().find(|x| x.id == gid).ok_or("群聊不存在")?;
              if !g.production_config.enabled {
                return Err("Mode produksi belum diaktifkan di pengaturan produksi grup ini.".into());
              }
              // Loop masih aktif (mis. menyelesaikan giliran sesudah
              // jeda/stop): tolak jelas, jangan spawn loop kedua yang
              // diam-diam jadi no-op. Status "running" tanpa loop aktif
              // (sisa restart) boleh dilanjutkan/dimulai ulang.
              if st.production_loops.contains(&gid) {
                return Err(
                  "Giliran produksi masih berjalan. Tunggu giliran berjalan selesai, lalu coba lagi."
                    .into(),
                );
              }
              // Reservasi slot loop sekarang juga (sinkron) supaya dua
              // perintah beruntun tidak sama-sama spawn.
              st.production_loops.insert(gid.clone());
              if !fresh {
                // Lanjutkan sesudah perlu cek: item needs_check boleh
                // dicoba lagi (percobaan direset) — keputusan user.
                if let Some(g) = st.store.group_chats.iter_mut().find(|x| x.id == gid) {
                  for it in g.production_state.items.iter_mut() {
                    if it.status == "needs_check" {
                      it.status = "pending".into();
                      it.attempts = 0;
                    }
                  }
                  if g.production_state.phase == "done" && !g.production_state.items.is_empty() {
                    g.production_state.phase = "production".into();
                  }
                }
              }
            }
            let mgr = Arc::clone(self);
            let app_c = app.clone();
            let gid_c = gid.clone();
            tauri::async_runtime::spawn(async move {
              mgr.run_production_loop(&app_c, &gid_c, fresh).await;
            });
          }
          "pause" => {
            let mut st = self.inner.lock().await;
            if let Some(g) = st.store.group_chats.iter_mut().find(|x| x.id == gid) {
              if g.production_state.status == "running" {
                g.production_state.status = "paused".into();
                g.production_state.summary =
                  "Dijeda user. Giliran yang sedang berjalan diselesaikan dulu, antrean berhenti sesudahnya.".into();
              }
            }
          }
          "stop" => {
            let mut st = self.inner.lock().await;
            if let Some(g) = st.store.group_chats.iter_mut().find(|x| x.id == gid) {
              g.production_state.status = "stopped".into();
              g.production_state.current_item_id = None;
              g.production_state.current_worker = None;
              g.production_state.summary =
                "Dihentikan user. Item yang belum selesai tetap tercatat; Mulai membuat run baru.".into();
            }
          }
          _ => return Err("Aksi produksi tidak dikenal.".into()),
        }
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      // ---- External Agents ----
      "upsertExternalAgent" => {
        let id = arg0.get("id").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).map(String::from);
        let kind = arg0.get("kind").and_then(|v| v.as_str()).unwrap_or("openai_api").to_string();
        let name = arg0.get("name").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        if name.is_empty() { return Err("名称不能为空".into()); }
        let rec = ExternalAgentRecord {
          id: id.clone().unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
          kind,
          name,
          created_at_ms: now_ms(),
          base_url: arg0.get("baseUrl").and_then(|v| v.as_str()).map(String::from),
          api_key: arg0.get("apiKey").and_then(|v| v.as_str()).map(String::from),
          model: arg0.get("model").and_then(|v| v.as_str()).map(String::from),
          command: arg0.get("command").and_then(|v| v.as_str()).map(String::from),
          args: arg0.get("args").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default(),
          workdir: arg0.get("workdir").and_then(|v| v.as_str()).map(String::from),
        };
        {
          let mut st = self.inner.lock().await;
          if let Some(idx) = st.store.external_agents.iter().position(|e| e.id == rec.id) {
            st.store.external_agents[idx] = rec;
          } else {
            st.store.external_agents.insert(0, rec);
          }
        }
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "deleteExternalAgent" => {
        let id = arg0.as_str().ok_or("缺少外部成员 ID")?;
        {
          let mut st = self.inner.lock().await;
          st.store.external_agents.retain(|e| e.id != id);
          for g in &mut st.store.group_chats {
            g.members.retain(|m| m.id != id);
          }
        }
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      // ---- Skills & Plugins ----
      "upsertSkill" => {
        let id = arg0.get("id").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).map(String::from);
        let name = arg0.get("name").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        if name.is_empty() { return Err("Skill 名称不能为空".into()); }
        let raw_slug = arg0.get("slug").and_then(|v| v.as_str()).unwrap_or("").trim();
        let slug = if raw_slug.is_empty() { slugify_skill_name(&name) } else { slugify_skill_name(raw_slug) };
        let rec = SkillRecord {
          id: id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
          name,
          slug,
          description: arg0.get("description").and_then(|v| v.as_str()).unwrap_or("").to_string(),
          category: arg0.get("category").and_then(|v| v.as_str()).unwrap_or("Kustom").to_string(),
          content: arg0.get("content").and_then(|v| v.as_str()).unwrap_or("").to_string(),
          enabled: arg0.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true),
          scope: arg0.get("scope").and_then(|v| v.as_str()).unwrap_or("global").to_string(),
          source_path: None,
          plugin_id: None,
          updated_at_ms: now_ms(),
        };
        {
          let mut st = self.inner.lock().await;
          if let Some(idx) = st.store.skills.iter().position(|s| s.id == rec.id) {
            st.store.skills[idx] = rec;
          } else {
            st.store.skills.insert(0, rec);
          }
        }
        self.sync_plugins_to_all(app).await;
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "toggleSkill" => {
        let id = arg0.as_str().ok_or("缺少 Skill ID")?;
        let en = arg1.as_bool().unwrap_or(true);
        {
          let mut st = self.inner.lock().await;
          if let Some(s) = st.store.skills.iter_mut().find(|x| x.id == id) {
            s.enabled = en;
          }
        }
        self.sync_plugins_to_all(app).await;
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "deleteSkill" => {
        let id = arg0.as_str().ok_or("缺少 Skill ID")?;
        {
          let mut st = self.inner.lock().await;
          st.store.skills.retain(|s| s.id != id);
        }
        self.sync_plugins_to_all(app).await;
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "importSkillMarkdownFiles" => {
        let mut imported = 0usize;
        if let Some(files) = rfd::FileDialog::new()
          .add_filter("Markdown", &["md", "markdown"])
          .pick_files()
        {
          let mut st = self.inner.lock().await;
          for f in files {
            if let Ok(raw) = fs::read_to_string(&f) {
              let fb = f.file_stem().and_then(|s| s.to_str()).unwrap_or("skill");
              let rec = parse_skill_markdown(&raw, fb, Some(f.to_string_lossy().to_string()));
              if let Some(idx) = st.store.skills.iter().position(|s| s.slug == rec.slug) {
                st.store.skills[idx] = rec;
              } else {
                st.store.skills.insert(0, rec);
              }
              imported += 1;
            }
          }
          st.notice = Some(format!("已导入 {imported} 个 SKILL.md"));
        }
        self.sync_plugins_to_all(app).await;
        let snap = self.persist_and_emit(app).await;
        Ok(json!({ "snapshot": snap, "imported": imported }))
      }

      "scanLocalSkillsFolder" => {
        let target_dir = arg0
          .as_str()
          .filter(|s| !s.is_empty())
          .map(PathBuf::from)
          .or_else(|| rfd::FileDialog::new().pick_folder());
        let Some(dir) = target_dir else {
          let snap = self.emit_snapshot(app).await;
          return Ok(json!({ "snapshot": snap, "imported": 0, "dirPath": Value::Null }));
        };
        let found = scan_local_skills_directory(&dir);
        let count = found.len();
        {
          let mut st = self.inner.lock().await;
          for rec in found {
            if let Some(idx) = st.store.skills.iter().position(|s| s.slug == rec.slug) {
              st.store.skills[idx] = rec;
            } else {
              st.store.skills.insert(0, rec);
            }
          }
          st.store.settings.skills_watch_dir = dir.to_string_lossy().to_string();
          st.notice = Some(format!("已从目录扫描导入 {count} 个 Skill"));
        }
        self.sync_plugins_to_all(app).await;
        let snap = self.persist_and_emit(app).await;
        Ok(json!({ "snapshot": snap, "imported": count, "dirPath": dir.to_string_lossy() }))
      }

      "exportSkillMarkdown" => {
        let id = arg0.as_str().ok_or("缺少 Skill ID")?;
        let sk = self
          .inner
          .lock()
          .await
          .store
          .skills
          .iter()
          .find(|s| s.id == id)
          .cloned()
          .ok_or("技能不存在")?;
        if let Some(path) = rfd::FileDialog::new()
          .set_file_name(&format!("{}-SKILL.md", sk.slug))
          .save_file()
        {
          fs::write(&path, serialize_skill_markdown(&sk)).map_err(|e| e.to_string())?;
          return Ok(json!({ "savedPath": path.to_string_lossy() }));
        }
        Ok(json!({ "savedPath": Value::Null }))
      }

      "attachSkillToGroup" => {
        let sid = arg0.as_str().ok_or("缺少 skillId")?;
        let gid = arg1.as_str().ok_or("缺少 groupId")?;
        {
          let mut st = self.inner.lock().await;
          let sk = st.store.skills.iter().find(|s| s.id == sid).cloned().ok_or("技能不存在")?;
          let g = st.store.group_chats.iter_mut().find(|x| x.id == gid).ok_or("群聊不存在")?;
          if let Some(existing) = g.shared_skills.iter_mut().find(|x| x.name == sk.name) {
            existing.content = sk.content;
            existing.enabled = true;
          } else {
            g.shared_skills.push(GroupSharedSkill {
              id: uuid::Uuid::new_v4().to_string(),
              name: sk.name.clone(),
              description: sk.description,
              content: sk.content,
              enabled: true,
              global_skill_id: Some(sk.id),
            });
          }
          st.notice = Some(format!("已将「{}」挂载到群聊", sk.name));
        }
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "togglePlugin" => {
        let pid = arg0.as_str().ok_or("缺少 pluginId")?;
        let en = arg1.as_bool().unwrap_or(true);
        {
          let mut st = self.inner.lock().await;
          let pl = st.store.plugins.iter_mut().find(|p| p.id == pid).ok_or("插件不存在")?;
          pl.enabled = en;
          if pid == "builtin-auto-approve" {
            st.store.settings.auto_approve = en;
          }
          for sk in &mut st.store.skills {
            if sk.plugin_id.as_deref() == Some(pid) {
              sk.enabled = en;
            }
          }
        }
        self.sync_plugins_to_all(app).await;
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "updatePluginConfig" => {
        let pid = arg0.as_str().ok_or("缺少 pluginId")?;
        {
          let mut st = self.inner.lock().await;
          let pl = st.store.plugins.iter_mut().find(|p| p.id == pid).ok_or("插件不存在")?;
          if let Some(obj) = arg1.as_object() {
            for (k, v) in obj {
              pl.config.insert(k.clone(), v.clone());
            }
          }
          if let Some(css) = arg2.as_str() {
            pl.custom_css = Some(css.to_string());
          }
          if pid == "builtin-quota-keepalive" {
            if let Some(iv) = pl.config.get("intervalMins").and_then(|v| v.as_i64()) {
              st.store.settings.silent_sync_interval_mins = iv.clamp(0, 120) as i32;
            }
          }
        }
        self.sync_plugins_to_all(app).await;
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "installCustomPlugin" => {
        let raw = arg0.as_str().unwrap_or("");
        let pl = validate_custom_plugin_manifest(raw)?;
        {
          let mut st = self.inner.lock().await;
          if let Some(idx) = st.store.plugins.iter().position(|p| p.id == pl.id) {
            st.store.plugins[idx] = pl.clone();
          } else {
            st.store.plugins.push(pl.clone());
          }
          if let Some(bundled) = &pl.bundled_skills {
            st.store.skills.retain(|s| s.plugin_id.as_deref() != Some(pl.id.as_str()));
            for bs in bundled {
              st.store.skills.insert(
                0,
                SkillRecord {
                  id: uuid::Uuid::new_v4().to_string(),
                  name: bs.name.clone(),
                  slug: bs.slug.clone().unwrap_or_else(|| slugify_skill_name(&bs.name)),
                  description: bs.description.clone(),
                  category: bs.category.clone().unwrap_or_else(|| pl.name.clone()),
                  content: bs.content.clone(),
                  enabled: pl.enabled,
                  scope: "global".into(),
                  source_path: None,
                  plugin_id: Some(pl.id.clone()),
                  updated_at_ms: now_ms(),
                },
              );
            }
          }
          st.notice = Some(format!("已安装插件「{}」", pl.name));
        }
        self.sync_plugins_to_all(app).await;
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "importPluginJsonFile" => {
        if let Some(path) = rfd::FileDialog::new().add_filter("JSON", &["json"]).pick_file() {
          let raw = fs::read_to_string(&path).map_err(|e| e.to_string())?;
          let pl = validate_custom_plugin_manifest(&raw)?;
          let snap = Box::pin(self.dispatch(app, "installCustomPlugin", vec![Value::String(raw)])).await?;
          return Ok(json!({ "snapshot": snap, "pluginName": pl.name }));
        }
        let snap = self.emit_snapshot(app).await;
        Ok(json!({ "snapshot": snap, "pluginName": Value::Null }))
      }

      "exportPluginJson" => {
        let pid = arg0.as_str().ok_or("缺少 pluginId")?;
        let pl = self.inner.lock().await.store.plugins.iter().find(|p| p.id == pid).cloned().ok_or("插件不存在")?;
        if let Some(path) = rfd::FileDialog::new().set_file_name(&format!("{}.muse-plugin.json", pl.id)).save_file() {
          fs::write(&path, serde_json::to_string_pretty(&pl).unwrap()).map_err(|e| e.to_string())?;
          return Ok(json!({ "savedPath": path.to_string_lossy() }));
        }
        Ok(json!({ "savedPath": Value::Null }))
      }

      "deletePlugin" => {
        let pid = arg0.as_str().ok_or("缺少 pluginId")?;
        {
          let mut st = self.inner.lock().await;
          let idx = st.store.plugins.iter().position(|p| p.id == pid).ok_or("插件不存在")?;
          if st.store.plugins[idx].builtin {
            return Err("内置插件不支持删除".into());
          }
          st.store.plugins.remove(idx);
          st.store.skills.retain(|s| s.plugin_id.as_deref() != Some(pid));
        }
        self.sync_plugins_to_all(app).await;
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "runPluginWebhook" => {
        let pid = arg0.as_str().ok_or("缺少 pluginId")?;
        let wid = arg1.as_str().ok_or("缺少 webhookId")?;
        let input = arg2.as_str().unwrap_or("");
        let (action, acc_name) = {
          let st = self.inner.lock().await;
          let pl = st.store.plugins.iter().find(|p| p.id == pid && p.enabled).ok_or("插件未启用")?;
          let act = pl
            .webhooks
            .as_ref()
            .and_then(|w| w.iter().find(|x| x.id == wid))
            .cloned()
            .ok_or("Webhook 不存在")?;
          let acc = st
            .store
            .accounts
            .iter()
            .find(|a| Some(a.id.as_str()) == st.active_account_id.as_deref())
            .map(|a| a.alias.clone())
            .unwrap_or_default();
          (act, acc)
        };
        let out = execute_plugin_webhook(&action, input, &acc_name, "https://muse.ai/").await?;
        if action.insert_mode.as_deref() == Some("copy") {
          if let Ok(mut cb) = arboard::Clipboard::new() {
            let _ = cb.set_text(out.clone());
          }
        }
        Ok(json!({ "output": out }))
      }

      // ---- Settings & Adapters ----
      "saveSiteAdapterOverrides" => {
        let raw = arg0.as_str().unwrap_or("").trim();
        let arr: Vec<SiteAdapterConfig> = if raw.is_empty() {
          vec![]
        } else {
          serde_json::from_str(raw).map_err(|_| "站点适配 JSON 格式无效".to_string())?
        };
        {
          let mut st = self.inner.lock().await;
          st.store.site_adapter_overrides = arr;
          st.notice = Some("已更新站点适配规则".into());
        }
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "resetSiteAdapterOverrides" => {
        {
          let mut st = self.inner.lock().await;
          st.store.site_adapter_overrides.clear();
          st.notice = Some("已恢复默认 Muse 站点适配规则".into());
        }
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "updateSettings" => {
        {
          let mut st = self.inner.lock().await;
          if let Some(t) = arg0.get("theme").and_then(|v| v.as_str()) {
            st.store.settings.theme = t.into();
          }
          if let Some(m) = arg0.get("minimizeToTray").and_then(|v| v.as_bool()) {
            st.store.settings.minimize_to_tray = m;
          }
          if let Some(a) = arg0.get("autoApprove").and_then(|v| v.as_bool()) {
            st.store.settings.auto_approve = a;
            if let Some(p) = st.store.plugins.iter_mut().find(|p| p.id == "builtin-auto-approve") {
              p.enabled = a;
            }
          }
          if let Some(lim) = arg0.get("sameProxyWarmLimit").and_then(|v| v.as_i64()) {
            let c = lim.clamp(1, MAX_WARM_VIEWS as i64) as i32;
            st.store.settings.same_proxy_warm_limit = c;
            st.store.settings.isolate_same_proxy_keep_alive = c <= 1;
          } else if let Some(iso) = arg0.get("isolateSameProxyKeepAlive").and_then(|v| v.as_bool()) {
            st.store.settings.isolate_same_proxy_keep_alive = iso;
            st.store.settings.same_proxy_warm_limit = if iso { 1 } else { st.store.settings.same_proxy_warm_limit.max(2) };
          }
          if let Some(pbg) = arg0.get("pauseBackgroundConnections").and_then(|v| v.as_bool()) {
            st.store.settings.pause_background_connections = pbg;
          }
          if let Some(dn) = arg0.get("desktopNotifications").and_then(|v| v.as_bool()) {
            st.store.settings.desktop_notifications = dn;
          }
          if let Some(iv) = arg0.get("silentSyncIntervalMins").and_then(|v| v.as_i64()) {
            st.store.settings.silent_sync_interval_mins = iv.clamp(0, 120) as i32;
          }
          if let Some(acu) = arg0.get("autoCheckUpdates").and_then(|v| v.as_bool()) {
            st.store.settings.auto_check_updates = acu;
          }
          if let Some(dd) = arg0.get("downloadDir").and_then(|v| v.as_str()) {
            st.store.settings.download_dir = dd.trim().to_string();
          }
          if let Some(link) = arg0.get("driveSharedLink").and_then(|v| v.as_str()) {
            st.store.settings.drive_shared_link = link.trim().to_string();
          }
          if let Some(instr) = arg0.get("driveInstruction").and_then(|v| v.as_str()) {
            st.store.settings.drive_instruction = instr.to_string();
          }
        }
        {
          let dd = {
            let st = self.inner.lock().await;
            st.store.settings.download_dir.clone()
          };
          self.set_download_dir_cache(&dd);
        }
        self.sync_plugins_to_all(app).await;
        Ok(serde_json::to_value(self.persist_and_emit(app).await).unwrap())
      }

      "checkForUpdates" => {
        let silent = arg0.as_bool().unwrap_or(false);
        Ok(serde_json::to_value(self.perform_update_check(app, silent).await).unwrap())
      }

      "installUpdate" => Err("自动更新已停用，请手动安装新版本".to_string()),

      // ---- Backup & WebDAV ----
      "exportEncryptedBackup" => {
        let pass = arg0.as_str().unwrap_or("");
        let payload = self.build_backup_payload().await;
        let env = encrypt_backup_payload(&payload, pass)?;
        if let Some(path) = rfd::FileDialog::new()
          .set_file_name("muse-switcher-backup.musebackup")
          .save_file()
        {
          fs::write(&path, serde_json::to_string_pretty(&env).unwrap()).map_err(|e| e.to_string())?;
          {
            let mut st = self.inner.lock().await;
            st.notice = Some(format!("已加密导出 {} 个账号", env.summary.account_count));
          }
          self.emit_snapshot(app).await;
          return Ok(json!({
            "savedPath": path.to_string_lossy(),
            "accountCount": env.summary.account_count,
            "cookieAccountCount": env.summary.cookie_account_count
          }));
        }
        Ok(json!({ "savedPath": Value::Null, "accountCount": env.summary.account_count, "cookieAccountCount": env.summary.cookie_account_count }))
      }

      "importEncryptedBackup" => {
        let pass = arg0.as_str().unwrap_or("");
        if let Some(path) = rfd::FileDialog::new().pick_file() {
          let raw = fs::read(&path).map_err(|e| e.to_string())?;
          let payload = decrypt_backup_envelope(&raw, pass)?;
          let summary = self.merge_backup_payload(app, payload).await;
          let snap = self.persist_and_emit(app).await;
          return Ok(json!({ "snapshot": snap, "summary": summary }));
        }
        let snap = self.emit_snapshot(app).await;
        Ok(json!({ "snapshot": snap, "summary": Value::Null }))
      }

      "importLegacyChromeExport" => {
        if let Some(path) = rfd::FileDialog::new().add_filter("JSON", &["json"]).pick_file() {
          let raw = fs::read_to_string(&path).map_err(|e| e.to_string())?;
          let accounts = parse_legacy_chrome_export(&raw)?;
          let count = accounts.len();
          {
            let mut st = self.inner.lock().await;
            for item in accounts {
              let (exp, sess) = summarize_cookie_expiry(&item.cookies);
              st.store.accounts.push(MuseAccountRecord {
                id: uuid::Uuid::new_v4().to_string(),
                alias: item.alias,
                email: extract_email_hint_from_cookies(&item.cookies),
                display_name: None,
                note: item.note,
                created_at_ms: item.saved_at,
                auto_alias: false,
                proxy_url: None,
                timezone: None,
                avatar_url: None,
                quota_text: None,
                quota_percent: None,
                quota_detail: None,
                auth_state: if item.cookies.is_empty() { "unknown".into() } else { "authenticated".into() },
                cookie_expires_at_ms: exp,
                cookie_session_only: sess,
                last_synced_at_ms: None,
                pinned: false,
                tags: vec![],
                email_locked: false,
                diagnostic_bare_webview: false,
                diagnostic_mobile_identity: false,
              });
            }
            if st.active_account_id.is_none() {
              st.active_account_id = st.store.accounts.first().map(|a| a.id.clone());
            }
            st.notice = Some(format!("已导入 {count} 个旧版账号"));
          }
          let snap = self.persist_and_emit(app).await;
          return Ok(json!({ "snapshot": snap, "imported": count }));
        }
        let snap = self.emit_snapshot(app).await;
        Ok(json!({ "snapshot": snap, "imported": 0 }))
      }

      "testWebDav" => {
        let cfg: WebDavConfig = serde_json::from_value(arg0).map_err(|_| "WebDAV 配置无效")?;
        {
          let mut st = self.inner.lock().await;
          st.store.settings.webdav = cfg.clone();
          save_store_atomic(&st.store, &st.store_path);
        }
        Ok(serde_json::to_value(test_webdav_connection(&cfg).await?).unwrap())
      }

      "pushWebDav" => {
        let cfg: WebDavConfig = serde_json::from_value(arg0).map_err(|_| "WebDAV 配置无效")?;
        let pass = arg1.as_str().unwrap_or("");
        {
          let mut st = self.inner.lock().await;
          st.store.settings.webdav = cfg.clone();
          save_store_atomic(&st.store, &st.store_path);
        }
        let payload = self.build_backup_payload().await;
        let res = push_encrypted_webdav(&cfg, &payload, pass).await?;
        {
          let mut st = self.inner.lock().await;
          st.notice = Some(format!("已加密上传 {} 个账号至 WebDAV", res.account_count));
        }
        self.emit_snapshot(app).await;
        Ok(serde_json::to_value(res).unwrap())
      }

      "pullWebDav" => {
        let cfg: WebDavConfig = serde_json::from_value(arg0).map_err(|_| "WebDAV 配置无效")?;
        let pass = arg1.as_str().unwrap_or("");
        {
          let mut st = self.inner.lock().await;
          st.store.settings.webdav = cfg.clone();
          save_store_atomic(&st.store, &st.store_path);
        }
        let payload = pull_encrypted_webdav(&cfg, pass).await?;
        let summary = self.merge_backup_payload(app, payload).await;
        let snap = self.persist_and_emit(app).await;
        Ok(json!({ "snapshot": snap, "summary": summary }))
      }

      _ => Err(format!("未知方法: {method}")),
    }
  }

  async fn active_muse_webview(&self, app: &AppHandle) -> Option<tauri::Webview> {
    let label = {
      let st = self.inner.lock().await;
      let id = st.active_account_id.as_ref()?;
      st.warm_pool.get(id)?.webview_label.clone()
    };
    app.get_webview(&label)
  }

  async fn inject_cookies_via_js(&self, app: &AppHandle, account_id: &str, cookies: &[CookieSpec]) {
    let label = {
      let st = self.inner.lock().await;
      match st.warm_pool.get(account_id) {
        Some(e) => e.webview_label.clone(),
        None => return,
      }
    };
    if let Some(wv) = app.get_webview(&label) {
      let mut stmts = String::new();
      for c in cookies {
        if !c.http_only && is_muse_allowed_cookie_domain(&c.domain) {
          let line = format!("{}={}; path={}; secure", c.name, c.value, c.path);
          if let Ok(js_str) = serde_json::to_string(&line) {
            stmts.push_str(&format!("try{{document.cookie={js_str};}}catch(_){{}}"));
          }
        }
      }
      if !stmts.is_empty() {
        let _ = wv.eval(&format!("(() => {{{stmts}}})();"));
      }
    }
  }

  fn pick_best_quota_locked(&self, st: &InnerState, excluding: Option<&str>) -> Option<String> {
    let mut cands: Vec<(MuseAccountRecord, AccountQuotaEval)> = st
      .store
      .accounts
      .iter()
      .filter(|a| {
        Some(a.id.as_str()) != excluding
          && a.auth_state != "logged_out"
          && !st.account_errors.contains_key(&a.id)
      })
      .map(|a| (a.clone(), evaluate_account_quota(a)))
      .collect();
    cands.sort_by_key(|(_, e)| (e.tier, e.effective_used_percent));
    cands.first().map(|(a, _)| a.id.clone())
  }

  async fn build_backup_payload(&self) -> BackupPayload {
    let st = self.inner.lock().await;
    BackupPayload {
      version: 1,
      exported_at_ms: now_ms(),
      accounts: st.store.accounts.clone(),
      account_cookies: HashMap::new(),
      group_chats: st.store.group_chats.clone(),
      external_agents: st.store.external_agents.clone(),
      skills: st.store.skills.clone(),
      plugins: st.store.plugins.clone(),
      site_adapter_overrides: st.store.site_adapter_overrides.clone(),
    }
  }

  async fn merge_backup_payload(&self, app: &AppHandle, payload: BackupPayload) -> SyncImportSummary {
    let mut s = SyncImportSummary {
      added_accounts: 0,
      updated_accounts: 0,
      imported_cookie_accounts: 0,
      merged_groups: 0,
      merged_external_agents: 0,
      merged_skills: 0,
      merged_plugins: 0,
      notes: vec![],
    };
    {
      let mut st = self.inner.lock().await;
      // Akun existing yang proxy/timezone-nya berubah karena impor:
      // view hangatnya wajib ditutup supaya tidak terus jalan dengan
      // konfigurasi lama (mis. lewat IP rumah) diam-diam.
      let mut close_view_ids: Vec<String> = Vec::new();
      for mut acc in payload.accounts {
        // Proxy masuk dinormalisasi/divalidasi seperti input manual.
        let proxy_valid = match normalize_account_proxy(acc.proxy_url.as_deref()) {
          Ok(normalized) => {
            acc.proxy_url = normalized;
            true
          }
          Err(_) => {
            s.notes.push(format!(
              "Akun {}: proxy dari backup tidak valid, tidak dipasang.",
              acc.alias
            ));
            acc.proxy_url = None;
            false
          }
        };
        // Timezone masuk divalidasi format IANA sederhana.
        if let Some(tz) = acc.timezone.clone() {
          if let Ok(normalized) = normalize_timezone(Some(&tz)) {
            acc.timezone = normalized;
          } else {
            s.notes.push(format!(
              "Akun {}: timezone dari backup tidak dikenal, tidak dipasang.",
              acc.alias
            ));
            acc.timezone = None;
          }
        }
        if let Some(ex) = st.store.accounts.iter_mut().find(|a| a.id == acc.id) {
          if ex.email.is_none() { ex.email = acc.email; }
          if ex.proxy_url.is_none() && acc.proxy_url.is_some() {
            ex.proxy_url = acc.proxy_url;
            close_view_ids.push(ex.id.clone());
          }
          if ex.timezone.is_none() && acc.timezone.is_some() {
            ex.timezone = acc.timezone;
            if !close_view_ids.contains(&ex.id) {
              close_view_ids.push(ex.id.clone());
            }
          }
          s.updated_accounts += 1;
        } else if !proxy_valid {
          // Akun baru berproxy tidak valid jangan dipasang apa adanya dan
          // jangan pula dibuat tanpa proxy (itu berarti jalan lewat IP
          // rumah diam-diam): lewati akun ini, catat di ringkasan.
          s.notes.push(format!(
            "Akun {} dilewati karena proxy backup tidak valid; perbaiki proxy lalu impor lagi.",
            acc.alias
          ));
        } else {
          st.store.accounts.push(acc);
          s.added_accounts += 1;
        }
      }
      for id in close_view_ids {
        Self::close_account_view_locked(app, &self.popup_registry, &mut st, &id);
      }
      for e in payload.external_agents {
        if !st.store.external_agents.iter().any(|x| x.id == e.id) {
          st.store.external_agents.push(e);
          s.merged_external_agents += 1;
        }
      }
      for g in payload.group_chats {
        if !st.store.group_chats.iter().any(|x| x.id == g.id) {
          st.store.group_chats.push(g);
          s.merged_groups += 1;
        }
      }
      for sk in payload.skills {
        if !st.store.skills.iter().any(|x| x.slug == sk.slug) {
          st.store.skills.push(sk);
          s.merged_skills += 1;
        }
      }
      for pl in payload.plugins {
        if !pl.builtin && !st.store.plugins.iter().any(|x| x.id == pl.id) {
          st.store.plugins.push(pl);
          s.merged_plugins += 1;
        }
      }
      st.store.plugins = ensure_builtin_plugins(st.store.plugins.clone());
      if st.active_account_id.is_none() {
        st.active_account_id = st.store.accounts.first().map(|a| a.id.clone());
      }
      if !s.notes.is_empty() {
        st.notice = Some(format!("Impor backup: {}", s.notes.join(" ")));
      }
    }
    self.sync_plugins_to_all(app).await;
    s
  }

  // ---- Group Chat Engine ----
  fn eligible_members_locked(st: &InnerState, group: &GroupChatRecord) -> Vec<EligibleMember> {
    let mut out = Vec::new();
    for m in &group.members {
      if m.kind == "muse" {
        if let Some(acc) = st.store.accounts.iter().find(|a| a.id == m.id) {
          if acc.auth_state != "logged_out" && !st.account_errors.contains_key(&acc.id) {
            out.push(EligibleMember {
              key: m.clone(),
              alias: acc.alias.clone(),
            });
          }
        }
      } else if let Some(ext) = st.store.external_agents.iter().find(|e| e.id == m.id) {
        out.push(EligibleMember {
          key: m.clone(),
          alias: ext.name.clone(),
        });
      }
    }
    out
  }

  fn pick_auto_channel_locked(
    st: &InnerState,
    group: &GroupChatRecord,
    channel: &str,
    eligible: &[EligibleMember],
    excluded: &[MemberKey],
  ) -> Result<EligibleMember, String> {
    let now = now_ms();
    let mut usable: Vec<(EligibleMember, bool, bool, AccountQuotaEval, i64)> = Vec::new();
    for m in eligible.iter().filter(|m| m.key.kind == channel && !excluded.contains(&m.key)) {
      let ev = if m.key.kind == "muse" {
        let Some(acc) = st.store.accounts.iter().find(|a| a.id == m.key.id) else { continue };
        evaluate_account_quota(acc)
      } else {
        AccountQuotaEval { depleted: false, sticky_ok: true, tier: 3, effective_used_percent: 50 }
      };
      if ev.depleted { continue; }
      let k = m.key.key_id();
      usable.push((
        m.clone(),
        st.cooldown_until_ms.get(&k).copied().unwrap_or(0) > now,
        st.busy_members.contains(&k),
        ev,
        st.last_assigned_ms.get(&k).copied().unwrap_or(0),
      ));
    }
    if usable.is_empty() {
      return Err(format!("渠道「{channel}」下暂无可用成员"));
    }
    let sticky_k = format!("{}:{channel}", group.id);
    if let Some(sk) = st.sticky_channel_account.get(&sticky_k) {
      if let Some(hit) = usable.iter().find(|u| &u.0.key == sk && !u.1 && !u.2 && u.3.sticky_ok) {
        return Ok(hit.0.clone());
      }
    }
    usable.sort_by_key(|u| (u.1, u.2, u.3.tier, u.3.effective_used_percent, u.4));
    Ok(usable[0].0.clone())
  }

  async fn send_group_message(
    self: &Arc<Self>,
    app: &AppHandle,
    group_id: String,
    content: String,
    target_members: Option<Vec<MemberKey>>,
    auto_channels: Option<Vec<String>>,
  ) -> Result<ManagerSnapshot, String> {
    if content.is_empty() {
      return Err("发送内容不能为空".into());
    }
    let (workflow_mode, jobs) = {
      let mut st = self.inner.lock().await;
      let g_idx = st.store.group_chats.iter().position(|g| g.id == group_id).ok_or("未找到群聊")?;
      let g_clone = st.store.group_chats[g_idx].clone();
      let eligible = Self::eligible_members_locked(&st, &g_clone);
      if eligible.is_empty() {
        return Err("当前群聊没有可用的在线成员".into());
      }
      let parsed = parse_at_mentions(&content, &eligible);
      // Maksud eksplisit user: mention, target pilihan, atau kanal auto.
      // Bila maksud itu tidak menghasilkan penerima valid, itu error
      // jelas — bukan diam-diam broadcast ke semua anggota.
      let has_explicit_intent = parsed.mention_all
        || !parsed.keys.is_empty()
        || !parsed.channels.is_empty()
        || target_members.as_ref().map(|v| !v.is_empty()).unwrap_or(false)
        || auto_channels.as_ref().map(|v| !v.is_empty()).unwrap_or(false)
        || content
          .char_indices()
          .any(|(idx, c)| {
            c == '@'
              && content[idx + c.len_utf8()..]
                .chars()
                .next()
                .map(|n| n.is_alphanumeric() || n == '_')
                .unwrap_or(false)
          });
      let mut dispatch_list: Vec<(EligibleMember, Option<String>)> = Vec::new();
      if parsed.mention_all {
        dispatch_list = eligible.iter().cloned().map(|m| (m, None)).collect();
      } else {
        let explicit = if !parsed.keys.is_empty() { parsed.keys } else { target_members.unwrap_or_default() };
        for k in explicit {
          if let Some(hit) = eligible.iter().find(|m| m.key == k) {
            if !dispatch_list.iter().any(|(d, _)| d.key == k) {
              dispatch_list.push((hit.clone(), None));
            }
          }
        }
        let mut all_ch = auto_channels.unwrap_or_default();
        for ch in parsed.channels {
          if !all_ch.contains(&ch) { all_ch.push(ch); }
        }
        for ch in all_ch {
          if !dispatch_list.iter().any(|(d, _)| d.key.kind == ch) {
            let excl: Vec<MemberKey> = dispatch_list.iter().map(|(d, _)| d.key.clone()).collect();
            let picked = Self::pick_auto_channel_locked(&st, &g_clone, &ch, &eligible, &excl)?;
            st.last_assigned_ms.insert(picked.key.key_id(), now_ms());
            dispatch_list.push((picked, Some(ch)));
          }
        }
        if dispatch_list.is_empty() {
          if has_explicit_intent {
            return Err(
              "Mention/target tidak cocok dengan anggota grup yang tersedia (mungkin logout, error, atau bukan anggota). Pesan tidak dikirim ke siapa pun."
                .into(),
            );
          }
          dispatch_list = eligible.iter().cloned().map(|m| (m, None)).collect();
        }
      }

      let ts = now_ms();
      let targets: Vec<MemberKey> = dispatch_list.iter().map(|(m, _)| m.key.clone()).collect();
      st.store.group_chats[g_idx].messages.push(GroupChatMessage {
        id: uuid::Uuid::new_v4().to_string(),
        role: "user".into(),
        sender: None,
        sender_name: "Saya".into(),
        content: content.clone(),
        created_at_ms: ts,
        status: "done".into(),
        targets,
        error: None,
        stage_label: None,
        hop_depth: 0,
        auto_routed_channel: None,
      });

      let total = dispatch_list.len();
      let mut jobs: Vec<(EligibleMember, String, Option<String>)> = Vec::new();
      for (idx, (m, auto_ch)) in dispatch_list.into_iter().enumerate() {
        let stage = if g_clone.workflow_mode == "review" && total >= 2 {
          if idx == 0 { Some("Draf Awal".into()) }
          else if idx == total - 1 && total >= 3 { Some("Final Terpadu".into()) }
          else { Some("Tinjauan Silang".into()) }
        } else {
          None
        };
        let mid = uuid::Uuid::new_v4().to_string();
        st.store.group_chats[g_idx].messages.push(GroupChatMessage {
          id: mid.clone(),
          role: "assistant".into(),
          sender: Some(m.key.clone()),
          sender_name: m.alias.clone(),
          content: String::new(),
          created_at_ms: ts + (idx as i64) + 1,
          status: "queued".into(),
          targets: vec![],
          error: None,
          stage_label: stage,
          hop_depth: 0,
          auto_routed_channel: auto_ch.clone(),
        });
        jobs.push((m, mid, auto_ch));
      }
      (g_clone.workflow_mode, jobs)
    };
    let snap = self.persist_and_emit(app).await;

    let mgr = Arc::clone(self);
    let app_c = app.clone();
    if workflow_mode == "review" && jobs.len() >= 2 {
      tauri::async_runtime::spawn(async move {
        mgr.run_review_pipeline(&app_c, &group_id, &content, jobs).await;
      });
    } else {
      for (member, msg_id, auto_ch) in jobs {
        let m_c = Arc::clone(&mgr);
        let a_c = app_c.clone();
        let gid_c = group_id.clone();
        let raw_c = content.clone();
        tauri::async_runtime::spawn(async move {
          let _ = m_c
            .run_member_turn_with_failover(&a_c, &gid_c, member, &msg_id, &raw_c, None, 0, auto_ch, DEFAULT_TURN_TIMEOUT_SECS)
            .await;
        });
      }
    }
    Ok(snap)
  }

  async fn retry_group_message(
    self: &Arc<Self>,
    app: &AppHandle,
    group_id: String,
    message_id: String,
  ) -> Result<ManagerSnapshot, String> {
    let (member, raw_content, auto_ch) = {
      let mut st = self.inner.lock().await;
      let g_idx = st.store.group_chats.iter().position(|g| g.id == group_id).ok_or("未找到群聊")?;
      let m_idx = st.store.group_chats[g_idx]
        .messages
        .iter()
        .position(|m| m.id == message_id && m.role == "assistant")
        .ok_or("未找到可重试消息")?;
      let sender = st.store.group_chats[g_idx].messages[m_idx].sender.clone().ok_or("缺少发送者")?;
      let alias = st.store.group_chats[g_idx].messages[m_idx].sender_name.clone();
      let auto_ch = st.store.group_chats[g_idx].messages[m_idx].auto_routed_channel.clone();
      let user_content = st.store.group_chats[g_idx].messages[..m_idx]
        .iter()
        .rev()
        .find(|m| m.role == "user")
        .map(|m| m.content.clone())
        .unwrap_or_default();
      if user_content.is_empty() {
        return Err("缺少原始提问".into());
      }
      st.store.group_chats[g_idx].messages[m_idx].status = "queued".into();
      st.store.group_chats[g_idx].messages[m_idx].content.clear();
      st.store.group_chats[g_idx].messages[m_idx].error = None;
      (EligibleMember { key: sender, alias }, user_content, auto_ch)
    };
    let snap = self.persist_and_emit(app).await;
    let mgr = Arc::clone(self);
    let app_c = app.clone();
    tauri::async_runtime::spawn(async move {
      let _ = mgr
        .run_member_turn_with_failover(&app_c, &group_id, member, &message_id, &raw_content, None, 0, auto_ch, DEFAULT_TURN_TIMEOUT_SECS)
        .await;
    });
    Ok(snap)
  }

  async fn update_msg(
    &self,
    app: &AppHandle,
    group_id: &str,
    msg_id: &str,
    status: Option<&str>,
    content: Option<String>,
    error: Option<Option<String>>,
    persist: bool,
  ) {
    {
      let mut st = self.inner.lock().await;
      if let Some(g) = st.store.group_chats.iter_mut().find(|g| g.id == group_id) {
        if let Some(m) = g.messages.iter_mut().find(|m| m.id == msg_id) {
          if let Some(s) = status { m.status = s.into(); }
          if let Some(c) = content { m.content = c; }
          if let Some(e) = error { m.error = e; }
        }
      }
    }
    if persist {
      self.persist_and_emit(app).await;
    } else {
      self.emit_snapshot(app).await;
    }
  }

  async fn run_review_pipeline(
    self: &Arc<Self>,
    app: &AppHandle,
    group_id: &str,
    raw_content: &str,
    jobs: Vec<(EligibleMember, String, Option<String>)>,
  ) {
    let draft_job = &jobs[0];
    let draft_instr = build_review_stage_instruction("draft", "", &draft_job.0.alias, &[]);
    let Some((draft_m, draft_reply)) = self
      .run_member_turn_with_failover(
        app,
        group_id,
        draft_job.0.clone(),
        &draft_job.1,
        raw_content,
        Some(&draft_instr),
        0,
        draft_job.2.clone(),
        DEFAULT_TURN_TIMEOUT_SECS,
      )
      .await
    else {
      for rest in jobs.iter().skip(1) {
        self.update_msg(app, group_id, &rest.1, Some("error"), None, Some(Some("初稿失败，评审已跳过".into())), true).await;
      }
      return;
    };
    let has_synth = jobs.len() >= 3;
    let crit_slice = if has_synth { &jobs[1..jobs.len() - 1] } else { &jobs[1..] };
    let crit_instr = build_review_stage_instruction("critique", &draft_reply, &draft_m.alias, &[]);
    let mut critiques = Vec::new();
    for cj in crit_slice {
      if let Some((cm, cr)) = self
        .run_member_turn_with_failover(app, group_id, cj.0.clone(), &cj.1, raw_content, Some(&crit_instr), 0, cj.2.clone(), DEFAULT_TURN_TIMEOUT_SECS)
        .await
      {
        critiques.push((cm.alias, cr));
      }
    }
    if has_synth {
      if let Some(synth_job) = jobs.last() {
        let synth_instr = build_review_stage_instruction("synthesis", &draft_reply, &draft_m.alias, &critiques);
        let _ = self
          .run_member_turn_with_failover(app, group_id, synth_job.0.clone(), &synth_job.1, raw_content, Some(&synth_instr), 0, synth_job.2.clone(), DEFAULT_TURN_TIMEOUT_SECS)
          .await;
      }
    }
  }

  #[allow(clippy::too_many_arguments)]
  async fn run_member_turn_with_failover(
    self: &Arc<Self>,
    app: &AppHandle,
    group_id: &str,
    member: EligibleMember,
    msg_id: &str,
    raw_content: &str,
    stage_instr: Option<&str>,
    hop_depth: i32,
    auto_ch: Option<String>,
    turn_timeout_secs: u64,
  ) -> Option<(EligibleMember, String)> {
    if let MemberTurnOutcome::Reply(reply) = self
      .run_single_member_turn(app, group_id, &member, msg_id, raw_content, stage_instr, hop_depth, turn_timeout_secs)
      .await
    {
      let mut st = self.inner.lock().await;
      st.sticky_channel_account.insert(format!("{group_id}:{}", member.key.kind), member.key.clone());
      st.cooldown_until_ms.remove(&member.key.key_id());
      return Some((member, reply));
    }
    {
      let mut st = self.inner.lock().await;
      st.cooldown_until_ms.insert(member.key.key_id(), now_ms() + AUTO_ROUTE_COOLDOWN_MS);
    }
    let ch = auto_ch?;
    let next_m = {
      let mut st = self.inner.lock().await;
      let g = st.store.group_chats.iter().find(|g| g.id == group_id)?.clone();
      let eligible = Self::eligible_members_locked(&st, &g);
      let picked = Self::pick_auto_channel_locked(&st, &g, &ch, &eligible, &[member.key.clone()]).ok()?;
      st.last_assigned_ms.insert(picked.key.key_id(), now_ms());
      if let Some(gr) = st.store.group_chats.iter_mut().find(|g| g.id == group_id) {
        if let Some(m) = gr.messages.iter_mut().find(|m| m.id == msg_id) {
          m.sender = Some(picked.key.clone());
          m.sender_name = picked.alias.clone();
          m.status = "queued".into();
          m.content.clear();
          m.error = None;
        }
      }
      picked
    };
    self.persist_and_emit(app).await;
    if let MemberTurnOutcome::Reply(reply2) = self
      .run_single_member_turn(app, group_id, &next_m, msg_id, raw_content, stage_instr, hop_depth, turn_timeout_secs)
      .await
    {
      return Some((next_m, reply2));
    }
    None
  }

  #[allow(clippy::too_many_arguments)]
  async fn run_single_member_turn(
    self: &Arc<Self>,
    app: &AppHandle,
    group_id: &str,
    member: &EligibleMember,
    msg_id: &str,
    raw_content: &str,
    stage_instr: Option<&str>,
    hop_depth: i32,
    turn_timeout_secs: u64,
  ) -> MemberTurnOutcome {
    let busy_key = member.key.key_id();
    {
      let mut st = self.inner.lock().await;
      *st.in_flight_group_counts.entry(busy_key.clone()).or_insert(0) += 1;
      st.busy_members.insert(busy_key.clone());
    }
    loop {
      let acquired = {
        let mut st = self.inner.lock().await;
        if !st.active_member_turns.contains(&busy_key) {
          st.active_member_turns.insert(busy_key.clone());
          true
        } else {
          false
        }
      };
      if acquired { break; }
      tokio::time::sleep(Duration::from_millis(250)).await;
    }

    let result = self
      .execute_member_turn_inner(app, group_id, member, msg_id, raw_content, stage_instr, hop_depth, turn_timeout_secs)
      .await;

    {
      let mut st = self.inner.lock().await;
      st.active_member_turns.remove(&busy_key);
      if let Some(c) = st.in_flight_group_counts.get_mut(&busy_key) {
        *c = c.saturating_sub(1);
        if *c == 0 {
          st.in_flight_group_counts.remove(&busy_key);
          st.busy_members.remove(&busy_key);
        }
      }
      Self::apply_layout_locked(app, &mut st);
    }
    result
  }

  #[allow(clippy::too_many_arguments)]
  async fn execute_member_turn_inner(
    self: &Arc<Self>,
    app: &AppHandle,
    group_id: &str,
    member: &EligibleMember,
    msg_id: &str,
    raw_content: &str,
    stage_instr: Option<&str>,
    hop_depth: i32,
    turn_timeout_secs: u64,
  ) -> MemberTurnOutcome {
    let (prompts, fp, sync_key, ext_agent, adapter_overrides) = {
      let st = self.inner.lock().await;
      let Some(g) = st.store.group_chats.iter().find(|g| g.id == group_id).cloned() else {
        return MemberTurnOutcome::Failed;
      };
      let eligible = Self::eligible_members_locked(&st, &g);
      let role = g.member_roles.iter().find(|r| r.member == member.key).map(|r| r.role.as_str()).unwrap_or("");
      let skills_fp = g.shared_skills.iter().filter(|s| s.enabled).map(|s| s.name.as_str()).collect::<Vec<_>>().join(",");
      let fp = format!("{}|{skills_fp}|{role}", g.shared_context);
      let sync_key = format!("{group_id}|{}", member.key.key_id());
      let include_k = member.key.kind != "muse" || st.group_context_synced.get(&sync_key).map(String::as_str) != Some(fp.as_str());
      let prompts = build_group_member_prompt(&g, &member.key, &member.alias, &eligible, raw_content, stage_instr, include_k, hop_depth);
      let ext = st.store.external_agents.iter().find(|e| e.id == member.key.id).cloned();
      (prompts, fp, sync_key, ext, st.store.site_adapter_overrides.clone())
    };

    self.update_msg(app, group_id, msg_id, Some("sending"), None, Some(None), false).await;

    if member.key.kind == "api" || member.key.kind == "cli" {
      let Some(ext) = ext_agent else {
        self.update_msg(app, group_id, msg_id, Some("error"), None, Some(Some("外部成员已被删除".into())), true).await;
        return MemberTurnOutcome::Failed;
      };
      let turn_fut = async {
        if ext.kind == "openai_api" {
          execute_openai_api_turn(&ext, &prompts.system_prompt, &prompts.user_prompt, |_| {}).await
        } else {
          execute_local_cli_turn(&ext, &prompts.combined_web_prompt, |_| {}).await
        }
      };
      match tokio::time::timeout(Duration::from_secs(turn_timeout_secs.max(10)), turn_fut).await {
        Err(_) => {
          // Prompt sudah terkirim; agen mungkin masih bekerja.
          self
            .update_msg(
              app,
              group_id,
              msg_id,
              Some("error"),
              None,
              Some(Some("等待回复超时 (batas waktu giliran habis)".into())),
              true,
            )
            .await;
          return MemberTurnOutcome::TimeoutAfterSend;
        }
        Ok(Ok(reply)) => {
          self.update_msg(app, group_id, msg_id, Some("done"), Some(reply.clone()), Some(None), true).await;
          return MemberTurnOutcome::Reply(reply);
        }
        Ok(Err(e)) => {
          self.update_msg(app, group_id, msg_id, Some("error"), None, Some(Some(e)), true).await;
          return MemberTurnOutcome::Failed;
        }
      }
    }

    let label = match self.ensure_account_view(app, &member.key.id, false).await {
      Ok(l) => l,
      Err(e) => {
        self.update_msg(app, group_id, msg_id, Some("error"), None, Some(Some(e)), true).await;
        return MemberTurnOutcome::Failed;
      }
    };
    let Some(wv) = app.get_webview(&label) else {
      return MemberTurnOutcome::Failed;
    };
    let _ = wv.eval("window.__museSetBgSuspended && window.__museSetBgSuspended(false);");
    for _ in 0..40 {
      if self.inner.lock().await.warm_pool.get(&member.key.id).map(|e| e.ready).unwrap_or(false) {
        break;
      }
      tokio::time::sleep(Duration::from_millis(350)).await;
    }

    let _ = Self::eval_json(&wv, muse_scripts::WAKE_GROUP_WEBVIEW_JS).await;
    tokio::time::sleep(Duration::from_millis(380)).await;
    let host = wv.url().ok().and_then(|u| u.host_str().map(String::from)).unwrap_or_else(|| "muse.ai".into());
    let adapter = resolve_adapter_for_host(&adapter_overrides, &host);
    let job_id = format!("job_{}", &uuid::Uuid::new_v4().to_string()[..8]);
    let send_js = muse_scripts::build_group_send_js(&adapter, &job_id, &prompts.combined_web_prompt);

    let mut send_obj = Value::Null;
    for attempt in 0..20 {
      if let Some(v) = Self::eval_json(&wv, &send_js).await {
        let ok = v.get("ok").and_then(|b| b.as_bool()).unwrap_or(false);
        let st = v.get("status").and_then(|s| s.as_str()).unwrap_or("error").to_string();
        send_obj = v;
        if ok || (st != "no_composer" && st != "retry_soon") || attempt == 19 {
          break;
        }
      }
      tokio::time::sleep(Duration::from_millis(500)).await;
    }

    if send_obj.get("ok").and_then(|b| b.as_bool()) != Some(true) {
      let st = send_obj.get("status").and_then(|s| s.as_str()).unwrap_or("error");
      let final_st = if st == "needs_auth" || st == "logged_out" { "needs_auth" } else { "error" };
      let err = send_obj.get("error").and_then(|s| s.as_str()).unwrap_or("发送失败").to_string();
      self.update_msg(app, group_id, msg_id, Some(final_st), None, Some(Some(err)), true).await;
      return MemberTurnOutcome::Failed;
    }

    {
      self.inner.lock().await.group_context_synced.insert(sync_key, fp);
    }
    self.update_msg(app, group_id, msg_id, Some("streaming"), Some(String::new()), Some(None), false).await;

    let poll_js = muse_scripts::build_group_poll_js(&adapter, &job_id, &member.alias);
    let mut last_real = String::new();
    let mut last_disp = String::new();
    let poll_rounds = ((turn_timeout_secs.max(10) * 1000) / 450).max(1);
    for _ in 0..poll_rounds {
      tokio::time::sleep(Duration::from_millis(450)).await;
      let Some(p) = Self::eval_json(&wv, &poll_js).await else { continue };
      let state = p.get("state").and_then(|s| s.as_str()).unwrap_or("streaming");
      let transient = p.get("transient").and_then(|b| b.as_bool()).unwrap_or(false);
      let txt = p.get("text").and_then(|s| s.as_str()).unwrap_or("").trim().to_string();
      if state == "streaming" {
        if !transient && !txt.is_empty() {
          last_real = txt.clone();
          if txt != last_disp {
            last_disp = txt.clone();
            self.update_msg(app, group_id, msg_id, Some("streaming"), Some(txt), None, false).await;
          }
        } else if transient && last_real.is_empty() && !txt.is_empty() && txt != last_disp {
          last_disp = txt.clone();
          self.update_msg(app, group_id, msg_id, Some("streaming"), Some(txt), None, false).await;
        }
      } else if state == "done" {
        let final_txt = if !txt.is_empty() { txt } else { last_real };
        self.update_msg(app, group_id, msg_id, Some("done"), Some(final_txt.clone()), Some(None), true).await;
        return MemberTurnOutcome::Reply(final_txt);
      } else {
        let final_st = if state == "needs_auth" { "needs_auth" } else { "error" };
        let err = p.get("error").and_then(|s| s.as_str()).unwrap_or("回复异常").to_string();
        self.update_msg(app, group_id, msg_id, Some(final_st), Some(last_real), Some(Some(err)), true).await;
        return MemberTurnOutcome::Failed;
      }
    }
    // Timeout sesudah prompt terkirim: teks parsial disimpan sebagai
    // isi pesan error, BUKAN dianggap selesai — agen lama mungkin masih
    // bekerja menyelesaikan tugas yang sama.
    self
      .update_msg(
        app,
        group_id,
        msg_id,
        Some("error"),
        Some(last_real),
        Some(Some("等待回复超时 (batas waktu giliran habis, agen mungkin masih bekerja)".into())),
        true,
      )
      .await;
    MemberTurnOutcome::TimeoutAfterSend
  }

  // ---- Mode Produksi Otomatis (mandor antrean) ----
  // Satu loop per grup (kunci production_loops), satu pekerja aktif pada
  // satu waktu. State persisten di GroupChatRecord.production_state.
  // Folder Drive + STATUS bersama adalah sumber kebenaran; aplikasi tidak
  // mengakses Drive, agen melapor dengan format baku yang di-parse di sini.

  fn prod_today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
  }

  fn prod_now_hhmm() -> String {
    chrono::Local::now().format("%H:%M").to_string()
  }

  async fn prod_mutate<F>(&self, app: &AppHandle, group_id: &str, f: F)
  where
    F: FnOnce(&mut GroupChatRecord),
  {
    {
      let mut st = self.inner.lock().await;
      if let Some(g) = st.store.group_chats.iter_mut().find(|g| g.id == group_id) {
        f(g);
        g.production_state.updated_at_ms = now_ms();
      }
    }
    self.persist_and_emit(app).await;
  }

  async fn prod_snapshot(&self, group_id: &str) -> Option<GroupChatRecord> {
    let st = self.inner.lock().await;
    st.store.group_chats.iter().find(|g| g.id == group_id).cloned()
  }

  fn prod_pin_progress(g: &mut GroupChatRecord, progress: &str) {
    let p = progress.trim();
    if p.is_empty() {
      return;
    }
    g.production_state.last_progress = p.to_string();
    if !g.shared_context.trim().is_empty() {
      g.shared_context.push_str("\n\n");
    }
    g.shared_context.push_str(&format!("[Produksi] {p}"));
    // konteks bersama yang diinjeksi ke prompt dibatasi 3.600 karakter;
    // jaga ekornya saja supaya progres terbaru selalu ikut.
    let total = g.shared_context.chars().count();
    if total > 3400 {
      g.shared_context = g.shared_context.chars().skip(total - 3400).collect();
    }
  }

  async fn prod_append_summary(&self, app: &AppHandle, group_id: &str, text: &str) {
    let text = text.to_string();
    self
      .prod_mutate(app, group_id, |g| {
        g.production_state.summary = text.clone();
        g.messages.push(GroupChatMessage {
          id: uuid::Uuid::new_v4().to_string(),
          role: "user".into(),
          sender: None,
          sender_name: "Produksi Otomatis".into(),
          content: text,
          created_at_ms: now_ms(),
          status: "done".into(),
          targets: vec![],
          error: None,
          stage_label: Some("Produksi".into()),
          hop_depth: 0,
          auto_routed_channel: None,
        });
      })
      .await;
  }

  /// Kirim satu tugas ke satu anggota dan TUNGGU balasannya (beda dari
  /// send_group_message yang spawn paralel). Inilah kunci anti-dobel:
  /// loop produksi hanya lanjut sesudah giliran ini selesai/gagal.
  async fn prod_dispatch_turn(
    self: &Arc<Self>,
    app: &AppHandle,
    group_id: &str,
    member: &EligibleMember,
    content: &str,
    stage_label: &str,
    turn_timeout_secs: u64,
  ) -> MemberTurnOutcome {
    let msg_id = uuid::Uuid::new_v4().to_string();
    {
      let mut st = self.inner.lock().await;
      let Some(g) = st.store.group_chats.iter_mut().find(|g| g.id == group_id) else {
        return MemberTurnOutcome::Failed;
      };
      let ts = now_ms();
      g.messages.push(GroupChatMessage {
        id: uuid::Uuid::new_v4().to_string(),
        role: "user".into(),
        sender: None,
        sender_name: "Produksi Otomatis".into(),
        content: content.to_string(),
        created_at_ms: ts,
        status: "done".into(),
        targets: vec![member.key.clone()],
        error: None,
        stage_label: Some(stage_label.to_string()),
        hop_depth: 0,
        auto_routed_channel: None,
      });
      g.messages.push(GroupChatMessage {
        id: msg_id.clone(),
        role: "assistant".into(),
        sender: Some(member.key.clone()),
        sender_name: member.alias.clone(),
        content: String::new(),
        created_at_ms: ts + 1,
        status: "queued".into(),
        targets: vec![],
        error: None,
        stage_label: Some(stage_label.to_string()),
        hop_depth: 0,
        auto_routed_channel: None,
      });
    }
    self.persist_and_emit(app).await;
    self
      .run_single_member_turn(app, group_id, member, &msg_id, content, None, 0, turn_timeout_secs)
      .await
  }

  fn prod_eligible(st: &InnerState, group: &GroupChatRecord, key: &MemberKey) -> Option<EligibleMember> {
    Self::eligible_members_locked(st, group).into_iter().find(|m| &m.key == key)
  }

  /// Pemanggil (productionControl/penjadwal) wajib mereservasi slot
  /// production_loops lebih dulu secara sinkron; fungsi ini melepasnya
  /// sesudah loop selesai.
  async fn run_production_loop(self: &Arc<Self>, app: &AppHandle, group_id: &str, fresh: bool) {
    self.run_production_inner(app, group_id, fresh).await;
    let mut st = self.inner.lock().await;
    st.production_loops.remove(group_id);
  }

  async fn run_production_inner(self: &Arc<Self>, app: &AppHandle, group_id: &str, fresh: bool) {
    let Some(group) = self.prod_snapshot(group_id).await else { return };
    let cfg = group.production_config.clone();
    if !cfg.enabled {
      return;
    }
    let target = cfg.daily_target.clamp(1, 100);
    let timeout_secs = (cfg.turn_timeout_mins.clamp(1, 240) as u64) * 60;
    let (drive_link, drive_instruction) = {
      let st = self.inner.lock().await;
      (
        st.store.settings.drive_shared_link.trim().to_string(),
        st.store.settings.drive_instruction.clone(),
      )
    };
    let folder = if cfg.drive_folder.trim().is_empty() {
      if drive_link.is_empty() {
        "folder Drive bersama produksi".to_string()
      } else {
        drive_link.clone()
      }
    } else {
      cfg.drive_folder.trim().to_string()
    };

    if fresh {
      self
        .prod_mutate(app, group_id, |g| {
          g.production_state = GroupProductionState {
            status: "running".into(),
            phase: "storyboard".into(),
            run_date: Self::prod_today(),
            // Run fresh (manual maupun terjadwal) mengisi tanggal
            // terjadwal hari ini supaya penjadwal tidak memulai run
            // kedua di hari yang sama.
            last_scheduled_date: Self::prod_today(),
            items: vec![],
            current_item_id: None,
            current_worker: None,
            last_progress: String::new(),
            summary: String::new(),
            updated_at_ms: now_ms(),
          };
        })
        .await;
    } else {
      self
        .prod_mutate(app, group_id, |g| {
          g.production_state.status = "running".into();
          if g.production_state.run_date.is_empty() {
            g.production_state.run_date = Self::prod_today();
          }
          // item yang tertinggal "working" sesudah restart/jeda tidak
          // diulang diam-diam: kembalikan pending, prompt anti-dobel
          // menyuruh pekerja mengecek folder/STATUS dulu.
          for it in g.production_state.items.iter_mut() {
            if it.status == "working" {
              it.status = "pending".into();
              it.note = "dilanjutkan sesudah jeda/restart — cek folder dulu".into();
            }
          }
        })
        .await;
    }

    // ---- Tahap storyboard ----
    let phase = self
      .prod_snapshot(group_id)
      .await
      .map(|g| g.production_state.phase)
      .unwrap_or_default();
    if phase == "storyboard" {
      let sb_key = cfg
        .storyboard_member
        .clone()
        .or_else(|| cfg.worker_members.first().cloned());
      let Some(sb_key) = sb_key else {
        self.prod_needs_check(app, group_id, "Akun storyboard belum dipilih di pengaturan produksi.").await;
        return;
      };
      let member = {
        let st = self.inner.lock().await;
        let Some(g) = st.store.group_chats.iter().find(|g| g.id == group_id) else { return };
        Self::prod_eligible(&st, g, &sb_key)
      };
      let Some(member) = member else {
        self.prod_needs_check(app, group_id, "Akun storyboard tidak tersedia (logout/error/bukan anggota grup).").await;
        return;
      };
      let template = if cfg.storyboard_task.trim().is_empty() {
        "Riset topik hari ini, lalu buat {target} storyboard video. Upload tiap storyboard ke Google Drive bersama {folder} subfolder 02-siap-produksi dan perbarui STATUS bersama di folder itu.".to_string()
      } else {
        cfg.storyboard_task.clone()
      };
      let task = fill_production_template(&template, "", 0, target, &folder, "");
      let prompt = format!(
        "{task}\n\nPENTING anti-dobel: sebelum membuat, cek STATUS bersama dan isi folder {folder}. Bila storyboard hari ini sudah ada, JANGAN buat ulang — laporkan ITEM yang sudah ada itu.\nLaporkan hasilmu di grup ini dengan format baku persis seperti ini (satu baris ITEM per storyboard):\nPROGRES: <ringkasan singkat>\nITEM: <nama item 1>\nITEM: <nama item 2>\nSTATUS: selesai\nBERIKUTNYA: <langkah berikutnya>\nBila gagal atau tidak jelas, tulis STATUS: gagal atau STATUS: perlu cek dan jelaskan di baris PROGRES."
      );
      self
        .prod_mutate(app, group_id, |g| {
          g.production_state.current_worker = Some(member.key.clone());
          g.production_state.current_item_id = None;
        })
        .await;
      let outcome = self
        .prod_dispatch_turn(app, group_id, &member, &prompt, "Storyboard", timeout_secs)
        .await;
      let reply = match outcome {
        MemberTurnOutcome::Reply(reply) => reply,
        MemberTurnOutcome::TimeoutAfterSend => {
          self
            .prod_needs_check(app, group_id, "Tahap storyboard timeout sesudah prompt terkirim; agen lama mungkin masih bekerja. Cek folder Drive & STATUS bersama dulu, lalu tekan Lanjutkan bila aman atau Mulai untuk run baru.")
            .await;
          return;
        }
        MemberTurnOutcome::Failed => {
          self
            .prod_needs_check(app, group_id, "Tahap storyboard gagal. Cek folder Drive & STATUS bersama, lalu tekan Lanjutkan untuk mencoba lagi atau Mulai untuk run baru.")
            .await;
          return;
        }
      };
      // Parse + simpan hasil DULU sebelum cek still-running: bila user
      // menekan jeda/berhenti saat giliran berjalan, hasil storyboard
      // yang sudah jadi tidak hilang.
      let report = parse_production_report(&reply);
      let progress = report.progress.clone();
      let mut seen: HashSet<String> = HashSet::new();
      let mut labels: Vec<String> = Vec::new();
      for item in &report.items {
        let label = item.trim().to_string();
        if !label.is_empty() && seen.insert(label.to_lowercase()) {
          labels.push(label);
        }
      }
      // Lanjut hanya bila STATUS done dan jumlah ITEM unik persis target.
      // Tanpa ITEM / jumlah tidak pas / status bukan done = perlu cek
      // (tidak ada lagi antrean generik item-01).
      if report.status.as_deref() != Some("done") || labels.len() != target as usize {
        self
          .prod_mutate(app, group_id, |g| {
            Self::prod_pin_progress(g, &progress);
            g.production_state.current_worker = None;
          })
          .await;
        let msg = format!(
          "Tahap storyboard belum bisa dilanjutkan: STATUS {}, ITEM unik {}/{} target. PROGRES: {}",
          report.status.clone().unwrap_or_else(|| "tanpa STATUS baku".into()),
          labels.len(),
          target,
          progress
        );
        self.prod_needs_check(app, group_id, &msg).await;
        return;
      }
      self
        .prod_mutate(app, group_id, |g| {
          Self::prod_pin_progress(g, &progress);
          g.production_state.items = labels
            .iter()
            .enumerate()
            .map(|(i, label)| GroupProductionItem {
              id: format!("item-{}", i + 1),
              label: label.clone(),
              status: "pending".into(),
              worker: None,
              link: String::new(),
              attempts: 0,
              note: String::new(),
            })
            .collect();
          g.production_state.phase = "production".into();
          g.production_state.current_worker = None;
        })
        .await;
      if !self.prod_still_running(group_id).await {
        // Jeda/berhenti pilihan user dipertahankan; antrean storyboard
        // sudah tersimpan dan siap dilanjutkan nanti.
        return;
      }
    }

    // ---- Tahap produksi per item, bergiliran satu per satu ----
    let mut last_worker_idx: i32 = -1;
    loop {
      if !self.prod_still_running(group_id).await {
        return;
      }
      let Some(group) = self.prod_snapshot(group_id).await else { return };
      let state = &group.production_state;
      let Some(item) = state
        .items
        .iter()
        .find(|i| i.status == "pending" || i.status == "working")
        .cloned()
      else {
        let done = state.items.iter().filter(|i| i.status == "done").count();
        let total = state.items.len();
        let links: Vec<String> = state
          .items
          .iter()
          .filter(|i| i.status == "done")
          .map(|i| format!("- {}: {}", i.label, i.link))
          .collect();
        self
          .prod_mutate(app, group_id, |g| {
            g.production_state.status = "done".into();
            g.production_state.phase = "done".into();
            g.production_state.current_item_id = None;
            g.production_state.current_worker = None;
          })
          .await;
        self
          .prod_append_summary(
            app,
            group_id,
            &format!(
              "Produksi selesai: {done}/{total} video.\n{}",
              links.join("\n")
            ),
          )
          .await;
        return;
      };
      if item.attempts >= cfg.max_attempts_per_item.clamp(1, 10) {
        let label = item.label.clone();
        self
          .prod_mutate(app, group_id, |g| {
            if let Some(it) = g.production_state.items.iter_mut().find(|i| i.id == item.id) {
              it.status = "needs_check".into();
            }
          })
          .await;
        self
          .prod_needs_check(
            app,
            group_id,
            &format!("Item \"{label}\" sudah dicoba {} kali tanpa laporan selesai. Cek folder Drive/STATUS, lalu tekan Lanjutkan bila aman diteruskan.", item.attempts),
          )
          .await;
        return;
      }

      // Pilih pekerja berikutnya dalam rotasi; lewati yang kuotanya
      // melewati ambang estafet atau habis.
      let workers = &cfg.worker_members;
      if workers.is_empty() {
        self.prod_needs_check(app, group_id, "Daftar akun pekerja kosong di pengaturan produksi.").await;
        return;
      }
      let mut excluded: Vec<usize> = Vec::new();
      let picked = {
        let st = self.inner.lock().await;
        let Some(g) = st.store.group_chats.iter().find(|g| g.id == group_id) else { return };
        let mut found: Option<(usize, EligibleMember)> = None;
        for _ in 0..workers.len() {
          let idx = next_worker_index(workers.len(), last_worker_idx, &excluded);
          if idx < 0 {
            break;
          }
          let key = &workers[idx as usize];
          let over_quota = if key.kind == "muse" {
            match st.store.accounts.iter().find(|a| a.id == key.id) {
              Some(acc) => {
                let ev = evaluate_account_quota(acc);
                ev.depleted || ev.effective_used_percent > cfg.quota_threshold_percent.clamp(1, 100)
              }
              None => true,
            }
          } else {
            false
          };
          if over_quota {
            excluded.push(idx as usize);
            continue;
          }
          match Self::prod_eligible(&st, g, key) {
            Some(m) => {
              found = Some((idx as usize, m));
              break;
            }
            None => excluded.push(idx as usize),
          }
        }
        found
      };
      let Some((worker_idx, member)) = picked else {
        self
          .prod_needs_check(
            app,
            group_id,
            "Semua akun pekerja melewati ambang kuota estafet, habis, atau tidak tersedia. Antrean berhenti di sini (tidak ada item yang dikerjakan dobel); tekan Lanjutkan sesudah kuota pulih.",
          )
          .await;
        return;
      };
      last_worker_idx = worker_idx as i32;

      let nomor = group
        .production_state
        .items
        .iter()
        .position(|i| i.id == item.id)
        .map(|p| p as i32 + 1)
        .unwrap_or(1);
      let template = if cfg.video_task.trim().is_empty() {
        "Ambil bahan {item} (nomor {nomor} dari {target}) dari Google Drive bersama {folder} subfolder 02-siap-produksi. Pindahkan bahan ke 03-sedang-dikerjakan sebelum mulai, buat videonya, upload hasil ke 04-hasil, pindahkan bahan ke 05-selesai, dan perbarui STATUS bersama.".to_string()
      } else {
        cfg.video_task.clone()
      };
      let last_progress = group.production_state.last_progress.clone();
      let task = fill_production_template(&template, &item.label, nomor, target, &folder, &last_progress);
      // Instruksi Drive bersama (Pengaturan > Umum & Memori) ditambahkan
      // otomatis selama link folder tidak kosong, kecuali template tugas
      // user sudah memuatnya (penanda frasa khas instruksi bawaan, atau
      // gabungan link publik + 04-hasil).
      let drive_block = if drive_link.is_empty() || drive_instruction.trim().is_empty() {
        String::new()
      } else {
        let task_lower = task.to_lowercase();
        let already = task_lower.contains("jangan diandalkan dari tombol save")
          || (task_lower.contains("link publik") && task_lower.contains("04-hasil"));
        if already {
          String::new()
        } else {
          format!(
            "\n\n{}",
            drive_instruction.replace("{folder}", &drive_link)
          )
        }
      };
      let prompt = format!(
        "{task}{drive_block}\n\nPENTING anti-dobel: sebelum mengerjakan, cek STATUS bersama dan isi folder {folder}. Bila item ini sudah dikerjakan akun lain (ada di 03-sedang-dikerjakan) atau hasilnya sudah ada di 04-hasil/05-selesai, JANGAN buat ulang — laporkan STATUS: selesai dengan LINK hasil yang sudah ada, atau STATUS: perlu cek bila tidak jelas.\nProgres terakhir: {last_progress}\n\nLaporkan hasilmu di grup ini dengan format baku persis seperti ini:\nPROGRES: <ringkasan singkat>\nSTATUS: selesai\nLINK: <link Google Drive hasil video>\nBERIKUTNYA: <item berikutnya>\nBila belum selesai tulis STATUS: lanjut, bila gagal STATUS: gagal, bila tidak jelas STATUS: perlu cek."
      );

      let item_id = item.id.clone();
      self
        .prod_mutate(app, group_id, |g| {
          if let Some(it) = g.production_state.items.iter_mut().find(|i| i.id == item_id) {
            it.status = "working".into();
            it.worker = Some(member.key.clone());
            it.attempts += 1;
          }
          g.production_state.current_item_id = Some(item_id.clone());
          g.production_state.current_worker = Some(member.key.clone());
        })
        .await;

      let outcome = self
        .prod_dispatch_turn(app, group_id, &member, &prompt, "Produksi", timeout_secs)
        .await;
      if !self.prod_still_running(group_id).await {
        // Jeda/berhenti ditekan saat giliran berjalan: hasil giliran ini
        // tetap dicatat di bawah sebelum loop berhenti di putaran berikut.
        // (status paused/stopped tidak ditimpa)
      }
      let reply = match outcome {
        MemberTurnOutcome::Reply(reply) => reply,
        MemberTurnOutcome::TimeoutAfterSend => {
          // Timeout sesudah prompt terkirim: agen lama mungkin masih
          // bekerja, jadi item perlu cek dan TIDAK diestafetkan otomatis
          // (anti-dobel). Lanjutkan adalah keputusan eksplisit user.
          self
            .prod_mutate(app, group_id, |g| {
              if let Some(it) = g.production_state.items.iter_mut().find(|i| i.id == item_id) {
                it.status = "needs_check".into();
                it.note = "timeout sesudah prompt terkirim — cek folder/STATUS dulu".into();
              }
              g.production_state.current_item_id = None;
              g.production_state.current_worker = None;
            })
            .await;
          self
            .prod_needs_check(app, group_id, "Giliran pekerja timeout sesudah prompt terkirim; agen lama mungkin masih bekerja. Item ditandai perlu cek dan tidak diestafetkan otomatis. Cek folder Drive/STATUS, lalu tekan Lanjutkan bila aman.")
            .await;
          return;
        }
        MemberTurnOutcome::Failed => {
          // Gagal sebelum/saat pengiriman: item kembali pending dan
          // diestafetkan ke pekerja berikutnya.
          self
            .prod_mutate(app, group_id, |g| {
              if let Some(it) = g.production_state.items.iter_mut().find(|i| i.id == item_id) {
                it.status = "pending".into();
                it.note = "giliran gagal — diestafetkan".into();
              }
              g.production_state.current_item_id = None;
              g.production_state.current_worker = None;
            })
            .await;
          continue;
        }
      };
      let report = parse_production_report(&reply);
      let progress = report.progress.clone();
      match report.status.as_deref() {
        Some("done") => {
          let Some(link) = report.link.clone() else {
            self
              .prod_mutate(app, group_id, |g| {
                Self::prod_pin_progress(g, &progress);
                if let Some(it) = g.production_state.items.iter_mut().find(|i| i.id == item_id) {
                  it.status = "needs_check".into();
                  it.note = "laporan selesai tanpa link Drive".into();
                }
              })
              .await;
            self
              .prod_needs_check(app, group_id, "Ada laporan STATUS: selesai tanpa LINK Drive. Item ditandai perlu cek, tidak diulang diam-diam.")
              .await;
            return;
          };
          // Link yang sama persis dengan item selesai lain ditolak:
          // hampir pasti laporan dobel/salah item.
          let duplicate = self
            .prod_snapshot(group_id)
            .await
            .map(|g| {
              g.production_state
                .items
                .iter()
                .any(|i| i.id != item_id && i.status == "done" && i.link == link)
            })
            .unwrap_or(false);
          if duplicate {
            self
              .prod_mutate(app, group_id, |g| {
                Self::prod_pin_progress(g, &progress);
                if let Some(it) = g.production_state.items.iter_mut().find(|i| i.id == item_id) {
                  it.status = "needs_check".into();
                  it.note = "link sama persis dengan item selesai lain".into();
                }
                g.production_state.current_item_id = None;
                g.production_state.current_worker = None;
              })
              .await;
            self
              .prod_needs_check(app, group_id, "Laporan selesai memakai LINK yang sama persis dengan item selesai lain. Item ditandai perlu cek, tidak dianggap selesai.")
              .await;
            return;
          }
          self
            .prod_mutate(app, group_id, |g| {
              Self::prod_pin_progress(g, &progress);
              if let Some(it) = g.production_state.items.iter_mut().find(|i| i.id == item_id) {
                it.status = "done".into();
                it.link = link;
                it.note = String::new();
              }
              g.production_state.current_item_id = None;
              g.production_state.current_worker = None;
            })
            .await;
        }
        Some("needs_check") => {
          self
            .prod_mutate(app, group_id, |g| {
              Self::prod_pin_progress(g, &progress);
              if let Some(it) = g.production_state.items.iter_mut().find(|i| i.id == item_id) {
                it.status = "needs_check".into();
                it.note = progress.clone();
              }
            })
            .await;
          self
            .prod_needs_check(app, group_id, &format!("Pekerja melaporkan perlu cek. PROGRES: {progress}"))
            .await;
          return;
        }
        _ => {
          // lanjut / gagal / tanpa status baku: estafet ke pekerja berikut.
          self
            .prod_mutate(app, group_id, |g| {
              Self::prod_pin_progress(g, &progress);
              if let Some(it) = g.production_state.items.iter_mut().find(|i| i.id == item_id) {
                it.status = "pending".into();
                it.note = match report.status.as_deref() {
                  Some("failed") => "laporan gagal — diestafetkan".into(),
                  Some("continue") => "belum selesai — diestafetkan".into(),
                  _ => "laporan tanpa STATUS baku — diestafetkan".into(),
                };
              }
              g.production_state.current_item_id = None;
              g.production_state.current_worker = None;
            })
            .await;
        }
      }
    }
  }

  async fn prod_still_running(&self, group_id: &str) -> bool {
    let st = self.inner.lock().await;
    st.store
      .group_chats
      .iter()
      .find(|g| g.id == group_id)
      .map(|g| g.production_state.status == "running")
      .unwrap_or(false)
  }

  async fn prod_needs_check(&self, app: &AppHandle, group_id: &str, message: &str) {
    self
      .prod_mutate(app, group_id, |g| {
        // Jeda/berhenti pilihan user tidak ditimpa needs_check.
        if g.production_state.status != "paused" && g.production_state.status != "stopped" {
          g.production_state.status = "needs_check".into();
        }
        g.production_state.current_item_id = None;
        g.production_state.current_worker = None;
      })
      .await;
    self
      .prod_append_summary(app, group_id, &format!("Produksi berhenti — perlu cek: {message}"))
      .await;
  }

  /// Penjadwal harian: dipanggil berkala dari run_startup_tasks.
  async fn production_schedule_tick(self: &Arc<Self>, app: &AppHandle) {
    let today = Self::prod_today();
    let now_hhmm = Self::prod_now_hhmm();
    let due: Vec<String> = {
      let st = self.inner.lock().await;
      st.store
        .group_chats
        .iter()
        .filter(|g| {
          let c = &g.production_config;
          c.enabled
            && c.schedule_enabled
            && now_hhmm >= c.start_time
            && g.production_state.last_scheduled_date != today
            && g.production_state.status != "running"
            && g.production_state.status != "paused"
            // State needs_check berisi item belum tuntas tidak ditimpa
            // run terjadwal baru; user yang memutuskan Lanjutkan/Mulai.
            && !(g.production_state.status == "needs_check"
              && g.production_state.items.iter().any(|i| i.status != "done"))
            && !st.production_loops.contains(&g.id)
        })
        .map(|g| g.id.clone())
        .collect()
    };
    for gid in due {
      // Reservasi slot loop dulu; bila loop lain baru saja mulai, lewati
      // tanpa menandai tanggal terjadwal.
      {
        let mut st = self.inner.lock().await;
        if st.production_loops.contains(&gid) {
          continue;
        }
        st.production_loops.insert(gid.clone());
      }
      self
        .prod_mutate(app, &gid, |g| {
          g.production_state.last_scheduled_date = today.clone();
        })
        .await;
      let mgr = Arc::clone(self);
      let app_c = app.clone();
      tauri::async_runtime::spawn(async move {
        mgr.run_production_loop(&app_c, &gid, true).await;
      });
    }
  }

  pub async fn set_relay_state(&self, app: &AppHandle, next: RelayState) {
    {
      let mut st = self.inner.lock().await;
      st.relay_state = next;
    }
    self.emit_snapshot(app).await;
  }

  pub async fn update_relay_state<F>(&self, app: &AppHandle, f: F)
  where
    F: FnOnce(&mut RelayState),
  {
    {
      let mut st = self.inner.lock().await;
      f(&mut st.relay_state);
    }
    self.emit_snapshot(app).await;
  }

  pub async fn handle_relay_rpc(
    self: &Arc<Self>,
    app: &AppHandle,
    method: &str,
    params: Value,
  ) -> Result<Value, String> {
    match method {
      "relay.snapshot" => {
        let st = self.inner.lock().await;
        let acc_list: Vec<Value> = st
          .store
          .accounts
          .iter()
          .map(|acc| {
            json!({
              "id": acc.id,
              "alias": acc.alias,
              "email": acc.email,
              "avatarUrl": acc.avatar_url,
              "authState": acc.auth_state,
              "botState": st.account_bot_states.get(&acc.id).cloned().unwrap_or_else(|| "idle".into()),
              "quotaText": acc.quota_text,
              "quotaPercent": acc.quota_percent,
              "quotaDetail": acc.quota_detail,
              "pinned": acc.pinned,
              "tags": acc.tags,
              "warm": st.warm_pool.get(&acc.id).map(|w| w.ready).unwrap_or(false),
            })
          })
          .collect();
        let grp_list: Vec<Value> = st
          .store
          .group_chats
          .iter()
          .map(|g| {
            let members: Vec<Value> = g
              .members
              .iter()
              .map(|m| {
                let name = if m.kind == "muse" {
                  st.store.accounts.iter().find(|a| a.id == m.id).map(|a| a.alias.clone()).unwrap_or_else(|| "Muse".into())
                } else {
                  st.store.external_agents.iter().find(|e| e.id == m.id).map(|e| e.name.clone()).unwrap_or_else(|| m.id.clone())
                };
                json!({ "kind": m.kind, "id": m.id, "name": name })
              })
              .collect();
            let last_preview: String = g
              .messages
              .last()
              .map(|m| m.content.trim().chars().take(80).collect())
              .unwrap_or_default();
            json!({
              "id": g.id,
              "name": g.name,
              "workflowMode": g.workflow_mode,
              "members": members,
              "messageCount": g.messages.len(),
              "lastPreview": last_preview,
            })
          })
          .collect();
        let qp_list: Vec<Value> = st
          .store
          .quick_prompts
          .iter()
          .map(|qp| json!({ "id": qp.id, "label": qp.label, "content": qp.content }))
          .collect();
        let host_name = std::env::var("COMPUTERNAME")
          .or_else(|_| std::env::var("HOSTNAME"))
          .unwrap_or_else(|_| "Windows PC".into());
        Ok(json!({
          "hostName": host_name,
          "platform": "win32",
          "appVersion": st.update_state.current_version,
          "activeAccountId": st.active_account_id,
          "accounts": acc_list,
          "groups": grp_list,
          "quickPrompts": qp_list,
          "ts": now_ms(),
        }))
      }

      "relay.getChat" => {
        let acc_id = params.get("accountId").and_then(|v| v.as_str()).ok_or("缺少 accountId")?;
        let label = self.ensure_account_view(app, acc_id, false).await?;
        for _ in 0..24 {
          let ready = self.inner.lock().await.warm_pool.get(acc_id).map(|e| e.ready).unwrap_or(false);
          if ready {
            break;
          }
          tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let wv = app.get_webview(&label).ok_or("账号视图不可用")?;
        let _ = wv.eval(muse_scripts::WAKE_GROUP_WEBVIEW_JS);
        let mut obj = json!({});
        for attempt in 0..6 {
          obj = Self::eval_json(&wv, muse_scripts::RELAY_READ_CHAT_JS)
            .await
            .unwrap_or_else(|| json!({}));
          let has_msgs = obj.get("messages").and_then(|v| v.as_array()).map(|a| !a.is_empty()).unwrap_or(false);
          let has_comp = obj.get("hasComposer").and_then(|v| v.as_bool()).unwrap_or(false);
          let body_len = obj.get("bodyLen").and_then(|v| v.as_u64()).unwrap_or(0);
          if has_msgs || (has_comp && body_len >= 80 && attempt >= 2) {
            break;
          }
          if attempt < 5 {
            tokio::time::sleep(Duration::from_millis(450)).await;
          }
        }
        let bot_state = self
          .inner
          .lock()
          .await
          .account_bot_states
          .get(acc_id)
          .cloned()
          .unwrap_or_else(|| "idle".into());
        let url_str = wv.url().ok().map(|u| u.to_string()).unwrap_or_else(|| "https://muse.ai/".into());
        Ok(json!({
          "accountId": acc_id,
          "title": obj.get("title").and_then(|v| v.as_str()).unwrap_or("Muse"),
          "url": obj.get("url").and_then(|v| v.as_str()).unwrap_or(&url_str),
          "isGenerating": obj.get("isGenerating").and_then(|v| v.as_bool()).unwrap_or(bot_state == "working"),
          "hasPendingApproval": obj.get("hasPendingApproval").and_then(|v| v.as_bool()).unwrap_or(bot_state == "needs_auth"),
          "messages": obj.get("messages").cloned().unwrap_or_else(|| json!([])),
        }))
      }

      "relay.loadEarlierChat" => {
        let acc_id = params.get("accountId").and_then(|v| v.as_str()).ok_or("缺少 accountId")?;
        let label = self.ensure_account_view(app, acc_id, false).await?;
        let wv = app.get_webview(&label).ok_or("账号视图不可用")?;
        let _ = wv.eval(muse_scripts::WAKE_GROUP_WEBVIEW_JS);
        let _ = Self::eval_json(&wv, muse_scripts::RELAY_SCROLL_EARLIER_JS).await;
        tokio::time::sleep(Duration::from_millis(700)).await;
        let obj = Self::eval_json(&wv, muse_scripts::RELAY_READ_CHAT_JS)
          .await
          .unwrap_or_else(|| json!({}));
        let bot_state = self
          .inner
          .lock()
          .await
          .account_bot_states
          .get(acc_id)
          .cloned()
          .unwrap_or_else(|| "idle".into());
        let url_str = wv.url().ok().map(|u| u.to_string()).unwrap_or_else(|| "https://muse.ai/".into());
        Ok(json!({
          "accountId": acc_id,
          "title": obj.get("title").and_then(|v| v.as_str()).unwrap_or("Muse"),
          "url": obj.get("url").and_then(|v| v.as_str()).unwrap_or(&url_str),
          "isGenerating": obj.get("isGenerating").and_then(|v| v.as_bool()).unwrap_or(bot_state == "working"),
          "hasPendingApproval": obj.get("hasPendingApproval").and_then(|v| v.as_bool()).unwrap_or(bot_state == "needs_auth"),
          "messages": obj.get("messages").cloned().unwrap_or_else(|| json!([])),
        }))
      }

      "relay.sendChat" => {
        let acc_id = params.get("accountId").and_then(|v| v.as_str()).ok_or("缺少 accountId")?;
        let text = params.get("text").and_then(|v| v.as_str()).unwrap_or("").trim();
        if text.is_empty() {
          return Err("消息内容不能为空".into());
        }
        let label = self.ensure_account_view(app, acc_id, false).await?;
        let wv = app.get_webview(&label).ok_or("账号视图不可用")?;
        let _ = wv.eval(muse_scripts::WAKE_GROUP_WEBVIEW_JS);
        let overrides = self.inner.lock().await.store.site_adapter_overrides.clone();
        let host = wv.url().ok().and_then(|u| u.host_str().map(String::from)).unwrap_or_else(|| "muse.ai".into());
        let adapter = resolve_adapter_for_host(&overrides, &host);
        let job_id = format!("relay_{}", &uuid::Uuid::new_v4().to_string()[..8]);
        let send_js = muse_scripts::build_group_send_js(&adapter, &job_id, text);
        let mut ok_sent = false;
        let mut last_err = "发送失败，请确认账号已登录且页面加载完成".to_string();
        for attempt in 0..8 {
          if let Some(v) = Self::eval_json(&wv, &send_js).await {
            if v.get("ok").and_then(|b| b.as_bool()) == Some(true) {
              ok_sent = true;
              break;
            }
            let st = v.get("status").and_then(|s| s.as_str()).unwrap_or("");
            if let Some(e) = v.get("error").and_then(|s| s.as_str()) {
              last_err = e.to_string();
            }
            if st != "no_composer" && st != "retry_soon" {
              break;
            }
          }
          if attempt < 7 {
            tokio::time::sleep(Duration::from_millis(450)).await;
          }
        }
        if !ok_sent {
          return Err(last_err);
        }
        {
          self.inner.lock().await.account_bot_states.insert(acc_id.to_string(), "working".into());
        }
        self.emit_snapshot(app).await;
        Ok(json!({ "sent": true, "accountId": acc_id }))
      }

      "relay.newChat" => {
        let acc_id = params.get("accountId").and_then(|v| v.as_str()).ok_or("缺少 accountId")?;
        let label = self.ensure_account_view(app, acc_id, false).await?;
        if let Some(wv) = app.get_webview(&label) {
          let _ = wv.navigate(Url::parse("https://muse.ai/").unwrap());
        }
        Ok(json!({ "ok": true }))
      }

      "relay.listThreads" => {
        let acc_id = params.get("accountId").and_then(|v| v.as_str()).ok_or("缺少 accountId")?;
        let label = self.ensure_account_view(app, acc_id, false).await?;
        let wv = app.get_webview(&label).ok_or("账号视图不可用")?;
        let mut obj = Self::eval_json(&wv, muse_scripts::RELAY_LIST_THREADS_JS)
          .await
          .unwrap_or_else(|| json!({}));
        let need_open = obj
          .get("threads")
          .and_then(|v| v.as_array())
          .map(|a| a.is_empty() || (a.len() == 1 && a[0].get("isSideChat").and_then(|b| b.as_bool()) != Some(true)))
          .unwrap_or(true);
        if need_open {
          if let Some(op) = Self::eval_json(&wv, muse_scripts::RELAY_OPEN_SIDE_CHATS_JS).await {
            if op.get("clicked").and_then(|v| v.as_bool()) == Some(true) {
              tokio::time::sleep(Duration::from_millis(550)).await;
              if let Some(o2) = Self::eval_json(&wv, muse_scripts::RELAY_LIST_THREADS_JS).await {
                obj = o2;
              }
              if obj.get("threads").and_then(|v| v.as_array()).map(|a| a.is_empty()).unwrap_or(true) {
                tokio::time::sleep(Duration::from_millis(500)).await;
                if let Some(o3) = Self::eval_json(&wv, muse_scripts::RELAY_LIST_THREADS_JS).await {
                  obj = o3;
                }
              }
            }
          }
        }
        let url_str = wv.url().ok().map(|u| u.to_string()).unwrap_or_else(|| "https://muse.ai/".into());
        Ok(json!({
          "accountId": acc_id,
          "url": obj.get("url").and_then(|v| v.as_str()).unwrap_or(&url_str),
          "title": obj.get("title").and_then(|v| v.as_str()).unwrap_or("Muse"),
          "threads": obj.get("threads").cloned().unwrap_or_else(|| json!([])),
          "sideChats": obj.get("sideChats").cloned().unwrap_or_else(|| json!([])),
          "spaces": obj.get("spaces").cloned().unwrap_or_else(|| json!([])),
          "navTabs": obj.get("navTabs").cloned().unwrap_or_else(|| json!([])),
          "newSideChatLabel": obj.get("newSideChatLabel").and_then(|v| v.as_str()).unwrap_or(""),
          "newSpaceLabel": obj.get("newSpaceLabel").and_then(|v| v.as_str()).unwrap_or(""),
        }))
      }

      "relay.listSpaces" => {
        let acc_id = params.get("accountId").and_then(|v| v.as_str()).ok_or("缺少 accountId")?;
        let wv_label = self.ensure_account_view(app, acc_id, false).await?;
        let wv = app.get_webview(&wv_label).ok_or("账号视图不可用")?;
        let mut obj = Self::eval_json(&wv, muse_scripts::RELAY_LIST_THREADS_JS)
          .await
          .unwrap_or_else(|| json!({}));
        let mut empty_spaces = obj.get("spaces").and_then(|v| v.as_array()).map(|a| a.is_empty()).unwrap_or(true);
        if empty_spaces {
          let clicked_sp = Self::eval_json(&wv, muse_scripts::RELAY_OPEN_SPACES_JS)
            .await
            .and_then(|v| v.get("clicked").and_then(|b| b.as_bool()))
            .unwrap_or(false);
          if clicked_sp {
            tokio::time::sleep(Duration::from_millis(550)).await;
            if let Some(o2) = Self::eval_json(&wv, muse_scripts::RELAY_LIST_THREADS_JS).await {
              obj = o2;
              empty_spaces = obj.get("spaces").and_then(|v| v.as_array()).map(|a| a.is_empty()).unwrap_or(true);
            }
          }
        }
        if empty_spaces {
          let clicked_side = Self::eval_json(&wv, muse_scripts::RELAY_OPEN_SIDE_CHATS_JS)
            .await
            .and_then(|v| v.get("clicked").and_then(|b| b.as_bool()))
            .unwrap_or(false);
          if clicked_side {
            tokio::time::sleep(Duration::from_millis(550)).await;
            if let Some(o3) = Self::eval_json(&wv, muse_scripts::RELAY_LIST_THREADS_JS).await {
              obj = o3;
            }
          }
        }
        let view_obj = Self::eval_json(&wv, muse_scripts::RELAY_READ_SECTION_VIEW_JS)
          .await
          .unwrap_or_else(|| json!({}));
        let url_str = wv.url().ok().map(|u| u.to_string()).unwrap_or_else(|| "https://muse.ai/".into());
        Ok(json!({
          "accountId": acc_id,
          "title": obj.get("title").and_then(|v| v.as_str()).unwrap_or("Space"),
          "url": obj.get("url").and_then(|v| v.as_str()).unwrap_or(&url_str),
          "spaces": obj.get("spaces").cloned().unwrap_or_else(|| json!([])),
          "items": view_obj.get("items").cloned().unwrap_or_else(|| json!([])),
          "actions": view_obj.get("actions").cloned().unwrap_or_else(|| json!([])),
          "navTabs": obj.get("navTabs").cloned().or_else(|| view_obj.get("navTabs").cloned()).unwrap_or_else(|| json!([])),
          "newSpaceLabel": obj.get("newSpaceLabel").and_then(|v| v.as_str()).unwrap_or(""),
          "summaryText": view_obj.get("summaryText").and_then(|v| v.as_str()).unwrap_or(""),
          "hasIframe": view_obj.get("hasIframe").and_then(|v| v.as_bool()).unwrap_or(false),
        }))
      }

      "relay.openSpace" => {
        let acc_id = params.get("accountId").and_then(|v| v.as_str()).ok_or("缺少 accountId")?;
        let href = params.get("href").and_then(|v| v.as_str()).map(|s| s.trim()).filter(|s| !s.is_empty());
        let label_txt = params.get("label").and_then(|v| v.as_str()).map(|s| s.trim()).filter(|s| !s.is_empty());
        let wv_label = self.ensure_account_view(app, acc_id, false).await?;
        let wv = app.get_webview(&wv_label).ok_or("账号视图不可用")?;
        if href.is_some() || label_txt.is_some() {
          let click_js = muse_scripts::build_relay_click_item_js(href, label_txt);
          let mut ok_click = Self::eval_json(&wv, &click_js)
            .await
            .and_then(|v| v.get("ok").and_then(|b| b.as_bool()))
            .unwrap_or(false);
          if !ok_click {
            let clicked_sp = Self::eval_json(&wv, muse_scripts::RELAY_OPEN_SPACES_JS)
              .await
              .and_then(|v| v.get("clicked").and_then(|b| b.as_bool()))
              .unwrap_or(false);
            if !clicked_sp {
              let _ = Self::eval_json(&wv, muse_scripts::RELAY_OPEN_SIDE_CHATS_JS).await;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
            ok_click = Self::eval_json(&wv, &click_js)
              .await
              .and_then(|v| v.get("ok").and_then(|b| b.as_bool()))
              .unwrap_or(false);
          }
          if !ok_click {
            if let Some(h) = href {
              if let Ok(u) = Url::parse(h) {
                if let Some(host) = u.host_str() {
                  if host == "muse.ai" || host.ends_with(".muse.ai") {
                    let _ = wv.navigate(u);
                  }
                }
              }
            }
          }
          tokio::time::sleep(Duration::from_millis(700)).await;
        } else {
          tokio::time::sleep(Duration::from_millis(200)).await;
        }
        let mut html_obj = json!({});
        for attempt in 0..8 {
          if let Some(o) = Self::eval_json(&wv, muse_scripts::RELAY_CAPTURE_SPACE_HTML_JS).await {
            html_obj = o;
            let tlen = html_obj.get("textLen").and_then(|v| v.as_u64()).unwrap_or(0);
            if tlen >= 25 && attempt >= 1 {
              break;
            }
          }
          if attempt < 7 {
            tokio::time::sleep(Duration::from_millis(450)).await;
          }
        }
        let view_obj = Self::eval_json(&wv, muse_scripts::RELAY_READ_SECTION_VIEW_JS)
          .await
          .unwrap_or_else(|| json!({}));
        let chat_obj = Self::eval_json(&wv, muse_scripts::RELAY_READ_CHAT_JS)
          .await
          .unwrap_or_else(|| json!({}));
        let url_str = wv.url().ok().map(|u| u.to_string()).unwrap_or_else(|| "https://muse.ai/".into());
        let title_str = label_txt
          .or_else(|| view_obj.get("title").and_then(|v| v.as_str()))
          .unwrap_or("Space");
        let summary_str = html_obj
          .get("summaryText")
          .and_then(|v| v.as_str())
          .filter(|s| !s.is_empty())
          .or_else(|| view_obj.get("summaryText").and_then(|v| v.as_str()))
          .unwrap_or("");
        Ok(json!({
          "accountId": acc_id,
          "title": title_str,
          "url": view_obj.get("url").and_then(|v| v.as_str()).unwrap_or(&url_str),
          "tabs": view_obj.get("tabs").cloned().unwrap_or_else(|| json!([])),
          "items": view_obj.get("items").cloned().unwrap_or_else(|| json!([])),
          "actions": view_obj.get("actions").cloned().unwrap_or_else(|| json!([])),
          "summaryText": summary_str,
          "spaceHtml": html_obj.get("html").and_then(|v| v.as_str()).unwrap_or(""),
          "spaceCss": html_obj.get("css").and_then(|v| v.as_str()).unwrap_or(""),
          "spaceLinks": html_obj.get("links").cloned().unwrap_or_else(|| json!([])),
          "spaceBaseUrl": html_obj.get("baseUrl").and_then(|v| v.as_str()).unwrap_or(&url_str),
          "spaceHtmlClass": html_obj.get("htmlClass").and_then(|v| v.as_str()).unwrap_or(""),
          "spaceHtmlTheme": html_obj.get("htmlTheme").and_then(|v| v.as_str()).unwrap_or(""),
          "spaceHtmlStyle": html_obj.get("htmlStyle").and_then(|v| v.as_str()).unwrap_or(""),
          "spaceIsFullDoc": html_obj.get("isFullDoc").and_then(|v| v.as_bool()).unwrap_or(false),
          "visibleTextLen": html_obj.get("visibleTextLen").and_then(|v| v.as_u64()).unwrap_or(0),
          "spaceBg": html_obj.get("bodyBg").and_then(|v| v.as_str()).unwrap_or(""),
          "spaceColor": html_obj.get("bodyColor").and_then(|v| v.as_str()).unwrap_or(""),
          "spaceSource": html_obj.get("sourceKind").and_then(|v| v.as_str()).unwrap_or("main"),
          "hasIframe": view_obj.get("hasIframe").and_then(|v| v.as_bool()).unwrap_or(false),
          "hasCrossOriginIframe": view_obj.get("hasCrossOriginIframe").and_then(|v| v.as_bool()).unwrap_or(false),
          "cropRect": view_obj.get("cropRect").cloned().unwrap_or(serde_json::Value::Null),
          "hasComposer": chat_obj.get("hasComposer").and_then(|v| v.as_bool()).unwrap_or(false),
          "isGenerating": chat_obj.get("isGenerating").and_then(|v| v.as_bool()).unwrap_or(false),
          "messages": chat_obj.get("messages").cloned().unwrap_or_else(|| json!([])),
        }))
      }

      "relay.interactSpace" => {
        let acc_id = params.get("accountId").and_then(|v| v.as_str()).ok_or("缺少 accountId")?;
        let action = params.get("action").and_then(|v| v.as_str()).unwrap_or("refresh").to_lowercase();
        let wv_label = self.ensure_account_view(app, acc_id, false).await?;
        let wv = app.get_webview(&wv_label).ok_or("账号视图不可用")?;
        let crop = params.get("cropRect");
        let cx = crop.and_then(|c| c.get("x")).and_then(|v| v.as_f64()).unwrap_or(0.0);
        let cy = crop.and_then(|c| c.get("y")).and_then(|v| v.as_f64()).unwrap_or(0.0);
        let cw = crop.and_then(|c| c.get("w")).and_then(|v| v.as_f64()).unwrap_or(900.0);
        let ch = crop.and_then(|c| c.get("h")).and_then(|v| v.as_f64()).unwrap_or(700.0);
        if action == "clickact" {
          let act_id = params.get("actId").and_then(|v| v.as_str()).unwrap_or("");
          let act_lbl = params.get("label").and_then(|v| v.as_str()).unwrap_or("");
          let js = muse_scripts::build_relay_click_act_js(act_id, act_lbl);
          let _ = Self::eval_json(&wv, &js).await;
          tokio::time::sleep(Duration::from_millis(600)).await;
        } else if action == "tap" {
          let rx = params.get("rx").and_then(|v| v.as_f64()).unwrap_or(0.5).clamp(0.0, 1.0);
          let ry = params.get("ry").and_then(|v| v.as_f64()).unwrap_or(0.5).clamp(0.0, 1.0);
          let js = muse_scripts::build_relay_tap_point_js(cx + rx * cw, cy + ry * ch);
          let _ = Self::eval_json(&wv, &js).await;
          tokio::time::sleep(Duration::from_millis(550)).await;
        } else if action == "scroll" {
          let dy = params.get("deltaY").and_then(|v| v.as_f64()).unwrap_or(420.0);
          let js = muse_scripts::build_relay_scroll_space_js(cx + cw * 0.5, cy + ch * 0.5, dy);
          let _ = Self::eval_json(&wv, &js).await;
          tokio::time::sleep(Duration::from_millis(350)).await;
        } else {
          tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let html_obj = Self::eval_json(&wv, muse_scripts::RELAY_CAPTURE_SPACE_HTML_JS)
          .await
          .unwrap_or_else(|| json!({}));
        let view_obj = Self::eval_json(&wv, muse_scripts::RELAY_READ_SECTION_VIEW_JS)
          .await
          .unwrap_or_else(|| json!({}));
        let chat_obj = Self::eval_json(&wv, muse_scripts::RELAY_READ_CHAT_JS)
          .await
          .unwrap_or_else(|| json!({}));
        let url_str = wv.url().ok().map(|u| u.to_string()).unwrap_or_else(|| "https://muse.ai/".into());
        let title_str = params
          .get("title")
          .and_then(|v| v.as_str())
          .filter(|s| !s.trim().is_empty())
          .or_else(|| view_obj.get("title").and_then(|v| v.as_str()))
          .unwrap_or("Space");
        let summary_str = html_obj
          .get("summaryText")
          .and_then(|v| v.as_str())
          .filter(|s| !s.is_empty())
          .or_else(|| view_obj.get("summaryText").and_then(|v| v.as_str()))
          .unwrap_or("");
        Ok(json!({
          "accountId": acc_id,
          "title": title_str,
          "url": view_obj.get("url").and_then(|v| v.as_str()).unwrap_or(&url_str),
          "tabs": view_obj.get("tabs").cloned().unwrap_or_else(|| json!([])),
          "items": view_obj.get("items").cloned().unwrap_or_else(|| json!([])),
          "actions": view_obj.get("actions").cloned().unwrap_or_else(|| json!([])),
          "summaryText": summary_str,
          "spaceHtml": html_obj.get("html").and_then(|v| v.as_str()).unwrap_or(""),
          "spaceCss": html_obj.get("css").and_then(|v| v.as_str()).unwrap_or(""),
          "spaceLinks": html_obj.get("links").cloned().unwrap_or_else(|| json!([])),
          "spaceBaseUrl": html_obj.get("baseUrl").and_then(|v| v.as_str()).unwrap_or(&url_str),
          "spaceHtmlClass": html_obj.get("htmlClass").and_then(|v| v.as_str()).unwrap_or(""),
          "spaceHtmlTheme": html_obj.get("htmlTheme").and_then(|v| v.as_str()).unwrap_or(""),
          "spaceHtmlStyle": html_obj.get("htmlStyle").and_then(|v| v.as_str()).unwrap_or(""),
          "spaceIsFullDoc": html_obj.get("isFullDoc").and_then(|v| v.as_bool()).unwrap_or(false),
          "visibleTextLen": html_obj.get("visibleTextLen").and_then(|v| v.as_u64()).unwrap_or(0),
          "spaceBg": html_obj.get("bodyBg").and_then(|v| v.as_str()).unwrap_or(""),
          "spaceColor": html_obj.get("bodyColor").and_then(|v| v.as_str()).unwrap_or(""),
          "spaceSource": html_obj.get("sourceKind").and_then(|v| v.as_str()).unwrap_or("main"),
          "hasIframe": view_obj.get("hasIframe").and_then(|v| v.as_bool()).unwrap_or(false),
          "hasCrossOriginIframe": view_obj.get("hasCrossOriginIframe").and_then(|v| v.as_bool()).unwrap_or(false),
          "cropRect": view_obj.get("cropRect").cloned().unwrap_or(serde_json::Value::Null),
          "hasComposer": chat_obj.get("hasComposer").and_then(|v| v.as_bool()).unwrap_or(false),
          "isGenerating": chat_obj.get("isGenerating").and_then(|v| v.as_bool()).unwrap_or(false),
          "messages": chat_obj.get("messages").cloned().unwrap_or_else(|| json!([])),
        }))
      }

      "relay.selectThread" => {
        let acc_id = params.get("accountId").and_then(|v| v.as_str()).ok_or("缺少 accountId")?;
        let href = params.get("href").and_then(|v| v.as_str()).map(|s| s.trim()).filter(|s| !s.is_empty());
        let label_txt = params.get("label").and_then(|v| v.as_str()).map(|s| s.trim()).filter(|s| !s.is_empty());
        let wv_label = self.ensure_account_view(app, acc_id, false).await?;
        let wv = app.get_webview(&wv_label).ok_or("账号视图不可用")?;
        let prev_url = wv.url().ok().map(|u| u.to_string()).unwrap_or_default();
        let click_js = muse_scripts::build_relay_click_item_js(href, label_txt);
        let mut ok_click = Self::eval_json(&wv, &click_js)
          .await
          .and_then(|v| v.get("ok").and_then(|b| b.as_bool()))
          .unwrap_or(false);
        if !ok_click {
          if let Some(op) = Self::eval_json(&wv, muse_scripts::RELAY_OPEN_SIDE_CHATS_JS).await {
            if op.get("clicked").and_then(|v| v.as_bool()) == Some(true) {
              tokio::time::sleep(Duration::from_millis(220)).await;
              ok_click = Self::eval_json(&wv, &click_js)
                .await
                .and_then(|v| v.get("ok").and_then(|b| b.as_bool()))
                .unwrap_or(false);
            }
          }
        }
        if !ok_click {
          if let Some(h) = href {
            if let Ok(u) = Url::parse(h) {
              if let Some(host) = u.host_str() {
                if host == "muse.ai" || host.ends_with(".muse.ai") {
                  let _ = wv.navigate(u);
                }
              }
            }
          }
        }
        tokio::time::sleep(Duration::from_millis(180)).await;
        for _ in 0..5 {
          let cur_url = wv.url().ok().map(|u| u.to_string()).unwrap_or_default();
          if !cur_url.is_empty() && cur_url != prev_url {
            break;
          }
          tokio::time::sleep(Duration::from_millis(120)).await;
        }
        let obj = Self::eval_json(&wv, muse_scripts::RELAY_READ_CHAT_JS)
          .await
          .unwrap_or_else(|| json!({}));
        let url_str = wv.url().ok().map(|u| u.to_string()).unwrap_or_else(|| "https://muse.ai/".into());
        let bot_state = self.inner.lock().await.account_bot_states.get(acc_id).cloned().unwrap_or_else(|| "idle".into());
        Ok(json!({
          "accountId": acc_id,
          "title": obj.get("title").and_then(|v| v.as_str()).unwrap_or("Muse"),
          "url": obj.get("url").and_then(|v| v.as_str()).unwrap_or(&url_str),
          "isGenerating": obj.get("isGenerating").and_then(|v| v.as_bool()).unwrap_or(bot_state == "working"),
          "hasPendingApproval": obj.get("hasPendingApproval").and_then(|v| v.as_bool()).unwrap_or(bot_state == "needs_auth"),
          "messages": obj.get("messages").cloned().unwrap_or_else(|| json!([])),
        }))
      }

      "relay.navigateSection" => {
        let acc_id = params.get("accountId").and_then(|v| v.as_str()).ok_or("缺少 accountId")?;
        let section = params.get("section").and_then(|v| v.as_str()).unwrap_or("spaces").to_lowercase();
        let custom_url = params.get("url").and_then(|v| v.as_str()).map(|s| s.trim()).filter(|s| !s.is_empty());
        let click_label = params.get("clickLabel").and_then(|v| v.as_str()).map(|s| s.trim()).filter(|s| !s.is_empty());

        if section == "focusdesktop" {
          {
            let mut st = self.inner.lock().await;
            st.active_account_id = Some(acc_id.to_string());
            st.store.last_active_account_id = Some(acc_id.to_string());
            st.active_section = "accounts".into();
          }
          let _ = self.ensure_account_view(app, acc_id, true).await;
          let _ = self.persist_and_emit(app).await;
          return Ok(json!({ "ok": true, "section": section }));
        }

        let wv_label = self.ensure_account_view(app, acc_id, false).await?;
        let wv = app.get_webview(&wv_label).ok_or("账号视图不可用")?;
        let cur_url = wv.url().ok().map(|u| u.to_string()).unwrap_or_default();
        match section.as_str() {
          "reload" => {
            let _ = wv.eval("location.reload();");
            tokio::time::sleep(Duration::from_millis(900)).await;
          }
          "chat" => {
            let _ = Self::eval_json(&wv, muse_scripts::RELAY_CLOSE_OVERLAY_JS).await;
            if cur_url.contains("/spaces") || cur_url.contains("/settings") {
              let _ = wv.navigate(Url::parse("https://muse.ai/").unwrap());
              tokio::time::sleep(Duration::from_millis(850)).await;
            }
          }
          "spaces" => {
            let _ = Self::eval_json(&wv, muse_scripts::RELAY_CLOSE_OVERLAY_JS).await;
            if !cur_url.contains("/spaces") {
              let js = muse_scripts::build_relay_click_item_js(Some("https://muse.ai/spaces"), Some("Spaces"));
              let _ = Self::eval_json(&wv, &js).await;
              tokio::time::sleep(Duration::from_millis(900)).await;
            }
          }
          "settings" => {
            if let Some(op) = Self::eval_json(&wv, muse_scripts::RELAY_OPEN_MUSE_SETTINGS_JS).await {
              if op.get("needsSecondClick").and_then(|v| v.as_bool()) == Some(true) {
                tokio::time::sleep(Duration::from_millis(420)).await;
                let ok1 = Self::eval_json(&wv, &muse_scripts::build_relay_click_item_js(None, Some("设置")))
                  .await
                  .and_then(|v| v.get("ok").and_then(|b| b.as_bool()))
                  .unwrap_or(false);
                if !ok1 {
                  let _ = Self::eval_json(&wv, &muse_scripts::build_relay_click_item_js(None, Some("Settings"))).await;
                }
              }
            }
            tokio::time::sleep(Duration::from_millis(750)).await;
          }
          "openitem" => {
            let js = muse_scripts::build_relay_click_item_js(custom_url, click_label);
            let _ = Self::eval_json(&wv, &js).await;
            tokio::time::sleep(Duration::from_millis(700)).await;
          }
          _ => {
            if let Some(u_str) = custom_url {
              if let Ok(u) = Url::parse(u_str) {
                if let Some(host) = u.host_str() {
                  if host == "muse.ai" || host.ends_with(".muse.ai") {
                    let _ = wv.navigate(u);
                    tokio::time::sleep(Duration::from_millis(850)).await;
                  }
                }
              }
            }
          }
        }
        let view_obj = Self::eval_json(&wv, muse_scripts::RELAY_READ_SECTION_VIEW_JS)
          .await
          .unwrap_or_else(|| json!({}));
        let url_str = wv.url().ok().map(|u| u.to_string()).unwrap_or_else(|| "https://muse.ai/".into());
        Ok(json!({
          "accountId": acc_id,
          "section": section,
          "isDialog": view_obj.get("isDialog").and_then(|v| v.as_bool()).unwrap_or(false),
          "title": view_obj.get("title").and_then(|v| v.as_str()).unwrap_or("Muse"),
          "url": view_obj.get("url").and_then(|v| v.as_str()).unwrap_or(&url_str),
          "tabs": view_obj.get("tabs").cloned().unwrap_or_else(|| json!([])),
          "items": view_obj.get("items").cloned().unwrap_or_else(|| json!([])),
          "actions": view_obj.get("actions").cloned().unwrap_or_else(|| json!([])),
          "navTabs": view_obj.get("navTabs").cloned().unwrap_or_else(|| json!([])),
          "summaryText": view_obj.get("summaryText").and_then(|v| v.as_str()).unwrap_or(""),
        }))
      }

      "relay.approvePending" => {
        let acc_id = params.get("accountId").and_then(|v| v.as_str()).ok_or("缺少 accountId")?;
        let label = self
          .inner
          .lock()
          .await
          .warm_pool
          .get(acc_id)
          .map(|e| e.webview_label.clone())
          .ok_or("该账号尚未预热")?;
        let wv = app.get_webview(&label).ok_or("账号视图不可用")?;
        let obj = Self::eval_json(&wv, muse_scripts::RELAY_APPROVE_PENDING_JS)
          .await
          .unwrap_or_else(|| json!({ "ok": true, "approved": false }));
        if obj.get("approved").and_then(|v| v.as_bool()) == Some(true) {
          self.inner.lock().await.account_bot_states.insert(acc_id.to_string(), "working".into());
          self.emit_snapshot(app).await;
        }
        Ok(obj)
      }

      "relay.switchBest" => {
        let current_id = params.get("currentAccountId").and_then(|v| v.as_str()).map(String::from);
        let handoff = params.get("handoff").and_then(|v| v.as_bool()).unwrap_or(false);
        let best = {
          let st = self.inner.lock().await;
          let mut cands: Vec<MuseAccountRecord> = st
            .store
            .accounts
            .iter()
            .filter(|a| a.auth_state != "logged_out" && (!handoff || Some(a.id.as_str()) != current_id.as_deref()))
            .cloned()
            .collect();
          cands.sort_by(|a, b| {
            let qa = evaluate_account_quota(a);
            let qb = evaluate_account_quota(b);
            qa.depleted
              .cmp(&qb.depleted)
              .then(qa.tier.cmp(&qb.tier))
              .then(qa.effective_used_percent.cmp(&qb.effective_used_percent))
          });
          cands.into_iter().next().or_else(|| st.store.accounts.first().cloned())
        }
        .ok_or("暂无可用账号")?;

        if handoff {
          if let Some(src_id) = current_id {
            let src_label = self.inner.lock().await.warm_pool.get(&src_id).map(|e| e.webview_label.clone());
            if let Some(lbl) = src_label {
              if let Some(src_wv) = app.get_webview(&lbl) {
                if let Some(obj) = Self::eval_json(&src_wv, muse_scripts::RELAY_READ_CHAT_JS).await {
                  if let Some(arr) = obj.get("messages").and_then(|v| v.as_array()) {
                    let start = arr.len().saturating_sub(6);
                    let tail: Vec<String> = arr[start..]
                      .iter()
                      .map(|m| {
                        let role = if m.get("role").and_then(|v| v.as_str()) == Some("user") { "用户" } else { "Muse" };
                        let txt: String = m.get("content").and_then(|v| v.as_str()).unwrap_or("").chars().take(600).collect();
                        format!("[{role}] {txt}")
                      })
                      .collect();
                    if !tail.is_empty() {
                      let prompt = format!(
                        "以下是我在上一个账号刚聊到一半的对话背景，请直接衔接继续：\n\n{}\n\n请先确认已理解上下文，准备继续下一步。",
                        tail.join("\n")
                      );
                      if let Ok(dest_lbl) = self.ensure_account_view(app, &best.id, false).await {
                        if let Some(dest_wv) = app.get_webview(&dest_lbl) {
                          let js = muse_scripts::build_inject_composer_js(&prompt, false);
                          let _ = Self::eval_json(&dest_wv, &js).await;
                        }
                      }
                    }
                  }
                }
              }
            }
          }
        } else {
          let _ = self.ensure_account_view(app, &best.id, false).await;
        }
        Ok(json!({ "accountId": best.id, "alias": best.alias }))
      }

      "relay.getGroup" => {
        let gid = params.get("groupId").and_then(|v| v.as_str()).ok_or("缺少 groupId")?;
        let st = self.inner.lock().await;
        let g = st.store.group_chats.iter().find(|x| x.id == gid).ok_or("群聊不存在")?;
        let members: Vec<Value> = g
          .members
          .iter()
          .map(|m| {
            let name = if m.kind == "muse" {
              st.store.accounts.iter().find(|a| a.id == m.id).map(|a| a.alias.clone()).unwrap_or_else(|| "Muse".into())
            } else {
              st.store.external_agents.iter().find(|e| e.id == m.id).map(|e| e.name.clone()).unwrap_or_else(|| m.id.clone())
            };
            json!({ "kind": m.kind, "id": m.id, "name": name })
          })
          .collect();
        let start = g.messages.len().saturating_sub(80);
        let msgs: Vec<Value> = g.messages[start..]
          .iter()
          .map(|m| {
            json!({
              "id": m.id,
              "role": m.role,
              "senderName": m.sender_name,
              "content": m.content,
              "status": m.status,
              "error": m.error,
              "createdAtMs": m.created_at_ms,
            })
          })
          .collect();
        Ok(json!({
          "id": g.id,
          "name": g.name,
          "workflowMode": g.workflow_mode,
          "members": members,
          "messageCount": g.messages.len(),
          "lastPreview": "",
          "messages": msgs,
        }))
      }

      "relay.sendGroup" => {
        let gid = params.get("groupId").and_then(|v| v.as_str()).ok_or("缺少 groupId")?;
        let text = params.get("text").and_then(|v| v.as_str()).unwrap_or("").trim();
        if text.is_empty() {
          return Err("消息内容不能为空".into());
        }
        let payload = json!({ "groupId": gid, "content": text });
        let _ = Box::pin(self.dispatch(app, "sendGroupMessage", vec![payload])).await?;
        Ok(json!({ "ok": true }))
      }

      "relay.refreshQuota" => {
        let ids: Vec<String> = self.inner.lock().await.warm_pool.keys().cloned().collect();
        for id in ids {
          self.probe_account_view(app, &id).await;
        }
        Ok(json!({ "ok": true }))
      }

      _ => Err(format!("未知 Relay 指令：{method}")),
    }
  }
}
