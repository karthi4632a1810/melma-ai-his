use chrono::Utc;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

use crate::{config::AppConfig, error::{AppError, AppResult}};

type HmacSha256 = Hmac<Sha256>;

const ALLOWED_MIME_TYPES: &[&str] = &[
    "application/pdf",
    "image/png",
    "image/jpeg",
    "image/webp",
    "text/plain",
    "text/csv",
    "text/markdown",
    "application/json",
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    "audio/mpeg",
    "audio/wav",
    "audio/x-wav",
    "audio/mp4",
    "audio/x-m4a",
    "audio/ogg",
    "audio/webm",
    "video/mp4",
    "video/webm",
];

const ALLOWED_EXTENSIONS: &[&str] = &[
    "pdf", "png", "jpg", "jpeg", "webp", "txt", "csv", "md", "markdown", "json", "docx",
    "xlsx", "pptx", "mp3", "wav", "m4a", "ogg", "webm", "mp4",
];

pub fn validate_upload(filename: &str, mime_type: &str, size_bytes: usize, max_bytes: usize) -> AppResult<String> {
    if size_bytes == 0 {
        return Err(AppError::Validation("Uploaded file cannot be empty.".into()));
    }
    if size_bytes > max_bytes {
        return Err(AppError::Validation(format!(
            "File exceeds maximum allowed size of {} MB.",
            max_bytes / (1024 * 1024)
        )));
    }
    let clean_mime = mime_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    if !ALLOWED_MIME_TYPES.contains(&clean_mime.as_str()) {
        return Err(AppError::Validation(format!(
            "Unsupported file type '{clean_mime}'."
        )));
    }
    let safe_name: String = filename
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .take(96)
        .collect();
    if safe_name.is_empty() || safe_name.starts_with('.') {
        return Err(AppError::Validation("Invalid filename.".into()));
    }
    let ext = safe_name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    if !ALLOWED_EXTENSIONS.contains(&ext.as_str()) {
        return Err(AppError::Validation(format!(
            "Unsupported file extension '.{ext}'."
        )));
    }
    Ok(safe_name)
}

/// Validates extension, MIME type, size, AND file content magic bytes to block spoofed uploads.
pub fn validate_upload_bytes(
    filename: &str,
    mime_type: &str,
    bytes: &[u8],
    max_bytes: usize,
) -> AppResult<String> {
    let safe_name = validate_upload(filename, mime_type, bytes.len(), max_bytes)?;
    let ext = safe_name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let ok = match ext.as_str() {
        "pdf" => bytes.starts_with(b"%PDF-"),
        "png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "jpg" | "jpeg" => bytes.starts_with(b"\xFF\xD8\xFF"),
        "webp" => bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP",
        "docx" | "xlsx" | "pptx" => bytes.starts_with(b"PK\x03\x04"),
        "mp3" => bytes.starts_with(b"ID3") || (bytes.len() >= 2 && bytes[0] == 0xFF && matches!(bytes[1], 0xFB | 0xF3 | 0xF2 | 0xE3)),
        "wav" => bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE",
        "m4a" | "mp4" => bytes.len() >= 12 && &bytes[4..8] == b"ftyp",
        "ogg" => bytes.starts_with(b"OggS"),
        "webm" => bytes.starts_with(b"\x1A\x45\xDF\xA3"),
        "txt" | "csv" | "md" | "markdown" | "json" => {
            !bytes.contains(&0u8) && std::str::from_utf8(bytes).is_ok()
        }
        _ => false,
    };
    if !ok {
        return Err(AppError::Validation(format!(
            "File content does not match declared extension '.{ext}'."
        )));
    }
    Ok(safe_name)
}

const BLOCKED_EXECUTABLE_EXTENSIONS: &[&str] = &[
    "exe", "dll", "so", "dylib", "bat", "cmd", "com", "msi", "msp", "scr", "ps1", "psm1", "vbs",
    "vbe", "js", "jse", "wsf", "wsh", "hta", "cpl", "jar", "app", "deb", "rpm", "sh", "bash",
];

/// Permits images, PDF, DOCX, Excel, PPTX, audio, video, archives, data files, and any other
/// non-executable file while still blocking executable binaries/scripts and spoofed headers.
pub fn validate_chat_attachment(
    filename: &str,
    mime_type: &str,
    bytes: &[u8],
    max_bytes: usize,
) -> AppResult<(String, String)> {
    if bytes.is_empty() {
        return Err(AppError::Validation("Uploaded file cannot be empty.".into()));
    }
    if bytes.len() > max_bytes {
        return Err(AppError::Validation(format!(
            "File exceeds maximum allowed size of {} MB.",
            max_bytes / (1024 * 1024)
        )));
    }

    // Strip any directory components from the client-provided filename.
    let base_name = filename.rsplit(['/', '\\']).next().unwrap_or(filename).trim();
    let mut safe_name = String::with_capacity(base_name.len().min(96));
    for c in base_name.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
            safe_name.push(c);
        } else if c.is_whitespace() {
            safe_name.push('_');
        }
        if safe_name.len() >= 96 {
            break;
        }
    }
    let safe_name = safe_name.trim_matches('.').to_string();
    if safe_name.is_empty() {
        return Err(AppError::Validation("Invalid filename.".into()));
    }

    let ext = safe_name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    if !ext.is_empty() && BLOCKED_EXECUTABLE_EXTENSIONS.contains(&ext.as_str()) {
        return Err(AppError::Validation(format!(
            "Executable or script files ('.{ext}') cannot be uploaded."
        )));
    }

    // Block raw PE (MZ) and ELF native executables even if renamed.
    if bytes.starts_with(b"MZ") || bytes.starts_with(b"\x7fELF") {
        return Err(AppError::Validation(
            "Executable binary content is not allowed.".into(),
        ));
    }

    // Guard core document/image types against blatant content spoofing.
    let magic_ok = match ext.as_str() {
        "pdf" => bytes.starts_with(b"%PDF-"),
        "png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "jpg" | "jpeg" => bytes.starts_with(b"\xFF\xD8\xFF"),
        "webp" => bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP",
        "gif" => bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a"),
        "docx" | "xlsx" | "xlsm" | "pptx" | "odt" | "ods" | "odp" => {
            bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06")
        }
        _ => true,
    };
    if !magic_ok {
        return Err(AppError::Validation(format!(
            "File content does not match declared extension '.{ext}'."
        )));
    }

    let raw_mime = mime_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let final_mime = if raw_mime.is_empty() || raw_mime == "application/octet-stream" {
        crate::ai::integrations::guess_mime(&safe_name).to_string()
    } else {
        raw_mime
    };

    Ok((safe_name, final_mime))
}

/// Returns true only for MIME types safe to display inline in browser (`<img>` / PDF iframe).
pub fn is_safe_inline_mime(mime_type: &str) -> bool {
    matches!(
        mime_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase().as_str(),
        "image/png" | "image/jpeg" | "image/webp" | "image/gif" | "application/pdf"
    )
}

/// Returns safe `Content-Disposition` and headers for serving uploaded files without XSS risk.
pub fn safe_download_headers(original_name: &str, mime_type: &str) -> Vec<(axum::http::header::HeaderName, String)> {
    let clean_name: String = original_name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .take(96)
        .collect();
    let fname = if clean_name.is_empty() { "download.bin".to_string() } else { clean_name };
    let clean_mime = mime_type
        .split(';')
        .next()
        .unwrap_or("application/octet-stream")
        .trim()
        .to_ascii_lowercase();
    let inline = is_safe_inline_mime(&clean_mime);
    let is_safe_media = matches!(
        clean_mime.as_str(),
        "audio/mpeg" | "audio/wav" | "audio/x-wav" | "audio/ogg" | "audio/mp4" | "audio/x-m4a" | "audio/webm" | "video/mp4" | "video/webm"
    );
    let disp = if inline || is_safe_media {
        format!("inline; filename=\"{fname}\"")
    } else {
        format!("attachment; filename=\"{fname}\"")
    };
    let served_mime = if clean_mime.is_empty() || (!inline && !is_safe_media && clean_mime.contains("html")) || clean_mime.contains("svg") {
        "application/octet-stream".to_string()
    } else {
        clean_mime
    };
    let csp = if inline {
        "default-src 'self'; frame-ancestors 'self'; object-src 'self'; img-src 'self' data: blob:".to_string()
    } else if is_safe_media {
        "default-src 'none'; media-src 'self'; frame-ancestors 'self'; sandbox".to_string()
    } else {
        "default-src 'none'; sandbox".to_string()
    };
    vec![
        (axum::http::header::CONTENT_TYPE, served_mime),
        (axum::http::header::CONTENT_DISPOSITION, disp),
        (axum::http::header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        (axum::http::header::CONTENT_SECURITY_POLICY, csp),
        (axum::http::header::CACHE_CONTROL, "private, no-store".to_string()),
    ]
}

fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    hex::encode(h.finalize())
}

fn hmac_sha256(key: &[u8], msg: &[u8]) -> Vec<u8> {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC accepts any key size");
    mac.update(msg);
    mac.finalize().into_bytes().to_vec()
}

fn signing_key(secret: &str, date_stamp: &str, region: &str) -> Vec<u8> {
    let k_date = hmac_sha256(format!("AWS4{secret}").as_bytes(), date_stamp.as_bytes());
    let k_region = hmac_sha256(&k_date, region.as_bytes());
    let k_service = hmac_sha256(&k_region, b"s3");
    hmac_sha256(&k_service, b"aws4_request")
}

#[derive(Clone)]
pub struct StorageClient {
    http: reqwest::Client,
    endpoint: String,
    public_endpoint: String,
    bucket: String,
    access_key: String,
    secret_key: String,
    region: String,
}

impl StorageClient {
    pub fn new(config: &AppConfig) -> Self {
        Self {
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(20))
                .build()
                .unwrap_or_default(),
            endpoint: config.minio_endpoint.clone(),
            public_endpoint: config.minio_public_endpoint.clone(),
            bucket: config.minio_bucket.clone(),
            access_key: config.minio_access_key.clone(),
            secret_key: config.minio_secret_key.clone(),
            region: config.minio_region.clone(),
        }
    }

    pub async fn ensure_bucket(&self) {
        let path = format!("/{}", self.bucket);
        let Ok(url) = self.sign_header_request("HEAD", &path, &[], "application/octet-stream") else {
            return;
        };
        if let Ok(resp) = self.http.head(&url.0).headers(url.1).send().await {
            if resp.status().is_success() {
                return;
            }
        }
        if let Ok((put_url, headers)) = self.sign_header_request("PUT", &path, &[], "application/octet-stream") {
            let _ = self.http.put(&put_url).headers(headers).send().await;
        }
    }

    fn sign_header_request(
        &self,
        method: &str,
        canonical_uri: &str,
        payload: &[u8],
        content_type: &str,
    ) -> AppResult<(String, reqwest::header::HeaderMap)> {
        let parsed = url::Url::parse(&self.endpoint)
            .map_err(|e| AppError::Internal(format!("invalid minio endpoint: {e}")))?;
        let host = match parsed.port() {
            Some(p) => format!("{}:{}", parsed.host_str().unwrap_or("minio"), p),
            None => parsed.host_str().unwrap_or("minio").to_string(),
        };

        let now = Utc::now();
        let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
        let date_stamp = now.format("%Y%m%d").to_string();
        let payload_hash = sha256_hex(payload);

        let canonical_headers = format!(
            "content-type:{content_type}\nhost:{host}\nx-amz-content-sha256:{payload_hash}\nx-amz-date:{amz_date}\n"
        );
        let signed_headers = "content-type;host;x-amz-content-sha256;x-amz-date";
        let canonical_request = format!(
            "{method}\n{canonical_uri}\n\n{canonical_headers}\n{signed_headers}\n{payload_hash}"
        );
        let scope = format!("{date_stamp}/{}/s3/aws4_request", self.region);
        let string_to_sign = format!(
            "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
            sha256_hex(canonical_request.as_bytes())
        );
        let sig = hex::encode(hmac_sha256(
            &signing_key(&self.secret_key, &date_stamp, &self.region),
            string_to_sign.as_bytes(),
        ));
        let auth = format!(
            "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed_headers}, Signature={sig}",
            self.access_key
        );

        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            "content-type",
            content_type
                .parse()
                .map_err(|_| AppError::Validation("Invalid Content-Type header.".into()))?,
        );
        headers.insert(
            "x-amz-content-sha256",
            payload_hash
                .parse()
                .map_err(|_| AppError::Internal("invalid payload hash header".into()))?,
        );
        headers.insert(
            "x-amz-date",
            amz_date
                .parse()
                .map_err(|_| AppError::Internal("invalid amz date header".into()))?,
        );
        headers.insert(
            "authorization",
            auth.parse()
                .map_err(|_| AppError::Internal("invalid authorization header".into()))?,
        );

        Ok((format!("{}{canonical_uri}", self.endpoint), headers))
    }

    pub async fn put_object(&self, object_key: &str, bytes: &[u8], content_type: &str) -> AppResult<String> {
        let canonical_uri = format!("/{}/{object_key}", self.bucket);
        let (url, headers) = self.sign_header_request("PUT", &canonical_uri, bytes, content_type)?;
        let resp = self
            .http
            .put(&url)
            .headers(headers)
            .body(bytes.to_vec())
            .send()
            .await
            .map_err(|e| AppError::ServiceUnavailable(format!("Object storage upload failed: {e}")))?;
        if !resp.status().is_success() {
            return Err(AppError::ServiceUnavailable(format!(
                "Object storage returned HTTP {}",
                resp.status()
            )));
        }
        Ok(sha256_hex(bytes))
    }

    pub async fn get_object(&self, object_key: &str) -> AppResult<Vec<u8>> {
        let canonical_uri = format!("/{}/{object_key}", self.bucket);
        let (url, headers) = self.sign_header_request("GET", &canonical_uri, &[], "application/octet-stream")?;
        let resp = self
            .http
            .get(&url)
            .headers(headers)
            .send()
            .await
            .map_err(|e| AppError::ServiceUnavailable(format!("Object storage read failed: {e}")))?;
        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Err(AppError::NotFound("Stored export object not found or expired.".into()));
        }
        if !resp.status().is_success() {
            return Err(AppError::ServiceUnavailable(format!(
                "Object storage returned HTTP {}",
                resp.status()
            )));
        }
        resp.bytes()
            .await
            .map(|b| b.to_vec())
            .map_err(|e| AppError::ServiceUnavailable(format!("Failed reading object bytes: {e}")))
    }

    pub async fn delete_object(&self, object_key: &str) {
        let canonical_uri = format!("/{}/{object_key}", self.bucket);
        if let Ok((url, headers)) = self.sign_header_request("DELETE", &canonical_uri, &[], "application/octet-stream") {
            let _ = self.http.delete(&url).headers(headers).send().await;
        }
    }

    pub fn presign_get_url(&self, object_key: &str, expires_secs: u64) -> AppResult<String> {
        let parsed = url::Url::parse(&self.public_endpoint)
            .map_err(|e| AppError::Internal(format!("invalid public minio endpoint: {e}")))?;
        let host = match parsed.port() {
            Some(p) => format!("{}:{}", parsed.host_str().unwrap_or("localhost"), p),
            None => parsed.host_str().unwrap_or("localhost").to_string(),
        };

        let now = Utc::now();
        let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
        let date_stamp = now.format("%Y%m%d").to_string();
        let scope = format!("{date_stamp}/{}/s3/aws4_request", self.region);
        let credential = format!("{}/{scope}", self.access_key);

        let canonical_uri = format!("/{}/{object_key}", self.bucket);
        let mut params = vec![
            ("X-Amz-Algorithm", "AWS4-HMAC-SHA256".to_string()),
            ("X-Amz-Credential", credential),
            ("X-Amz-Date", amz_date.clone()),
            ("X-Amz-Expires", expires_secs.min(3600).to_string()),
            ("X-Amz-SignedHeaders", "host".to_string()),
        ];
        params.sort_by(|a, b| a.0.cmp(b.0));

        let canonical_query = params
            .iter()
            .map(|(k, v)| format!("{}={}", urlencoding::encode(k), urlencoding::encode(v)))
            .collect::<Vec<_>>()
            .join("&");

        let canonical_request = format!(
            "GET\n{canonical_uri}\n{canonical_query}\nhost:{host}\n\nhost\nUNSIGNED-PAYLOAD"
        );
        let string_to_sign = format!(
            "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
            sha256_hex(canonical_request.as_bytes())
        );
        let sig = hex::encode(hmac_sha256(
            &signing_key(&self.secret_key, &date_stamp, &self.region),
            string_to_sign.as_bytes(),
        ));

        Ok(format!(
            "{}{canonical_uri}?{canonical_query}&X-Amz-Signature={sig}",
            self.public_endpoint
        ))
    }
}
