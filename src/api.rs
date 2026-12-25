//! Stateless manga-server HTTP API client (ureq, blocking).
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const DEFAULT_BASE: &str = "http://127.0.0.1:8080";

pub const DEFAULT_OUTPUT_FORMAT: &str = "original";
pub const DEFAULT_OUTPUT_QUALITY: u32 = 95;

pub fn normalize_output_format(raw: &str) -> Result<&'static str, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "original" => Ok("original"),
        "png" => Ok("png"),
        "jpeg" | "jpg" => Ok("jpeg"),
        "webp" => Ok("webp"),
        other => Err(format!("不支持的输出格式：{other}")),
    }
}

pub fn parse_output_quality(raw: &str) -> Result<u32, String> {
    let t = raw.trim();
    if t.is_empty() {
        return Ok(DEFAULT_OUTPUT_QUALITY);
    }
    match t.parse::<u32>() {
        Ok(q) if (1..=95).contains(&q) => Ok(q),
        _ => Err("输出质量需为 1 到 95 之间的整数".to_string()),
    }
}

pub fn normalize_server_url(raw: &str) -> Result<String, String> {
    let url = raw.trim().trim_end_matches('/');
    if url.is_empty() {
        return Err("请输入服务端地址".into());
    }
    let rest = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
        .ok_or_else(|| "服务端地址需以 http:// 或 https:// 开头".to_string())?;
    if rest.is_empty() || rest.starts_with('/') {
        return Err("服务端地址缺少主机名".into());
    }
    Ok(url.to_string())
}

#[derive(Debug, Clone)]
pub struct ApiError {
    pub http: u16,
    pub code: String,
    pub message: String,
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{} http={}] {}", self.code, self.http, self.message)?;
        if self.is_worker_busy() {
            write!(f, "（服务端模型繁忙或不可用，请稍后重试）")?;
        }
        Ok(())
    }
}
impl std::error::Error for ApiError {}

impl ApiError {
    pub fn is_worker_busy(&self) -> bool {
        self.http == 503 && self.code == "model_unavailable"
    }

    pub fn is_mask_rejected(&self) -> bool {
        self.http == 422
            && matches!(
                self.message.as_str(),
                "invalid mask image" | "mask must be a single-channel grayscale image" | "mask size mismatch"
            )
    }
}

fn err(http: u16, code: &str, message: String) -> ApiError {
    ApiError { http, code: code.to_string(), message }
}

#[derive(Debug, Deserialize)]
pub struct ErrorBody {
    pub code: Option<String>,
    pub message: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct Envelope<T> {
    pub request_id: Option<String>,
    pub status: Option<String>,
    pub result: Option<T>,
    pub usage: Option<Value>,
    pub error: Option<ErrorBody>,
}

pub fn parse_envelope<T: DeserializeOwned>(http: u16, body: &[u8]) -> Result<Envelope<T>, ApiError> {
    let text = String::from_utf8_lossy(body);
    let env: Envelope<T> = serde_json::from_slice(body).map_err(|e| {
        err(
            http,
            "bad_response",
            format!("invalid server response (http {http}): {e}; body[:200]={}", truncate(&text, 200)),
        )
    })?;
    if http >= 400 || env.status.as_deref() == Some("failed") {
        let (code, msg) = match &env.error {
            Some(e) => (
                e.code.clone().unwrap_or_else(|| "http_error".into()),
                e.message.clone().unwrap_or_else(|| text.to_string()),
            ),
            None => ("http_error".to_string(), truncate(&text, 300)),
        };
        return Err(err(http, &code, msg));
    }
    Ok(env)
}

fn truncate(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ModelStatus {
    pub registered: Option<bool>,
    pub running: Option<bool>,
    pub backend: Option<String>,
    pub device: Option<String>,
    pub residency: Option<String>,
    pub vram_mib: Option<i64>,
    pub refs: Option<i64>,
    pub url: Option<String>,
    pub last_used: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Health {
    pub status: Option<String>,
    pub uptime_s: Option<i64>,
    pub started_at: Option<String>,
    pub models: Option<BTreeMap<String, ModelStatus>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Capabilities {
    #[serde(default)]
    pub ocr_models: Vec<String>,
    pub translator: Option<String>,
    #[serde(default)]
    pub translators: Vec<String>,
    pub default_translator: Option<String>,
    pub detector: Option<String>,
    pub detector_ready: Option<bool>,
    pub inpaint_ready: Option<bool>,
    #[serde(default)]
    pub jmanga_ready: Option<bool>,
    #[serde(default, rename = "paddleocr-vl-manga_ready")]
    pub paddleocr_vl_manga_ready: Option<bool>,
    #[serde(default)]
    pub profiles: Vec<String>,
    #[serde(default)]
    pub lang_pairs: Vec<Vec<String>>,
    #[serde(default)]
    pub input_kinds: Vec<String>,
    #[serde(default)]
    pub render_modes: Vec<String>,
    pub file_ttl_seconds: Option<u64>,
    pub limits: Option<Value>,
    pub models: Option<BTreeMap<String, ModelStatus>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct FileRecord {
    #[serde(default)]
    pub file_id: String,
    pub filename: Option<String>,
    pub size: Option<i64>,
    pub sha256: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BBox {
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    #[serde(default)]
    pub w: f64,
    #[serde(default)]
    pub h: f64,
    pub angle: Option<f64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct OcrBlock {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub page: i64,
    pub bbox: Option<BBox>,
    #[serde(default)]
    pub text: String,
    pub confidence: Option<f64>,
    #[serde(default)]
    pub order: i64,
    #[serde(default)]
    pub status: String,
    pub model: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct OcrPage {
    #[serde(default)]
    pub index: i64,
    pub file_id: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub mask_url: Option<String>,
    pub mask_present: Option<bool>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct OcrResult {
    #[serde(default)]
    pub status: String,
    pub model: Option<String>,
    #[serde(default)]
    pub blocks: Vec<OcrBlock>,
    #[serde(default)]
    pub pages: Vec<OcrPage>,
    #[serde(default)]
    pub mask: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct TranslationUnit {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub src: String,
    #[serde(default)]
    pub tgt: String,
    pub lang: Option<String>,
    #[serde(default)]
    pub status: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct TranslationResult {
    pub profile: Option<String>,
    pub model: Option<String>,
    #[serde(default)]
    pub status: String,
    pub glossary_id: Option<String>,
    #[serde(default)]
    pub units: Vec<TranslationUnit>,
    pub usage: Option<Value>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct RenderItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub status: String,
    pub layout: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct RenderResult {
    pub mode: Option<String>,
    #[serde(default)]
    pub status: String,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub url: Option<String>,
    pub erased_url: Option<String>,
    pub mask_url: Option<String>,
    #[serde(default)]
    pub items: Vec<RenderItem>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct UnloadResult {
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub unloaded: Vec<String>,
    #[serde(default)]
    pub already_unloaded: Vec<String>,
    #[serde(default)]
    pub busy: Vec<String>,
    pub errors: Option<Map<String, Value>>,
    pub models: Option<BTreeMap<String, ModelStatus>>,
    pub idle_unload_seconds: Option<i64>,
}

#[derive(Clone)]
pub struct ApiClient {
    base: String,
    short: ureq::Agent,
    files: ureq::Agent,
    ocr: ureq::Agent,
    translate: ureq::Agent,
    render: ureq::Agent,
    unload: ureq::Agent,
    download: ureq::Agent,
}

fn make_agent(global_secs: u64) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(Some(Duration::from_secs(global_secs)))
        .user_agent("TrManga/0.2")
        .build();
    ureq::Agent::new_with_config(config)
}

impl Default for ApiClient {
    fn default() -> Self {
        Self::new(DEFAULT_BASE)
    }
}

impl ApiClient {
    pub fn new(base: &str) -> Self {
        Self {
            base: base.trim_end_matches('/').to_string(),
            short: make_agent(30),
            files: make_agent(60),
            ocr: make_agent(180),
            translate: make_agent(600),
            render: make_agent(300),
            unload: make_agent(120),
            download: make_agent(300),
        }
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    fn finish(result: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<(u16, Vec<u8>), ApiError> {
        match result {
            Ok(resp) => {
                let status = resp.status().as_u16();
                let bytes = resp.into_body().read_to_vec().map_err(|e| err(status, "io_error", e.to_string()))?;
                Ok((status, bytes))
            }
            Err(e) => Err(err(0, "transport_error", e.to_string())),
        }
    }

    fn post_envelope<T: DeserializeOwned>(
        &self,
        path: &str,
        body: &Value,
        agent: &ureq::Agent,
    ) -> Result<Envelope<T>, ApiError> {
        let url = format!("{}{}", self.base, path);
        let payload = serde_json::to_vec(body).unwrap_or_default();
        let req = agent.post(&url).header("Content-Type", "application/json").header("Accept", "application/json");
        let (status, bytes) = Self::finish(req.send(payload))?;
        parse_envelope(status, &bytes)
    }

    fn result<T>(env: Envelope<T>) -> Result<T, ApiError> {
        env.result.ok_or_else(|| err(200, "empty_result", "server returned no result".into()))
    }

    pub fn healthz(&self) -> Result<Health, ApiError> {
        let url = format!("{}/healthz", self.base);
        let (status, bytes) = Self::finish(self.short.get(&url).call())?;
        if status >= 400 {
            return Err(err(status, "http_error", truncate(&String::from_utf8_lossy(&bytes), 300)));
        }
        serde_json::from_slice(&bytes).map_err(|e| err(status, "bad_response", format!("healthz parse: {e}")))
    }

    pub fn capabilities(&self) -> Result<Capabilities, ApiError> {
        let url = format!("{}/v1/capabilities", self.base);
        let (status, bytes) = Self::finish(self.short.get(&url).header("Accept", "application/json").call())?;
        let env: Envelope<Capabilities> = parse_envelope(status, &bytes)?;
        Self::result(env)
    }

    pub fn unload_model(&self, model: Option<&str>) -> Result<UnloadResult, ApiError> {
        let body = match model {
            Some(m) if !m.trim().is_empty() => json!({"model": m}),
            _ => json!({"model": "all"}),
        };
        Self::result(self.post_envelope("/v1/models/unload", &body, &self.unload)?)
    }

    pub fn upload_file(&self, filename: &str, bytes: &[u8]) -> Result<FileRecord, ApiError> {
        let boundary = make_boundary();
        let body = build_multipart(&boundary, &[("file", filename, bytes)], &[]);
        let url = format!("{}/v1/files", self.base);
        let req = self
            .files
            .post(&url)
            .header("Content-Type", format!("multipart/form-data; boundary={boundary}"))
            .header("Accept", "application/json");
        let (status, resp) = Self::finish(req.send(body))?;
        Self::result(parse_envelope::<FileRecord>(status, &resp)?)
    }

    pub fn download_path(&self, path: &str) -> Result<Vec<u8>, ApiError> {
        let url = if path.starts_with("http") { path.to_string() } else { format!("{}{}", self.base, path) };
        let (status, bytes) = Self::finish(self.download.get(&url).call())?;
        if status >= 400 {
            if let Ok(v) = serde_json::from_slice::<Value>(&bytes) {
                if let Some(e) = v.get("error") {
                    return Err(err(
                        status,
                        e.get("code").and_then(|c| c.as_str()).unwrap_or("http_error"),
                        e.get("message").and_then(|m| m.as_str()).unwrap_or("download failed").to_string(),
                    ));
                }
            }
            return Err(err(
                status,
                "http_error",
                format!("download failed http {status}: {}", truncate(&String::from_utf8_lossy(&bytes), 200)),
            ));
        }
        Ok(bytes)
    }

    pub fn download_file(&self, file_id: &str) -> Result<Vec<u8>, ApiError> {
        self.download_path(&format!("/v1/files/{file_id}"))
    }

    pub fn sync_ocr(
        &self,
        filename: &str,
        bytes: &[u8],
        input_kind: &str,
        profile: &str,
        model: &str,
    ) -> Result<OcrResult, ApiError> {
        let boundary = make_boundary();
        let mut fields = vec![("input_kind".to_string(), input_kind.to_string())];
        if !profile.trim().is_empty() {
            fields.push(("profile".to_string(), profile.to_string()));
        }
        if !model.trim().is_empty() {
            fields.push(("model".to_string(), model.to_string()));
        }
        let body = build_multipart(&boundary, &[("file", filename, bytes)], &fields);
        let url = format!("{}/v1/ocr", self.base);
        let req = self
            .ocr
            .post(&url)
            .header("Content-Type", format!("multipart/form-data; boundary={boundary}"))
            .header("Accept", "application/json");
        let (status, resp) = Self::finish(req.send(body))?;
        let env: Envelope<OcrResult> = parse_envelope(status, &resp)?;
        Self::result(env)
    }

    pub fn sync_ocr_file(
        &self,
        file_id: &str,
        input_kind: &str,
        profile: &str,
        model: &str,
    ) -> Result<OcrResult, ApiError> {
        let mut body = Map::new();
        body.insert("file_id".into(), json!(file_id));
        body.insert("input_kind".into(), json!(input_kind));
        if !profile.trim().is_empty() {
            body.insert("profile".into(), json!(profile));
        }
        if !model.trim().is_empty() {
            body.insert("model".into(), json!(model));
        }
        Self::result(self.post_envelope("/v1/ocr", &Value::Object(body), &self.ocr)?)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn sync_translate(
        &self,
        segments: &[(String, String)],
        profile: &str,
        model: &str,
        context: &str,
        glossary: &BTreeMap<String, String>,
        temperature: f64,
    ) -> Result<TranslationResult, ApiError> {
        let segs: Vec<Value> = segments.iter().map(|(id, text)| json!({"id": id, "text": text})).collect();
        let mut body = Map::new();
        body.insert("segments".into(), json!(segs));
        if !profile.trim().is_empty() {
            body.insert("profile".into(), json!(profile));
        }
        if !model.trim().is_empty() {
            body.insert("model".into(), json!(model));
        }
        if !context.is_empty() {
            body.insert("context".into(), json!(context));
        }
        if !glossary.is_empty() {
            body.insert("glossary".into(), json!(glossary));
        }
        body.insert("temperature".into(), json!(temperature));
        Self::result(self.post_envelope("/v1/translate", &Value::Object(body), &self.translate)?)
    }

    pub fn sync_render(
        &self,
        file_id: &str,
        mode: &str,
        mask: Option<&str>,
        translations: &[(String, BBox, String)],
        constrain: bool,
        output_format: &str,
        quality: u32,
    ) -> Result<RenderResult, ApiError> {
        let body = build_render_body(file_id, mode, mask, translations, constrain, output_format, quality);
        Self::result(self.post_envelope("/v1/render", &body, &self.render)?)
    }
}

fn build_render_body(
    file_id: &str,
    mode: &str,
    mask: Option<&str>,
    translations: &[(String, BBox, String)],
    constrain: bool,
    output_format: &str,
    quality: u32,
) -> Value {
    let trs: Vec<Value> = translations
        .iter()
        .map(|(id, b, tgt)| {
            json!({
                "id": id,
                "bbox": {"x": b.x, "y": b.y, "w": b.w, "h": b.h},
                "tgt": tgt,
            })
        })
        .collect();
    let mut body = Map::new();
    body.insert("file_id".into(), json!(file_id));
    body.insert("mode".into(), json!(mode));
    body.insert("translations".into(), json!(trs));
    if let Some(m) = mask {
        if !m.trim().is_empty() {
            body.insert("mask".into(), json!(m));
        }
    }
    if constrain {
        body.insert("constrain".into(), json!(true));
    }
    body.insert("output_format".into(), json!(output_format));
    body.insert("quality".into(), json!(quality));
    Value::Object(body)
}

pub fn make_boundary() -> String {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("----TrMangaBoundary{nanos:032x}")
}

fn escape_filename(name: &str) -> String {
    name.replace(['\\', '"', '\r', '\n'], "_")
}

pub fn build_multipart(boundary: &str, files: &[(&str, &str, &[u8])], fields: &[(String, String)]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    for (k, v) in fields {
        out.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n").as_bytes(),
        );
    }
    for (field, filename, bytes) in files {
        out.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"{}\"\r\nContent-Type: application/octet-stream\r\n\r\n",
                escape_filename(filename)
            )
            .as_bytes(),
        );
        out.extend_from_slice(bytes);
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multipart_contains_file_and_boundary() {
        let body = build_multipart("B", &[("file", "01.png", b"PNGDATA")], &[("input_kind".into(), "page".into())]);
        let s = String::from_utf8_lossy(&body);
        assert!(s.contains("name=\"file\"; filename=\"01.png\""));
        assert!(s.contains("PNGDATA"));
        assert!(s.contains("--B--"));
        assert!(s.contains("input_kind"));
    }

    #[test]
    fn envelope_ok_and_failed() {
        let ok = br#"{"request_id":"r1","status":"ok","result":{"a":1}}"#;
        let env: Envelope<Value> = parse_envelope(200, ok).unwrap();
        assert_eq!(env.status.as_deref(), Some("ok"));
        let bad = br#"{"request_id":"r2","status":"failed","error":{"code":"validation_error","message":"bad input"}}"#;
        let e = parse_envelope::<Value>(422, bad).unwrap_err();
        assert_eq!(e.code, "validation_error");
        assert_eq!(e.http, 422);
    }

    #[test]
    fn boundary_is_uniqueish() {
        let a = make_boundary();
        assert!(a.starts_with("----TrMangaBoundary"));
        assert_ne!(a.len(), 0);
    }

    #[test]
    fn server_url_validation() {
        assert_eq!(normalize_server_url(" http://127.0.0.1:8080/ ").unwrap(), "http://127.0.0.1:8080");
        assert_eq!(normalize_server_url("https://example.com").unwrap(), "https://example.com");
        assert!(normalize_server_url("ftp://x").is_err());
        assert!(normalize_server_url("http://").is_err());
        assert!(normalize_server_url("  ").is_err());
    }

    #[test]
    fn worker_busy_and_mask_rejection() {
        let busy = parse_envelope::<Value>(
            503,
            br#"{"status":"failed","error":{"code":"model_unavailable","message":"ml worker busy"}}"#,
        )
        .unwrap_err();
        assert!(busy.is_worker_busy());
        assert!(busy.to_string().contains("服务端模型繁忙"));

        for message in ["invalid mask image", "mask must be a single-channel grayscale image", "mask size mismatch"] {
            let body = format!(r#"{{"status":"failed","error":{{"code":"validation_error","message":"{message}"}}}}"#);
            let e = parse_envelope::<Value>(422, body.as_bytes()).unwrap_err();
            assert!(e.is_mask_rejected());
            assert!(!e.is_worker_busy());
        }

        let other = parse_envelope::<Value>(
            422,
            br#"{"status":"failed","error":{"code":"validation_error","message":"unknown file_id"}}"#,
        )
        .unwrap_err();
        assert!(!other.is_mask_rejected());
    }

    #[test]
    fn output_format_and_quality_validation() {
        assert_eq!(normalize_output_format("").unwrap(), "original");
        assert_eq!(normalize_output_format(" ORIGINAL ").unwrap(), "original");
        assert_eq!(normalize_output_format("png").unwrap(), "png");
        assert_eq!(normalize_output_format("JPG").unwrap(), "jpeg");
        assert_eq!(normalize_output_format("webp").unwrap(), "webp");
        assert!(normalize_output_format("gif").is_err());

        assert_eq!(parse_output_quality("").unwrap(), 95);
        assert_eq!(parse_output_quality("1").unwrap(), 1);
        assert_eq!(parse_output_quality("95").unwrap(), 95);
        assert!(parse_output_quality("0").is_err());
        assert!(parse_output_quality("96").is_err());
        assert!(parse_output_quality("80.5").is_err());
        assert!(parse_output_quality("true").is_err());
    }

    #[test]
    fn render_body_includes_format_and_quality() {
        let bb = BBox { x: 1.0, y: 2.0, w: 3.0, h: 4.0, angle: None };
        let body = build_render_body(
            "file_x",
            "inpaint_and_typeset",
            Some("/v1/files/file_m"),
            &[("b0".into(), bb, "译文".into())],
            true,
            "original",
            95,
        );
        assert_eq!(body["output_format"], "original");
        assert_eq!(body["quality"], 95);
        assert_eq!(body["mask"], "/v1/files/file_m");
        assert_eq!(body["constrain"], true);
        assert_eq!(body["translations"][0]["id"], "b0");
        let body_png = build_render_body("file_x", "inpaint_only", None, &[], false, "png", 70);
        assert_eq!(body_png["output_format"], "png");
        assert_eq!(body_png["quality"], 70);
        assert!(body_png.get("mask").is_none());
    }
}
