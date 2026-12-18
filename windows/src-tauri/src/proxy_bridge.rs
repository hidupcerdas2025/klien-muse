// Jembatan proxy lokal per akun.
//
// WebView2/Tauri `proxy_url` tidak meneruskan autentikasi SOCKS5 (dan
// autentikasi HTTP proxy tidak terbukti diteruskan), sehingga akun dengan
// proxy berusername/password gagal memuat halaman (ERR_SOCKS_CONNECTION_FAILED)
// walaupun Tes Koneksi dari backend berhasil.
//
// Modul ini menjalankan listener HTTP proxy di 127.0.0.1 port acak khusus
// untuk satu akun. WebView diarahkan ke http://127.0.0.1:<port>, dan
// setiap koneksi diteruskan lewat proxy penyedia dengan autentikasi yang
// benar. Listener sendiri mewajibkan Proxy-Authorization Basic dengan
// username/password acak yang dibuat baru tiap jembatan dimulai: hanya
// webview akun itu (dan popup-nya) yang diberi kredensialnya lewat
// handler BasicAuthenticationRequested WebView2, sehingga proses lokal
// lain yang menemukan port loopback ini tidak bisa ikut memakai IP
// residential klien. Koneksi tanpa token yang benar ditolak 407 dan
// tidak pernah diteruskan; tidak ada jalur cadangan ke IP rumah.
//   - socks5:// / socks5h:// -> klien SOCKS5 manual (RFC 1928 + RFC 1929)
//   - http://                -> HTTP proxy dengan Proxy-Authorization
// Proxy https:// berpassword tidak dijembatani (butuh TLS ke proxy);
// perilakunya tetap seperti sebelumnya.
//
// Keamanan: listener hanya bind loopback, kredensial tidak pernah ditulis
// ke log/notice. Bila listener gagal dibuat, pemanggil wajib membatalkan
// pembuatan webview — akun berproxy tidak boleh diam-diam jalan tanpa proxy.

use base64::{engine::general_purpose::STANDARD, Engine as _};
use std::io::Write as _;
use std::net::IpAddr;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::Notify;
use url::Url;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
// Timeout koneksi upstream ke proxy penyedia lebih longgar dari header
// lokal: log jembatan live menunjukkan sesekali "socks5 timeout" ke
// hatch.metaaivm.com (host koneksi chat/media situs) pada akun berproxy,
// dan Save video akun itu tidak pernah dimulai situs sedangkan akun
// tanpa proxy berhasil. 30 detik + satu kali coba ulang ke proxy yang
// sama memberi kesempatan handshake SOCKS5/HTTP yang lambat; TIDAK ada
// jalur cadangan ke IP PC/rumah bila keduanya gagal.
const UPSTREAM_CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const UPSTREAM_MAX_ATTEMPTS: u32 = 2;

// Log diagnostik jembatan ke %TEMP%\muse-switcher-bridge.log (Windows) /
// $TMPDIR (lainnya). Hanya metode, host:port tujuan, hasil, byte, durasi —
// tanpa kredensial proxy dan tanpa isi lalu lintas. Dipakai membuktikan
// apakah koneksi WebSocket (CONNECT ke host wss) benar-benar lewat dan
// tahan lama saat kirim chat tidak bereaksi.
static BRIDGE_LOG_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn bridge_log(line: String) {
  let _guard = BRIDGE_LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
  let path = std::env::temp_dir().join("muse-switcher-bridge.log");
  // Rotasi sederhana: log diagnostik tidak boleh tumbuh tanpa batas.
  if std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0) > 1024 * 1024 {
    let _ = std::fs::OpenOptions::new()
      .write(true)
      .truncate(true)
      .open(&path);
  }
  if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
    let _ = writeln!(f, "{line}");
  }
}
const MAX_HEADER_BYTES: usize = 64 * 1024;

#[derive(Clone)]
enum Upstream {
  Socks5 {
    host: String,
    port: u16,
    username: String,
    password: String,
  },
  Http {
    host: String,
    port: u16,
    username: String,
    password: String,
  },
}

/// Handle listener jembatan satu akun. `shutdown()` menghentikan penerimaan
/// koneksi baru dan menutup koneksi yang sedang berjalan.
pub struct BridgeHandle {
  pub port: u16,
  /// Kredensial acak jembatan ini. Hanya untuk handler autentikasi
  /// webview akun/popup-nya; tidak boleh masuk log/notice/UI.
  pub username: String,
  pub password: String,
  shutdown_flag: Arc<AtomicBool>,
  shutdown_notify: Arc<Notify>,
}

fn random_hex(bytes: usize) -> String {
  use rand::RngCore as _;
  let mut buf = vec![0u8; bytes];
  rand::rngs::OsRng.fill_bytes(&mut buf);
  buf.iter().map(|b| format!("{b:02x}")).collect()
}

/// Bandingkan tanpa bocor posisi beda lewat waktu (token lokal, tapi
/// murah untuk dilakukan dengan benar).
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
  if a.len() != b.len() {
    return false;
  }
  let mut diff = 0u8;
  for i in 0..a.len() {
    diff |= a[i] ^ b[i];
  }
  diff == 0
}

impl BridgeHandle {
  pub fn shutdown(self) {
    self.shutdown_flag.store(true, Ordering::SeqCst);
    self.shutdown_notify.notify_waiters();
  }
}

impl Drop for BridgeHandle {
  // Handle yang terbuang tanpa shutdown() eksplisit (jalur error, akun
  // dihapus, dsb.) tetap harus mematikan listener + koneksi berjalan.
  fn drop(&mut self) {
    self.shutdown_flag.store(true, Ordering::SeqCst);
    self.shutdown_notify.notify_waiters();
  }
}

type ShutdownSignal = (Arc<AtomicBool>, Arc<Notify>);

async fn wait_shutdown(signal: &ShutdownSignal) {
  loop {
    let notified = signal.1.notified();
    tokio::pin!(notified);
    // Daftarkan waiter dulu, baru cek flag, supaya sinyal tidak terlewat.
    let _ = notified.as_mut().enable();
    if signal.0.load(Ordering::SeqCst) {
      return;
    }
    notified.await;
  }
}

fn percent_decode(raw: &str) -> String {
  let bytes = raw.as_bytes();
  let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
  let mut i = 0;
  while i < bytes.len() {
    if bytes[i] == b'%' && i + 2 < bytes.len() {
      let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
      if let Ok(v) = u8::from_str_radix(hex, 16) {
        out.push(v);
        i += 3;
        continue;
      }
    }
    out.push(bytes[i]);
    i += 1;
  }
  String::from_utf8_lossy(&out).into_owned()
}

fn upstream_from_url(px: &Url) -> Option<Upstream> {
  let scheme = px.scheme().to_ascii_lowercase();
  let username = percent_decode(px.username());
  let password = percent_decode(px.password().unwrap_or(""));
  if username.is_empty() && password.is_empty() {
    return None; // tanpa autentikasi: perilaku lama (proxy_url langsung)
  }
  // host_str() URL IPv6 berbentuk "[::1]"; TcpStream::connect butuh
  // host tanpa kurung siku.
  let host = px
    .host_str()?
    .trim_start_matches('[')
    .trim_end_matches(']')
    .to_string();
  match scheme.as_str() {
    "socks5" | "socks5h" => Some(Upstream::Socks5 {
      host,
      port: px.port().unwrap_or(1080),
      username,
      password,
    }),
    "http" => Some(Upstream::Http {
      host,
      port: px.port().unwrap_or(8080),
      username,
      password,
    }),
    _ => None,
  }
}

/// True bila proxy akun ini harus lewat jembatan lokal.
pub fn needs_bridge(px: &Url) -> bool {
  upstream_from_url(px).is_some()
}

/// Mulai listener jembatan untuk satu akun. Error dikembalikan sebagai
/// string siap-notice (Mandarin sumber kamus i18n, tanpa kredensial).
pub async fn start_bridge(px: &Url) -> Result<BridgeHandle, String> {
  let upstream = upstream_from_url(px)
    .ok_or_else(|| "本地代理桥启动失败：代理配置不受支持".to_string())?;
  let listener = TcpListener::bind(("127.0.0.1", 0))
    .await
    .map_err(|_| "本地代理桥启动失败：无法监听本地端口，账号视图未打开以避免直连".to_string())?;
  let port = listener
    .local_addr()
    .map(|a| a.port())
    .map_err(|_| "本地代理桥启动失败：无法监听本地端口，账号视图未打开以避免直连".to_string())?;
  // Token baru tiap jembatan dimulai: jembatan lama yang sudah mati
  // tidak meninggalkan kredensial yang masih berlaku.
  let username = format!("bridge-{}", random_hex(8));
  let password = random_hex(16);
  let expected_auth: Arc<str> = Arc::from(format!(
    "Basic {}",
    STANDARD.encode(format!("{username}:{password}"))
  ));
  let signal: ShutdownSignal = (Arc::new(AtomicBool::new(false)), Arc::new(Notify::new()));
  tokio::spawn(accept_loop(listener, upstream, expected_auth, signal.clone()));
  Ok(BridgeHandle {
    port,
    username,
    password,
    shutdown_flag: signal.0,
    shutdown_notify: signal.1,
  })
}

async fn accept_loop(
  listener: TcpListener,
  upstream: Upstream,
  expected_auth: Arc<str>,
  signal: ShutdownSignal,
) {
  loop {
    tokio::select! {
      _ = wait_shutdown(&signal) => {
        break;
      }
      accepted = listener.accept() => {
        match accepted {
          Ok((client, peer)) => {
            if !peer.ip().is_loopback() {
              continue; // hanya loopback, selebihnya ditolak diam-diam
            }
            let up = upstream.clone();
            let auth = Arc::clone(&expected_auth);
            let rx = signal.clone();
            tokio::spawn(async move {
              let _ = handle_client(client, up, auth, rx).await;
            });
          }
          Err(_) => {
            tokio::time::sleep(Duration::from_millis(50)).await;
          }
        }
      }
    }
  }
}

async fn read_headers(stream: &mut TcpStream) -> std::io::Result<(Vec<u8>, Vec<u8>)> {
  // Kembalikan (header utuh termasuk \r\n\r\n, sisa byte sesudah header).
  let mut buf: Vec<u8> = Vec::with_capacity(4096);
  let mut chunk = [0u8; 4096];
  loop {
    if let Some(pos) = find_subslice(&buf, b"\r\n\r\n") {
      let rest = buf.split_off(pos + 4);
      return Ok((buf, rest));
    }
    if buf.len() > MAX_HEADER_BYTES {
      return Err(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        "header too large",
      ));
    }
    let n = stream.read(&mut chunk).await?;
    if n == 0 {
      return Err(std::io::Error::new(
        std::io::ErrorKind::UnexpectedEof,
        "eof in headers",
      ));
    }
    buf.extend_from_slice(&chunk[..n]);
  }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
  haystack
    .windows(needle.len())
    .position(|w| w == needle)
}

fn split_host_port(authority: &str, default_port: u16) -> Option<(String, u16)> {
  let authority = authority.trim();
  if let Some(rest) = authority.strip_prefix('[') {
    // [::1]:443
    let (host, tail) = rest.split_once(']')?;
    let port = tail
      .strip_prefix(':')
      .and_then(|p| p.parse::<u16>().ok())
      .unwrap_or(default_port);
    return Some((host.to_string(), port));
  }
  match authority.rsplit_once(':') {
    Some((host, port)) if !host.is_empty() => {
      Some((host.to_string(), port.parse::<u16>().ok()?))
    }
    _ => Some((authority.to_string(), default_port)),
  }
}

async fn handle_client(
  mut client: TcpStream,
  upstream: Upstream,
  expected_auth: Arc<str>,
  signal: ShutdownSignal,
) -> std::io::Result<()> {
  let (header, rest) = tokio::time::timeout(CONNECT_TIMEOUT, read_headers(&mut client))
    .await
    .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "header timeout"))??;
  let header_text = String::from_utf8_lossy(&header).into_owned();
  let mut lines = header_text.lines();
  let request_line = lines.next().unwrap_or("").to_string();
  let mut parts = request_line.split_whitespace();
  let method = parts.next().unwrap_or("").to_ascii_uppercase();
  let target = parts.next().unwrap_or("").to_string();
  let version = parts.next().unwrap_or("HTTP/1.1").to_string();

  // Token jembatan wajib untuk semua metode (CONNECT maupun
  // absolute-URI). WebView menjawab tantangan 407 lewat handler
  // BasicAuthenticationRequested dengan kredensial acak jembatan ini;
  // proses lokal lain tidak memilikinya dan berhenti di sini. Header
  // yang diterima tidak pernah ditulis ke log.
  let presented_auth = header_text.lines().skip(1).find_map(|line| {
    let (name, value) = line.split_once(':')?;
    if name.trim().eq_ignore_ascii_case("proxy-authorization") {
      Some(value.trim())
    } else {
      None
    }
  });
  let authorized = presented_auth
    .map(|v| constant_time_eq(v.as_bytes(), expected_auth.as_bytes()))
    .unwrap_or(false);
  if !authorized {
    return reply_proxy_auth_required(&mut client).await;
  }

  if method == "CONNECT" {
    let Some((host, port)) = split_host_port(&target, 443) else {
      return reply_error(&mut client, "400 Bad Request").await;
    };
    let started = Instant::now();
    let (mut remote, upstream_rest) = match connect_upstream(&upstream, &host, port).await {
      Ok(s) => s,
      Err(e) => {
        bridge_log(format!("CONNECT {host}:{port} GAGAL upstream: {e}"));
        return reply_error(&mut client, "502 Bad Gateway").await;
      }
    };
    // Frame WebSocket kecil-kecil: matikan Nagle di kedua sisi supaya
    // tidak tertahan delayed-ACK (gejala: halaman termuat, kirim chat
    // tidak bereaksi karena koneksi wss tidak pernah sehat).
    let _ = client.set_nodelay(true);
    let _ = remote.set_nodelay(true);
    client
      .write_all(b"HTTP/1.1 200 Connection Established\r\nProxy-Connection: keep-alive\r\n\r\n")
      .await?;
    if !rest.is_empty() {
      remote.write_all(&rest).await?;
    }
    // Byte sisa dari respons CONNECT proxy HTTP (mis. awal ServerHello
    // TLS yang sudah terlanjur terbaca) wajib diteruskan ke klien.
    if !upstream_rest.is_empty() {
      client.write_all(&upstream_rest).await?;
    }
    let res = relay(&mut client, &mut remote, &signal).await;
    bridge_log(format!(
      "CONNECT {host}:{port} selesai {:?} hasil={}",
      started.elapsed(),
      if res.is_ok() { "ok" } else { "error" }
    ));
    res
  } else if target.to_ascii_lowercase().starts_with("https://") {
    // HTTPS bentuk absolute-URI tidak bisa diteruskan sebagai HTTP biasa
    // (isinya TLS); paksa klien memakai CONNECT.
    reply_error(&mut client, "400 Bad Request").await
  } else if target.to_ascii_lowercase().starts_with("http://") {
    // Permintaan HTTP biasa bentuk absolute-URI dari WebView.
    let Ok(url) = Url::parse(&target) else {
      return reply_error(&mut client, "400 Bad Request").await;
    };
    let Some(host) = url
      .host_str()
      .map(|h| h.trim_start_matches('[').trim_end_matches(']').to_string())
    else {
      return reply_error(&mut client, "400 Bad Request").await;
    };
    let port = url.port_or_known_default().unwrap_or(80);
    let (mut remote, upstream_rest) = match connect_upstream(&upstream, &host, port).await {
      Ok(s) => s,
      Err(_) => return reply_error(&mut client, "502 Bad Gateway").await,
    };
    // Tulis ulang ke origin-form dan buang header khusus proxy.
    let mut path = url.path().to_string();
    if path.is_empty() {
      path = "/".into();
    }
    if let Some(q) = url.query() {
      path.push('?');
      path.push_str(q);
    }
    let is_upgrade = header_text
      .lines()
      .any(|l| l.to_ascii_lowercase().starts_with("upgrade:"));
    let _ = client.set_nodelay(true);
    let _ = remote.set_nodelay(true);
    bridge_log(format!("{method} {host}:{port} upgrade={is_upgrade}"));
    let mut out = format!("{method} {path} {version}\r\n");
    for line in header_text.lines().skip(1) {
      let lower = line.to_ascii_lowercase();
      if lower.starts_with("proxy-connection:") || lower.starts_with("proxy-authorization:") {
        continue;
      }
      // Satu permintaan per tunnel untuk HTTP biasa: tanpa ini WebView
      // memakai ulang koneksi dan mengirim permintaan absolute-URI
      // berikutnya langsung ke origin, yang bisa menggantung. Upgrade
      // WebSocket dikecualikan (header Connection: Upgrade wajib utuh).
      if !is_upgrade && lower.starts_with("connection:") {
        continue;
      }
      out.push_str(line);
      out.push_str("\r\n");
    }
    if !is_upgrade {
      out.push_str("Connection: close\r\n");
    }
    out.push_str("\r\n");
    remote.write_all(out.as_bytes()).await?;
    if !rest.is_empty() {
      remote.write_all(&rest).await?;
    }
    if !upstream_rest.is_empty() {
      client.write_all(&upstream_rest).await?;
    }
    relay(&mut client, &mut remote, &signal).await
  } else {
    reply_error(&mut client, "400 Bad Request").await
  }
}

async fn reply_proxy_auth_required(client: &mut TcpStream) -> std::io::Result<()> {
  let resp = "HTTP/1.1 407 Proxy Authentication Required\r\n\
              Proxy-Authenticate: Basic realm=\"muse-bridge\"\r\n\
              Content-Length: 0\r\nConnection: close\r\n\r\n";
  client.write_all(resp.as_bytes()).await?;
  client.shutdown().await
}

async fn reply_error(client: &mut TcpStream, status: &str) -> std::io::Result<()> {
  let resp = format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
  client.write_all(resp.as_bytes()).await?;
  client.shutdown().await
}

async fn relay(
  client: &mut TcpStream,
  remote: &mut TcpStream,
  signal: &ShutdownSignal,
) -> std::io::Result<()> {
  tokio::select! {
    _ = wait_shutdown(signal) => Ok(()),
    res = tokio::io::copy_bidirectional(client, remote) => res.map(|_| ()),
  }
}

async fn connect_upstream_once(
  upstream: &Upstream,
  dest_host: &str,
  dest_port: u16,
) -> std::io::Result<(TcpStream, Vec<u8>)> {
  match upstream {
    Upstream::Socks5 {
      host,
      port,
      username,
      password,
    } => {
      tokio::time::timeout(
        UPSTREAM_CONNECT_TIMEOUT,
        socks5_connect(host, *port, username, password, dest_host, dest_port),
      )
      .await
      .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "socks5 timeout"))?
      .map(|stream| (stream, Vec::new()))
    }
    Upstream::Http {
      host,
      port,
      username,
      password,
    } => {
      tokio::time::timeout(
        UPSTREAM_CONNECT_TIMEOUT,
        http_proxy_connect(host, *port, username, password, dest_host, dest_port),
      )
      .await
      .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "http proxy timeout"))?
    }
  }
}

async fn connect_upstream(
  upstream: &Upstream,
  dest_host: &str,
  dest_port: u16,
) -> std::io::Result<(TcpStream, Vec<u8>)> {
  // Tujuan IPv6 bisa datang berbentuk "[::1]"; koneksi SOCKS/authority
  // butuh bentuk tanpa kurung (kurung ditambah lagi hanya di authority).
  let dest_host = dest_host.trim_start_matches('[').trim_end_matches(']');
  let mut last_err: Option<std::io::Error> = None;
  for attempt in 1..=UPSTREAM_MAX_ATTEMPTS {
    let started = Instant::now();
    match connect_upstream_once(upstream, dest_host, dest_port).await {
      Ok(pair) => {
        if attempt > 1 {
          bridge_log(format!(
            "upstream {dest_host}:{dest_port} coba-ulang ke-{attempt} berhasil {:?}",
            started.elapsed()
          ));
        }
        return Ok(pair);
      }
      Err(e) => {
        // Penolakan autentikasi/metode tidak akan berubah dengan coba
        // ulang; langsung menyerah supaya kegagalan kredensial cepat
        // terlihat. Timeout/gagal jaringan dicoba sekali lagi, tetap
        // ke proxy akun yang sama — tidak pernah fallback IP PC/rumah.
        let msg = e.to_string();
        let fatal = msg.contains("auth rejected")
          || msg.contains("no acceptable method")
          || msg.contains("credentials too long");
        if fatal || attempt == UPSTREAM_MAX_ATTEMPTS {
          if attempt > 1 {
            bridge_log(format!(
              "upstream {dest_host}:{dest_port} coba-ulang ke-{attempt} tetap gagal {:?}: {e}",
              started.elapsed()
            ));
          }
          return Err(e);
        }
        bridge_log(format!(
          "upstream {dest_host}:{dest_port} percobaan ke-{attempt} gagal {:?}: {e}; coba ulang sekali ke proxy yang sama",
          started.elapsed()
        ));
        last_err = Some(e);
        tokio::time::sleep(Duration::from_millis(500)).await;
      }
    }
  }
  Err(last_err.unwrap_or_else(|| {
    std::io::Error::new(std::io::ErrorKind::Other, "upstream connect gagal")
  }))
}

async fn socks5_connect(
  proxy_host: &str,
  proxy_port: u16,
  username: &str,
  password: &str,
  dest_host: &str,
  dest_port: u16,
) -> std::io::Result<TcpStream> {
  let mut stream = TcpStream::connect((proxy_host, proxy_port)).await?;
  let has_auth = !username.is_empty() || !password.is_empty();
  // Greeting: bila kredensial ada, HANYA tawarkan username/password
  // (0x02) — menawarkan no-auth (0x00) bisa membuat proxy menerima
  // koneksi tanpa autentikasi dan akun jalan di luar identitas proxy-nya.
  if has_auth {
    stream.write_all(&[0x05, 0x01, 0x02]).await?;
  } else {
    stream.write_all(&[0x05, 0x01, 0x00]).await?;
  }
  let mut greeting = [0u8; 2];
  stream.read_exact(&mut greeting).await?;
  if greeting[0] != 0x05 {
    return Err(invalid("socks5 greeting"));
  }
  match greeting[1] {
    0x00 if !has_auth => {}
    0x02 => {
      // RFC 1929 username/password subnegotiation.
      let user = username.as_bytes();
      let pass = password.as_bytes();
      if user.len() > 255 || pass.len() > 255 {
        return Err(invalid("socks5 credentials too long"));
      }
      let mut auth = Vec::with_capacity(3 + user.len() + pass.len());
      auth.push(0x01);
      auth.push(user.len() as u8);
      auth.extend_from_slice(user);
      auth.push(pass.len() as u8);
      auth.extend_from_slice(pass);
      stream.write_all(&auth).await?;
      let mut resp = [0u8; 2];
      stream.read_exact(&mut resp).await?;
      if resp[1] != 0x00 {
        return Err(invalid("socks5 auth rejected"));
      }
    }
    _ => return Err(invalid("socks5 no acceptable method")),
  }

  // CONNECT; nama domain dikirim apa adanya (DNS di sisi proxy, seperti
  // socks5h) supaya tidak ada kebocoran DNS lokal.
  let mut req: Vec<u8> = vec![0x05, 0x01, 0x00];
  match dest_host.parse::<IpAddr>() {
    Ok(IpAddr::V4(ip)) => {
      req.push(0x01);
      req.extend_from_slice(&ip.octets());
    }
    Ok(IpAddr::V6(ip)) => {
      req.push(0x04);
      req.extend_from_slice(&ip.octets());
    }
    Err(_) => {
      let host = dest_host.as_bytes();
      if host.is_empty() || host.len() > 255 {
        return Err(invalid("socks5 dest host"));
      }
      req.push(0x03);
      req.push(host.len() as u8);
      req.extend_from_slice(host);
    }
  }
  req.extend_from_slice(&dest_port.to_be_bytes());
  stream.write_all(&req).await?;

  let mut head = [0u8; 4];
  stream.read_exact(&mut head).await?;
  if head[0] != 0x05 || head[1] != 0x00 {
    return Err(invalid("socks5 connect rejected"));
  }
  // Konsumsi bound address sesuai ATYP.
  match head[3] {
    0x01 => {
      let mut buf = [0u8; 6];
      stream.read_exact(&mut buf).await?;
    }
    0x03 => {
      let mut len = [0u8; 1];
      stream.read_exact(&mut len).await?;
      let mut buf = vec![0u8; len[0] as usize + 2];
      stream.read_exact(&mut buf).await?;
    }
    0x04 => {
      let mut buf = [0u8; 18];
      stream.read_exact(&mut buf).await?;
    }
    _ => return Err(invalid("socks5 reply atyp")),
  }
  Ok(stream)
}

async fn http_proxy_connect(
  proxy_host: &str,
  proxy_port: u16,
  username: &str,
  password: &str,
  dest_host: &str,
  dest_port: u16,
) -> std::io::Result<(TcpStream, Vec<u8>)> {
  let mut stream = TcpStream::connect((proxy_host, proxy_port)).await?;
  let authority = if dest_host.contains(':') {
    format!("[{dest_host}]:{dest_port}")
  } else {
    format!("{dest_host}:{dest_port}")
  };
  let creds = STANDARD.encode(format!("{username}:{password}"));
  let req = format!(
    "CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\nProxy-Authorization: Basic {creds}\r\nProxy-Connection: keep-alive\r\n\r\n"
  );
  stream.write_all(req.as_bytes()).await?;
  // Byte sisa sesudah header respons CONNECT adalah awal data origin
  // (mis. ServerHello) yang sudah terlanjur terbaca; jangan dibuang.
  let (header, rest) = read_headers(&mut stream).await?;
  let status_line = String::from_utf8_lossy(&header)
    .lines()
    .next()
    .unwrap_or("")
    .to_string();
  let code: u16 = status_line
    .split_whitespace()
    .nth(1)
    .and_then(|c| c.parse().ok())
    .unwrap_or(0);
  if !(200..300).contains(&code) {
    return Err(invalid("http proxy connect rejected"));
  }
  Ok((stream, rest))
}

fn invalid(msg: &'static str) -> std::io::Error {
  std::io::Error::new(std::io::ErrorKind::InvalidData, msg)
}
