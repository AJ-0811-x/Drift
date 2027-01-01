//! Google sign-in (system browser, PKCE, loopback) and sync through the app's
//! own hidden folder in the user's Google Drive. No server of ours.
use crate::{sources::agent, store::Library};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    thread::sleep,
    time::{Duration, Instant},
};

const SCOPE: &str = "openid email https://www.googleapis.com/auth/drive.appdata";
const OFFLINE: &str = "Google could not be reached. Check your connection.";
pub const EXPIRED: &str = "Google asks you to sign in again.";

#[derive(Clone)]
pub struct Urls {
    pub token: String,
    pub drive: String,
}

impl Default for Urls {
    fn default() -> Self {
        Urls { token: "https://oauth2.googleapis.com/token".into(), drive: "https://www.googleapis.com".into() }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Client {
    pub id: String,
    pub secret: String,
}

impl Client {
    /// Reads the file that Google Cloud offers for a "Desktop app" client.
    pub fn parse(text: &str) -> Option<Client> {
        let v: Value = serde_json::from_str(text).ok()?;
        let c = v.get("installed")?;
        Some(Client { id: c["client_id"].as_str()?.into(), secret: c["client_secret"].as_str()?.into() })
    }
}

/// Kept in Windows Credential Manager or the Mac Keychain, never in a file.
#[derive(Clone, Serialize, Deserialize)]
pub struct Account {
    pub email: String,
    pub refresh: String,
}

fn random() -> String {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("the system has random numbers");
    B64.encode(bytes)
}

pub fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        let hex = b.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        match (b[i], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                i += 3;
            }
            (c, _) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into()
}

fn param<'a>(query: &'a str, name: &str) -> Option<&'a str> {
    query.split('&').find_map(|p| p.strip_prefix(name)?.strip_prefix('='))
}

pub fn sign_in(client: &Client, urls: &Urls, open: impl FnOnce(&str) -> Result<(), String>) -> Result<Account, String> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let redirect = format!("http://127.0.0.1:{port}");
    let (state, verifier) = (random(), random());
    let challenge = B64.encode(Sha256::digest(&verifier));
    open(&format!(
        "https://accounts.google.com/o/oauth2/v2/auth?response_type=code&client_id={}&redirect_uri={}&scope={}&state={state}&code_challenge={challenge}&code_challenge_method=S256&access_type=offline&prompt=consent",
        encode(&client.id), encode(&redirect), encode(SCOPE),
    ))?;
    let code = wait_for_code(&listener, &state)?;
    let body = token(urls, &[
        ("grant_type", "authorization_code"),
        ("code", &code),
        ("redirect_uri", &redirect),
        ("code_verifier", &verifier),
        ("client_id", &client.id),
        ("client_secret", &client.secret),
    ])?;
    if !body["scope"].as_str().unwrap_or_default().contains("drive.appdata") {
        return Err("Sync needs the Drive permission. Sign in again and leave its box checked.".into());
    }
    // Straight from Google over TLS, so the signature needs no second check.
    let email = body["id_token"]
        .as_str()
        .and_then(|t| B64.decode(t.split('.').nth(1)?).ok())
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| Some(v["email"].as_str()?.to_string()))
        .unwrap_or_else(|| "Google account".into());
    let refresh = body["refresh_token"].as_str().ok_or("Google did not finish the sign-in. Try again.")?;
    Ok(Account { email, refresh: refresh.into() })
}

fn wait_for_code(listener: &TcpListener, state: &str) -> Result<String, String> {
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let end = Instant::now() + Duration::from_secs(180);
    while Instant::now() < end {
        let Ok((mut stream, _)) = listener.accept() else {
            sleep(Duration::from_millis(100));
            continue;
        };
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let mut line = String::new();
        let _ = BufReader::new(&stream).read_line(&mut line);
        let query = line.split(' ').nth(1).and_then(|p| p.split_once('?')).map_or("", |p| p.1);
        // Anything without our state is not the answer we asked for.
        let ours = param(query, "state") == Some(state);
        let text = if ours { "Done. You can close this tab and go back to Drift." } else { "Not found" };
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{text}",
            text.len()
        );
        if ours {
            return param(query, "code").map(decode).ok_or("The sign-in was cancelled.".into());
        }
    }
    Err("The sign-in took too long. Try again.".into())
}

fn token(urls: &Urls, form: &[(&str, &str)]) -> Result<Value, String> {
    let mut res = agent().post(&urls.token).send_form(form.iter().copied()).map_err(|_| OFFLINE)?;
    let status = res.status().as_u16();
    let body: Value = res.body_mut().read_json().map_err(|_| OFFLINE)?;
    match (status, body["error"].as_str()) {
        (200, _) => Ok(body),
        (_, Some("invalid_grant")) => Err(EXPIRED.into()),
        (_, Some("invalid_client")) => Err("Google does not accept this app's client file.".into()),
        _ => Err("Google did not accept the request. Try again.".into()),
    }
}

pub fn access(client: &Client, urls: &Urls, account: &Account) -> Result<String, String> {
    let body = token(urls, &[
        ("grant_type", "refresh_token"),
        ("refresh_token", &account.refresh),
        ("client_id", &client.id),
        ("client_secret", &client.secret),
    ])?;
    Ok(body["access_token"].as_str().ok_or(OFFLINE)?.into())
}

/// Downloads the library, merges it with `local` and uploads the result if it changed.
// shortcut: two devices syncing in the same second can miss one round; the next sync repairs it.
pub fn sync(urls: &Urls, access: &str, local: &Library) -> Result<Library, String> {
    let http = agent();
    let auth = format!("Bearer {access}");
    let check = |status: u16| match status {
        200 => Ok(()),
        403 => Err("Google Drive refused the sync. Check that the Drive API is on for this app.".to_string()),
        s => Err(format!("Google Drive could not sync right now ({s}).")),
    };
    let mut res = http
        .get(format!("{}/drive/v3/files", urls.drive))
        .header("Authorization", &auth)
        .query("spaces", "appDataFolder")
        .query("q", "name='library.json'")
        .query("orderBy", "createdTime")
        .query("fields", "files(id)")
        .call()
        .map_err(|_| OFFLINE)?;
    check(res.status().as_u16())?;
    let list: Value = res.body_mut().read_json().map_err(|_| OFFLINE)?;
    let mut merged = local.clone();
    let mut res = if let Some(id) = list["files"][0]["id"].as_str() {
        let mut res = http
            .get(format!("{}/drive/v3/files/{id}?alt=media", urls.drive))
            .header("Authorization", &auth)
            .call()
            .map_err(|_| OFFLINE)?;
        check(res.status().as_u16())?;
        // An unreadable copy is an error, so it is never overwritten.
        let remote: Library = res.body_mut().read_json().map_err(|_| "The synced library could not be read.")?;
        merged.merge(remote.clone());
        merged.bin.clear(); // what files there are is no news for other computers
        if merged == remote {
            return Ok(merged);
        }
        http.patch(format!("{}/upload/drive/v3/files/{id}?uploadType=media", urls.drive))
            .header("Authorization", &auth)
            .send_json(&merged)
    } else {
        let meta = json!({"name": "library.json", "parents": ["appDataFolder"]});
        let data = serde_json::to_string(&merged).map_err(|e| e.to_string())?;
        let part = "Content-Type: application/json; charset=UTF-8\r\n\r\n";
        http.post(format!("{}/upload/drive/v3/files?uploadType=multipart", urls.drive))
            .header("Authorization", &auth)
            .header("Content-Type", "multipart/related; boundary=drift-part")
            .send(format!("--drift-part\r\n{part}{meta}\r\n--drift-part\r\n{part}{data}\r\n--drift-part--"))
    }
    .map_err(|_| OFFLINE)?;
    check(res.status().as_u16())?;
    let _ = res.body_mut().read_to_string();
    Ok(merged)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Item;
    use std::{
        io::Read,
        net::TcpStream,
        sync::{Arc, Mutex},
        thread,
    };

    /// A tiny stand-in for Google: one token address and one Drive file.
    fn mock() -> (Urls, Arc<Mutex<Option<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let file = Arc::new(Mutex::new(None::<String>));
        let store = file.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut r = BufReader::new(stream.try_clone().unwrap());
                let (mut first, mut len, mut chunked) = (String::new(), 0, false);
                r.read_line(&mut first).unwrap();
                loop {
                    let mut h = String::new();
                    r.read_line(&mut h).unwrap();
                    let h = h.trim().to_lowercase();
                    if let Some(n) = h.strip_prefix("content-length: ") {
                        len = n.parse().unwrap();
                    }
                    chunked |= h == "transfer-encoding: chunked";
                    if h.is_empty() {
                        break;
                    }
                }
                assert!(!chunked);
                let mut body = vec![0; len];
                r.read_exact(&mut body).unwrap();
                let body = String::from_utf8(body).unwrap();
                let mut saved = store.lock().unwrap();
                let answer = if first.starts_with("POST /token") {
                    if body.contains("refresh_token=revoked") {
                        r#"{"error":"invalid_grant"}"#.to_string()
                    } else {
                        assert!(body.contains("client_secret=s"));
                        let id = B64.encode(r#"{"email":"ann@example.com"}"#);
                        json!({"access_token": "t", "refresh_token": "r", "scope": SCOPE, "id_token": format!("h.{id}.s")}).to_string()
                    }
                } else if first.starts_with("GET /drive/v3/files/one?alt=media") {
                    saved.clone().unwrap()
                } else if first.starts_with("GET /drive/v3/files?") {
                    if saved.is_some() { r#"{"files":[{"id":"one"}]}"# } else { r#"{"files":[]}"# }.to_string()
                } else if first.starts_with("POST /upload") {
                    let json = body.split("\r\n\r\n").nth(2).unwrap();
                    *saved = Some(json.split("\r\n--drift-part--").next().unwrap().into());
                    "{}".into()
                } else {
                    assert!(first.starts_with("PATCH /upload/drive/v3/files/one"), "{first}");
                    *saved = Some(body);
                    "{}".into()
                };
                let code = if answer.contains("invalid_grant") { 400 } else { 200 };
                write!(stream, "HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{answer}", answer.len()).unwrap();
            }
        });
        (Urls { token: format!("{base}/token"), drive: base }, file)
    }

    fn with(id: &str) -> Library {
        let mut lib = Library::default();
        lib.put(Item { id: id.into(), ext: "mp4".into(), ..Default::default() });
        lib.play(id);
        lib
    }

    #[test]
    fn a_new_device_gets_the_library_and_history() {
        let (urls, _) = mock();
        let a = sync(&urls, "t", &with("sea")).unwrap();
        let b = sync(&urls, "t", &Library::default()).unwrap();
        assert_eq!(a, b);
        assert_eq!(b.current, "sea");
        assert_eq!(b.history.len(), 1);
        let c = sync(&urls, "t", &with("sky")).unwrap();
        assert!(c.get("sea").is_some() && c.get("sky").is_some());
        assert_eq!(sync(&urls, "t", &a).unwrap(), c, "the first device catches up");
    }

    #[test]
    fn a_removal_from_another_device_is_not_sent_back() {
        let (urls, file) = mock();
        let here = sync(&urls, "t", &with("sea")).unwrap();
        let mut there = here.clone();
        let sea = there.find("sea").unwrap();
        (sea.removed, sea.updated) = (true, sea.updated + 1);
        sync(&urls, "t", &there).unwrap();
        let before = file.lock().unwrap().clone();
        let merged = sync(&urls, "t", &here).unwrap();
        assert!(merged.get("sea").is_none() && merged.bin.is_empty() && *file.lock().unwrap() == before);
    }

    #[test]
    fn an_unreadable_copy_is_not_overwritten() {
        let (urls, file) = mock();
        *file.lock().unwrap() = Some("broken".into());
        assert!(sync(&urls, "t", &with("sea")).is_err());
        assert_eq!(file.lock().unwrap().as_deref(), Some("broken"));
    }

    #[test]
    fn sign_in_ignores_strangers_and_reads_the_email() {
        let (urls, _) = mock();
        let client = Client::parse(r#"{"installed":{"client_id":"c","client_secret":"s"}}"#).unwrap();
        let account = sign_in(&client, &urls, |url| {
            let port: u16 = param(url, "redirect_uri").unwrap().rsplit_once("%3A").unwrap().1.parse().unwrap();
            let state = param(url, "state").unwrap().to_string();
            assert!(url.contains("code_challenge_method=S256"));
            thread::spawn(move || {
                for path in ["/favicon.ico".to_string(), "/?code=bad&state=wrong".into(), format!("/?state={state}&code=4%2Fok")] {
                    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
                    write!(s, "GET {path} HTTP/1.1\r\n\r\n").unwrap();
                    let _ = s.read_to_string(&mut String::new());
                }
            });
            Ok(())
        })
        .unwrap();
        assert_eq!((account.email.as_str(), account.refresh.as_str()), ("ann@example.com", "r"));
        assert_eq!(access(&client, &urls, &account).unwrap(), "t");
        let revoked = Account { refresh: "revoked".into(), ..account };
        assert_eq!(access(&client, &urls, &revoked).unwrap_err(), EXPIRED);
    }

    #[test]
    fn web_clients_are_not_accepted() {
        assert_eq!(Client::parse(r#"{"web":{"client_id":"c","client_secret":"s"}}"#), None);
        assert_eq!(decode("4%2Fab%zz"), "4/ab%zz");
    }
}
