use crate::db::{
    export_user_sync_payload, import_user_sync_payload, mark_google_synced, UserSyncPayload,
};
use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const REDIRECT_URI: &str = "http://127.0.0.1:18423/callback";
const DRIVE_SYNC_FILE: &str = "fit_journal_sync.json";

pub struct GoogleAuthResult {
    pub sub: String,
    pub email: String,
    pub name: String,
    pub refresh_token: String,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: String,
}

#[derive(Deserialize)]
struct UserInfoResponse {
    sub: String,
    #[serde(default)]
    email: String,
    #[serde(default)]
    name: String,
}

#[derive(Deserialize)]
struct DriveFileList {
    #[serde(default)]
    files: Vec<DriveFile>,
}

#[derive(Deserialize)]
struct DriveFile {
    id: String,
}

pub fn open_url(url: &str) {
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(url).spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
    #[cfg(target_os = "android")]
    {
        if let Ok(escaped) = serde_json::to_string(url) {
            let _ = dioxus::document::eval(&format!("window.open({escaped}, '_blank');"));
        }
    }
}

fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn url_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

pub async fn start_google_auth(
    client_id: String,
    client_secret: String,
) -> Result<GoogleAuthResult, String> {
    if client_id.trim().is_empty() {
        return Err("Введите Google OAuth Client ID в настройках синхронизации.".into());
    }

    let listener = TcpListener::bind("127.0.0.1:18423")
        .await
        .map_err(|e| format!("Не удалось открыть локальный порт 18423: {e}"))?;

    let scope = "openid email profile https://www.googleapis.com/auth/drive.appdata";
    let auth_url = format!(
        "https://accounts.google.com/o/oauth2/v2/auth?client_id={}&redirect_uri={}&response_type=code&scope={}&access_type=offline&prompt=select_account%20consent",
        url_encode(client_id.trim()),
        url_encode(REDIRECT_URI),
        url_encode(scope),
    );

    open_url(&auth_url);

    let (mut socket, _) = listener
        .accept()
        .await
        .map_err(|e| format!("Ошибка ожидания ответа от браузера: {e}"))?;

    let mut buf = [0u8; 4096];
    let n = socket
        .read(&mut buf)
        .await
        .map_err(|e| format!("Ошибка чтения ответа: {e}"))?;
    let req_text = String::from_utf8_lossy(&buf[..n]);

    let first_line = req_text.lines().next().unwrap_or("");
    let path = first_line.split_whitespace().nth(1).unwrap_or("");
    let query = path.split('?').nth(1).unwrap_or("");

    let mut code = String::new();
    for pair in query.split('&') {
        let mut kv = pair.splitn(2, '=');
        if kv.next() == Some("code") {
            if let Some(v) = kv.next() {
                code = url_decode(v);
            }
        }
    }

    let html = if code.is_empty() {
        "<html><body style='font-family:sans-serif;background:#0b0d12;color:#fff;padding:40px'><h2>Авторизация отменена</h2><p>Закройте вкладку и попробуйте снова.</p></body></html>"
    } else {
        "<html><body style='font-family:sans-serif;background:#0b0d12;color:#22c55e;padding:40px'><h2>Google-аккаунт подключён!</h2><p style='color:#fff'>Можете закрыть эту вкладку и вернуться в Fit Journal.</p></body></html>"
    };
    let resp = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        html.len(),
        html
    );
    let _ = socket.write_all(resp.as_bytes()).await;

    if code.is_empty() {
        return Err("Код авторизации от Google не получен.".into());
    }

    let body = format!(
        "code={}&client_id={}&client_secret={}&redirect_uri={}&grant_type=authorization_code",
        url_encode(&code),
        url_encode(client_id.trim()),
        url_encode(client_secret.trim()),
        url_encode(REDIRECT_URI),
    );

    let client = reqwest::Client::new();
    let token_res = client
        .post("https://oauth2.googleapis.com/token")
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .map_err(|e| format!("Ошибка запроса токена: {e}"))?;

    if !token_res.status().is_success() {
        let txt = token_res.text().await.unwrap_or_default();
        return Err(format!("Google отклонил обмен токена: {txt}"));
    }

    let token: TokenResponse = token_res
        .json()
        .await
        .map_err(|e| format!("Ошибка разбора токена: {e}"))?;

    let info_res = client
        .get("https://www.googleapis.com/oauth2/v3/userinfo")
        .bearer_auth(&token.access_token)
        .send()
        .await
        .map_err(|e| format!("Ошибка загрузки профиля Google: {e}"))?;

    let info: UserInfoResponse = info_res
        .json()
        .await
        .map_err(|e| format!("Ошибка разбора профиля Google: {e}"))?;

    Ok(GoogleAuthResult {
        sub: info.sub,
        email: info.email,
        name: info.name,
        refresh_token: token.refresh_token,
    })
}

async fn refresh_access_token(
    client_id: &str,
    client_secret: &str,
    refresh_token: &str,
) -> Result<String, String> {
    if client_id.trim().is_empty() {
        return Err("Укажите Google OAuth Client ID в настройках.".into());
    }
    if refresh_token.trim().is_empty() {
        return Err("Сначала войдите в Google-аккаунт.".into());
    }
    let body = format!(
        "client_id={}&client_secret={}&refresh_token={}&grant_type=refresh_token",
        url_encode(client_id.trim()),
        url_encode(client_secret.trim()),
        url_encode(refresh_token.trim()),
    );

    let client = reqwest::Client::new();
    let res = client
        .post("https://oauth2.googleapis.com/token")
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .map_err(|e| format!("Ошибка обновления токена: {e}"))?;

    if !res.status().is_success() {
        let txt = res.text().await.unwrap_or_default();
        return Err(format!("Не удалось обновить токен Google: {txt}"));
    }

    let token: TokenResponse = res
        .json()
        .await
        .map_err(|e| format!("Ошибка разбора ответа токена: {e}"))?;
    Ok(token.access_token)
}

async fn find_drive_sync_file_id(
    client: &reqwest::Client,
    access_token: &str,
) -> Result<Option<String>, String> {
    let url = format!(
        "https://www.googleapis.com/drive/v3/files?spaces=appDataFolder&q=name%3D'{}'&fields=files(id)",
        DRIVE_SYNC_FILE
    );
    let res = client
        .get(&url)
        .bearer_auth(access_token)
        .send()
        .await
        .map_err(|e| format!("Ошибка поиска файла на Google Диске: {e}"))?;

    if !res.status().is_success() {
        let txt = res.text().await.unwrap_or_default();
        return Err(format!("Ошибка Google Drive API: {txt}"));
    }

    let list: DriveFileList = res
        .json()
        .await
        .map_err(|e| format!("Ошибка разбора списка файлов: {e}"))?;

    Ok(list.files.into_iter().next().map(|f| f.id))
}

pub async fn upload_user_to_google(
    user_id: i64,
    client_id: String,
    client_secret: String,
    refresh_token: String,
) -> Result<(), String> {
    let payload = export_user_sync_payload(user_id)?;
    let bytes = serde_json::to_vec_pretty(&payload)
        .map_err(|e| format!("Ошибка сериализации данных: {e}"))?;

    let access_token = refresh_access_token(&client_id, &client_secret, &refresh_token).await?;
    let client = reqwest::Client::new();

    if let Some(file_id) = find_drive_sync_file_id(&client, &access_token).await? {
        let url = format!(
            "https://www.googleapis.com/upload/drive/v3/files/{file_id}?uploadType=media"
        );
        let res = client
            .patch(&url)
            .bearer_auth(&access_token)
            .header("Content-Type", "application/json")
            .body(bytes)
            .send()
            .await
            .map_err(|e| format!("Ошибка выгрузки данных: {e}"))?;

        if !res.status().is_success() {
            let txt = res.text().await.unwrap_or_default();
            return Err(format!("Google Drive вернул ошибку: {txt}"));
        }
    } else {
        let boundary = "fit_journal_sync_boundary_992";
        let meta = format!(
            "{{\"name\":\"{DRIVE_SYNC_FILE}\",\"parents\":[\"appDataFolder\"]}}"
        );
        let mut body = Vec::new();
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{meta}\r\n--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(&bytes);
        body.extend_from_slice(format!("\r\n--{boundary}--").as_bytes());

        let res = client
            .post("https://www.googleapis.com/upload/drive/v3/files?uploadType=multipart")
            .bearer_auth(&access_token)
            .header(
                "Content-Type",
                format!("multipart/related; boundary={boundary}"),
            )
            .body(body)
            .send()
            .await
            .map_err(|e| format!("Ошибка создания файла на Google Диске: {e}"))?;

        if !res.status().is_success() {
            let txt = res.text().await.unwrap_or_default();
            return Err(format!("Google Drive вернул ошибку: {txt}"));
        }
    }

    mark_google_synced(user_id);
    Ok(())
}

pub async fn download_user_from_google(
    user_id: i64,
    client_id: String,
    client_secret: String,
    refresh_token: String,
) -> Result<usize, String> {
    let access_token = refresh_access_token(&client_id, &client_secret, &refresh_token).await?;
    let client = reqwest::Client::new();

    let Some(file_id) = find_drive_sync_file_id(&client, &access_token).await? else {
        return Err("В облаке Google для этого аккаунта пока нет сохранённых данных.".into());
    };

    let url = format!("https://www.googleapis.com/drive/v3/files/{file_id}?alt=media");
    let res = client
        .get(&url)
        .bearer_auth(&access_token)
        .send()
        .await
        .map_err(|e| format!("Ошибка скачивания данных: {e}"))?;

    if !res.status().is_success() {
        let txt = res.text().await.unwrap_or_default();
        return Err(format!("Google Drive вернул ошибку: {txt}"));
    }

    let payload: UserSyncPayload = res
        .json()
        .await
        .map_err(|e| format!("Ошибка разбора облачных данных: {e}"))?;

    let added = import_user_sync_payload(user_id, payload)?;
    mark_google_synced(user_id);
    Ok(added)
}