use std::f32::consts::PI;
use std::sync::Arc;
use std::time::Duration;

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;
use tokio::sync::Mutex;
use tokio::time::Instant;
use uuid::Uuid;

pub const DEFAULT_DOUBAO_API_BASE: &str = "https://openspeech.bytedance.com";
/// 豆包语音合成大模型 3.0（Seed-TTS 3.0）的独立接入域名。
pub const DEFAULT_DOUBAO3_API_BASE: &str = "https://voice.cn-beijing.volces.com";
pub const DOUBAO3_MODEL_ID: &str = "doubao-seed-tts-3.0";

const MAX_HTTP_BODY_BYTES: usize = 16 * 1024 * 1024;
const MAX_PCM_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ProviderKind {
    /// 语音合成大模型 3.0（Seed-TTS 3.0，`voice.cn-beijing.volces.com`，仅 3.0 音色）
    #[value(name = "doubao-3")]
    Doubao3,
    DoubaoV3,
    DoubaoV1,
    /// Zero-credential offline placeholder tone provider for dev/CI builds.
    Stub,
}

impl ProviderKind {
    pub const fn id_str(self) -> &'static str {
        match self {
            Self::Doubao3 => "doubao-3",
            Self::DoubaoV3 => "doubao-v3",
            Self::DoubaoV1 => "doubao-v1",
            Self::Stub => "stub",
        }
    }
}

#[derive(Debug, Clone)]
pub struct SynthParams {
    pub pack_id: String,
    pub clip_id: String,
    pub variant_index: usize,
    pub text: String,
    pub voice_type: String,
    pub resource_id: String,
    pub cluster: String,
    pub speed_ratio: f32,
    pub loudness_rate: i32,
    pub emotion: Option<String>,
    pub emotion_scale: Option<u8>,
    pub sample_rate: u32,
}

#[derive(Debug, Error)]
pub enum TtsError {
    #[error("retryable TTS error: {0}")]
    Retryable(String),
    #[error("fatal TTS error: {0}")]
    Fatal(String),
}

/// Pre-flight check preventing Volcengine resource/voice mismatches before spending requests.
pub fn validate_doubao_voice_resource(resource_id: &str, voice_type: &str) -> Result<(), TtsError> {
    let is_v3_voice = voice_type.ends_with("_v3_uranus_bigtts");
    if resource_id.contains("3.0") && !is_v3_voice {
        return Err(TtsError::Fatal(format!(
            "resource_id `{resource_id}` (Seed-TTS 3.0) only accepts 3.0 voices (*_v3_uranus_bigtts), \
             got `{voice_type}`. Pick a voice from 音色列表-TTS3.0 (e.g. multi_female_zhixingnv_v3_uranus_bigtts)."
        )));
    }
    if !resource_id.contains("3.0") && is_v3_voice {
        return Err(TtsError::Fatal(format!(
            "3.0 voice `{voice_type}` requires resource_id `seed-tts-3.0` (and --provider doubao-3), \
             got `{resource_id}`."
        )));
    }
    if resource_id.contains("2.0")
        && (voice_type.ends_with("_mars_bigtts") || voice_type.ends_with("_moon_bigtts"))
    {
        return Err(TtsError::Fatal(format!(
            "resource_id `{resource_id}` requires Seed-TTS 2.0 voice (*_uranus_bigtts), \
             got 1.0 voice `{voice_type}`. Switch voice_type or set resource_id = \"seed-tts-1.0\"."
        )));
    }
    if resource_id.contains("1.0") && voice_type.ends_with("_uranus_bigtts") {
        return Err(TtsError::Fatal(format!(
            "resource_id `{resource_id}` (1.0) does not match Seed-TTS 2.0/3.0 voice `{voice_type}`. \
             Set resource_id = \"seed-tts-2.0\" or pick a 1.0 voice."
        )));
    }
    Ok(())
}

/// Convert canonical `speed_ratio` `[0.5, 2.0]` to Doubao V3 integer `speech_rate` `[-50, 100]`.
pub fn speed_ratio_to_speech_rate(speed_ratio: f32) -> i32 {
    ((speed_ratio - 1.0) * 100.0).round().clamp(-50.0, 100.0) as i32
}

/// Async token-bucket style spacing limiter enforcing a steady maximum QPS.
#[derive(Clone)]
pub struct RateLimiter {
    interval: Duration,
    next_slot: Arc<Mutex<Instant>>,
}

impl RateLimiter {
    pub fn new(qps: f32) -> Self {
        let qps = qps.max(0.1);
        let interval = Duration::from_secs_f32(1.0 / qps);
        Self {
            interval,
            next_slot: Arc::new(Mutex::new(Instant::now())),
        }
    }

    pub async fn wait(&self) {
        let sleep_until = {
            let mut next = self.next_slot.lock().await;
            let now = Instant::now();
            let scheduled = if *next > now { *next } else { now };
            *next = scheduled + self.interval;
            scheduled
        };
        tokio::time::sleep_until(sleep_until).await;
    }
}

pub enum ActiveProvider {
    Doubao3(Doubao3HttpProvider),
    DoubaoV3(DoubaoV3HttpProvider),
    DoubaoV1(DoubaoV1HttpProvider),
    Stub(StubToneProvider),
}

impl ActiveProvider {
    pub fn from_env(kind: ProviderKind) -> Result<Self, TtsError> {
        match kind {
            ProviderKind::Doubao3 => Ok(Self::Doubao3(Doubao3HttpProvider::from_env()?)),
            ProviderKind::DoubaoV3 => Ok(Self::DoubaoV3(DoubaoV3HttpProvider::from_env()?)),
            ProviderKind::DoubaoV1 => Ok(Self::DoubaoV1(DoubaoV1HttpProvider::from_env()?)),
            ProviderKind::Stub => Ok(Self::Stub(StubToneProvider)),
        }
    }

    pub const fn id_str(&self) -> &'static str {
        match self {
            Self::Doubao3(_) => "doubao-3",
            Self::DoubaoV3(_) => "doubao-v3",
            Self::DoubaoV1(_) => "doubao-v1",
            Self::Stub(_) => "stub",
        }
    }

    pub async fn synthesize_with_retry(
        &self,
        params: &SynthParams,
        limiter: &RateLimiter,
    ) -> Result<Vec<i16>, TtsError> {
        const MAX_ATTEMPTS: u32 = 5;
        let mut last_err = None;
        for attempt in 0..MAX_ATTEMPTS {
            if !matches!(self, Self::Stub(_)) {
                limiter.wait().await;
            }
            let result = match self {
                Self::Doubao3(p) => p.synthesize_pcm(params).await,
                Self::DoubaoV3(p) => p.synthesize_pcm(params).await,
                Self::DoubaoV1(p) => p.synthesize_pcm(params).await,
                Self::Stub(p) => Ok(p.synthesize_pcm(params)),
            };
            match result {
                Ok(pcm) => return Ok(pcm),
                Err(err @ TtsError::Fatal(_)) => return Err(err),
                Err(TtsError::Retryable(msg)) => {
                    last_err = Some(msg);
                    if attempt + 1 < MAX_ATTEMPTS {
                        let base_ms = 500u64 * (1u64 << attempt);
                        // Deterministic lightweight jitter in [0.8x, 1.2x].
                        let jitter_pct = 80 + ((params.variant_index as u64 * 17 + attempt as u64 * 13) % 41);
                        let delay = Duration::from_millis((base_ms * jitter_pct) / 100);
                        tracing::warn!(attempt = attempt + 1, ?delay, "retrying TTS request");
                        tokio::time::sleep(delay).await;
                    }
                }
            }
        }
        Err(TtsError::Retryable(format!(
            "TTS failed after {MAX_ATTEMPTS} attempts: {}",
            last_err.unwrap_or_default()
        )))
    }
}

/// 豆包 V3 HTTP 鉴权方式：
/// - 新版控制台（推荐）：只需 `DOUBAO_API_KEY`，走 `X-Api-Key`；
/// - 旧版控制台：`DOUBAO_APP_ID` + `DOUBAO_ACCESS_TOKEN`，走 `X-Api-App-Id` + `X-Api-Access-Key`。
#[derive(Clone, PartialEq, Eq)]
pub enum V3Auth {
    ApiKey(String),
    Legacy { app_id: String, access_token: String },
}

impl std::fmt::Debug for V3Auth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ApiKey(_) => f.debug_tuple("ApiKey").field(&"[REDACTED]").finish(),
            Self::Legacy { app_id, .. } => f
                .debug_struct("Legacy")
                .field("app_id", app_id)
                .field("access_token", &"[REDACTED]")
                .finish(),
        }
    }
}

/// 解析 V3 鉴权信息：`DOUBAO_API_KEY` 优先；否则要求 `DOUBAO_APP_ID` + `DOUBAO_ACCESS_TOKEN`。
pub fn select_v3_auth(
    api_key: Option<String>,
    app_id: Option<String>,
    access_token: Option<String>,
) -> Result<V3Auth, TtsError> {
    let clean = |v: Option<String>| {
        v.map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };
    if let Some(key) = clean(api_key) {
        return Ok(V3Auth::ApiKey(key));
    }
    match (clean(app_id), clean(access_token)) {
        (Some(app_id), Some(access_token)) => Ok(V3Auth::Legacy {
            app_id,
            access_token,
        }),
        _ => Err(TtsError::Fatal(
            "missing Doubao credentials: set DOUBAO_API_KEY (new console: 豆包语音控制台 → API Key 管理) \
             or DOUBAO_APP_ID + DOUBAO_ACCESS_TOKEN (legacy console: 应用管理 → APP ID / Access Token)"
                .to_string(),
        )),
    }
}

pub struct DoubaoV3HttpProvider {
    client: reqwest::Client,
    api_base: String,
    auth: V3Auth,
    resource_id_override: Option<String>,
}

fn optional_nonempty_env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn is_valid_voice_id(voice_type: &str) -> bool {
    !voice_type.is_empty()
        && voice_type
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn validate_api_base(raw: &str) -> Result<String, TtsError> {
    let trimmed = raw.trim().trim_end_matches('/');
    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|e| TtsError::Fatal(format!("invalid DOUBAO_API_BASE `{trimmed}`: {e}")))?;
    match parsed.scheme() {
        "https" => Ok(trimmed.to_string()),
        "http" => {
            let host = parsed.host_str().unwrap_or("");
            if matches!(host, "localhost" | "127.0.0.1" | "[::1]") {
                Ok(trimmed.to_string())
            } else {
                Err(TtsError::Fatal(format!(
                    "DOUBAO_API_BASE must use https:// (http:// only allowed for localhost, 127.0.0.1, [::1]), got `{trimmed}`"
                )))
            }
        }
        scheme => Err(TtsError::Fatal(format!(
            "DOUBAO_API_BASE unsupported scheme `{scheme}` (expected https://): `{trimmed}`"
        ))),
    }
}

fn sanitize_error_text(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() && c != '\n' { ' ' } else { c })
        .take(300)
        .collect()
}

async fn read_body_capped(mut resp: reqwest::Response, max_bytes: usize) -> Result<String, TtsError> {
    if let Some(len) = resp.content_length() {
        if len > max_bytes as u64 {
            return Err(TtsError::Retryable(format!(
                "HTTP response Content-Length {len} exceeds cap {max_bytes}"
            )));
        }
    }
    let mut buf = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| TtsError::Retryable(format!("failed reading response body: {e}")))?
    {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return Err(TtsError::Retryable(format!(
                "HTTP response body exceeds cap {max_bytes} bytes"
            )));
        }
        buf.extend_from_slice(&chunk);
    }
    String::from_utf8(buf)
        .map_err(|e| TtsError::Retryable(format!("response body is not valid UTF-8: {e}")))
}

impl DoubaoV3HttpProvider {
    pub fn from_env() -> Result<Self, TtsError> {
        let auth = select_v3_auth(
            std::env::var("DOUBAO_API_KEY").ok(),
            std::env::var("DOUBAO_APP_ID").ok(),
            std::env::var("DOUBAO_ACCESS_TOKEN").ok(),
        )?;
        let resource_id_override = optional_nonempty_env("DOUBAO_RESOURCE_ID");
        let api_base = validate_api_base(
            &optional_nonempty_env("DOUBAO_API_BASE")
                .unwrap_or_else(|| DEFAULT_DOUBAO_API_BASE.to_string()),
        )?;
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| TtsError::Fatal(format!("failed to build HTTP client: {e}")))?;

        Ok(Self {
            client,
            api_base,
            auth,
            resource_id_override,
        })
    }

    pub async fn synthesize_pcm(&self, params: &SynthParams) -> Result<Vec<i16>, TtsError> {
        let resource_id = self
            .resource_id_override
            .as_deref()
            .unwrap_or(&params.resource_id);
        if resource_id.contains("3.0") {
            return Err(TtsError::Fatal(format!(
                "DoubaoV3 HTTP provider does not support Seed-TTS 3.0 resource `{resource_id}`; use --provider doubao-3"
            )));
        }
        validate_doubao_voice_resource(resource_id, &params.voice_type)?;

        let url = format!("{}/api/v3/tts/unidirectional", self.api_base);
        let body = V3RequestBody {
            user: V3User {
                uid: "tj_voicegen_builder",
            },
            req_params: V3ReqParams {
                text: &params.text,
                speaker: &params.voice_type,
                audio_params: V3AudioParams {
                    format: "pcm",
                    sample_rate: params.sample_rate,
                    speech_rate: speed_ratio_to_speech_rate(params.speed_ratio),
                    loudness_rate: params.loudness_rate,
                    emotion: params.emotion.as_deref().filter(|s| !s.is_empty()),
                    emotion_scale: params
                        .emotion
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .and(params.emotion_scale),
                },
            },
        };

        let mut request = self
            .client
            .post(&url)
            .header("X-Api-Resource-Id", resource_id)
            .header("X-Api-Request-Id", Uuid::new_v4().to_string());
        request = match &self.auth {
            V3Auth::ApiKey(key) => request.header("X-Api-Key", key),
            V3Auth::Legacy {
                app_id,
                access_token,
            } => request
                .header("X-Api-App-Id", app_id)
                .header("X-Api-Access-Key", access_token),
        };
        let resp = request
            .json(&body)
            .send()
            .await
            .map_err(|e| TtsError::Retryable(format!("HTTP send failed: {e}")))?;

        let status = resp.status();
        let text = read_body_capped(resp, MAX_HTTP_BODY_BYTES).await?;

        if status.is_client_error() && status.as_u16() != 429 {
            return Err(TtsError::Fatal(format!(
                "HTTP {status}: {}",
                sanitize_error_text(&text)
            )));
        }
        if !status.is_success() {
            return Err(TtsError::Retryable(format!(
                "HTTP {status}: {}",
                sanitize_error_text(&text)
            )));
        }

        // 响应体是 HTTP chunked 流式返回的一串 JSON 对象（通常按行分隔，但不保证）。
        // 用 serde_json 流式反序列化，兼容“换行分隔”和“直接拼接”两种形态。
        let mut pcm_bytes = Vec::new();
        let mut saw_final = false;
        let mut stream = serde_json::Deserializer::from_str(&text).into_iter::<V3ResponseChunk>();
        for chunk_res in &mut stream {
            let chunk = chunk_res
                .map_err(|e| TtsError::Retryable(format!("bad V3 JSON chunk: {e}")))?;
            match chunk.code {
                0 => {
                    if let Some(data_b64) = chunk.data {
                        let decoded = BASE64
                            .decode(data_b64)
                            .map_err(|e| TtsError::Retryable(format!("base64 decode failed: {e}")))?;
                        if pcm_bytes.len().saturating_add(decoded.len()) > MAX_PCM_BYTES {
                            return Err(TtsError::Retryable(format!(
                                "PCM payload exceeds cap {MAX_PCM_BYTES} bytes"
                            )));
                        }
                        pcm_bytes.extend_from_slice(&decoded);
                    }
                }
                20_000_000 => {
                    saw_final = true;
                    break;
                }
                55_000_000 => {
                    return Err(TtsError::Fatal(format!(
                        "55000000 resource mismatch (resource_id={resource_id}, voice={}): {}",
                        params.voice_type,
                        sanitize_error_text(&chunk.message)
                    )));
                }
                code if (40_000_000..50_000_000).contains(&code) => {
                    return Err(TtsError::Fatal(format!(
                        "Doubao V3 error {code}: {}",
                        sanitize_error_text(&chunk.message)
                    )));
                }
                code => {
                    return Err(TtsError::Retryable(format!(
                        "Doubao V3 transient code {code}: {}",
                        sanitize_error_text(&chunk.message)
                    )));
                }
            }
        }
        if !saw_final {
            return Err(TtsError::Retryable(
                "Doubao V3 stream ended without terminal code 20000000".to_string(),
            ));
        }

        decode_s16le_pcm(&pcm_bytes)
    }
}

#[derive(Serialize)]
struct V3RequestBody<'a> {
    user: V3User<'a>,
    req_params: V3ReqParams<'a>,
}

#[derive(Serialize)]
struct V3User<'a> {
    uid: &'a str,
}

#[derive(Serialize)]
struct V3ReqParams<'a> {
    text: &'a str,
    speaker: &'a str,
    audio_params: V3AudioParams<'a>,
}

#[derive(Serialize)]
struct V3AudioParams<'a> {
    format: &'a str,
    sample_rate: u32,
    speech_rate: i32,
    loudness_rate: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    emotion: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    emotion_scale: Option<u8>,
}

#[derive(Deserialize)]
struct V3ResponseChunk {
    code: i64,
    #[serde(default)]
    message: String,
    data: Option<String>,
}

/// 把 manifest 的 `emotion` / `emotion_scale`（2.0 语义）映射成 3.0 的 `voice_settings.instructions` 表达指令。
/// 3.0 接口没有 `emotion` 字段，情绪由自然语言指令（`instructions`）或文本内联标签控制。
pub fn emotion_to_instruction(emotion: Option<&str>, scale: Option<u8>) -> Option<String> {
    let e = emotion?.trim();
    if e.is_empty() {
        return None;
    }
    let strong = scale.unwrap_or(3) >= 4;
    let text = match e.to_ascii_lowercase().as_str() {
        "happy" => {
            if strong {
                "语气开心、俏皮、有活力，带一点调皮的笑意"
            } else {
                "语气轻快、开朗"
            }
        }
        "angry" => {
            if strong {
                "语气急促、严肃、有紧迫感，像紧急告警一样果断有力"
            } else {
                "语气认真、坚定，略带急促"
            }
        }
        "sad" => "语气低落、难过",
        "surprised" => "语气惊讶",
        "fear" | "scared" => "语气紧张、急促",
        "neutral" => "语气平静、自然",
        other => return Some(format!("语气：{other}")),
    };
    Some(text.to_string())
}

/// 豆包语音合成大模型 3.0（Seed-TTS 3.0）HTTP 单向流式接口（JSONL 事件流）。
///
/// `POST https://voice.cn-beijing.volces.com/api/v3/text-to-speech/{voice_id}/streaming`
/// 仅支持 3.0 音色（`*_v3_uranus_bigtts`）；鉴权只用 `X-Api-Key`（`DOUBAO_API_KEY`）。
pub struct Doubao3HttpProvider {
    client: reqwest::Client,
    api_base: String,
    api_key: String,
}

impl Doubao3HttpProvider {
    pub fn from_env() -> Result<Self, TtsError> {
        let api_key = optional_nonempty_env("DOUBAO_API_KEY").ok_or_else(|| {
            TtsError::Fatal(
                "missing env var DOUBAO_API_KEY (豆包语音新版控制台 → API Key 管理)".to_string(),
            )
        })?;
        let api_base = validate_api_base(
            &optional_nonempty_env("DOUBAO_API_BASE")
                .unwrap_or_else(|| DEFAULT_DOUBAO3_API_BASE.to_string()),
        )?;
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(|e| TtsError::Fatal(format!("failed to build HTTP client: {e}")))?;
        Ok(Self {
            client,
            api_base,
            api_key,
        })
    }

    pub async fn synthesize_pcm(&self, params: &SynthParams) -> Result<Vec<i16>, TtsError> {
        if !is_valid_voice_id(&params.voice_type) {
            return Err(TtsError::Fatal(format!(
                "invalid Doubao 3.0 voice_type `{}` (expected only [A-Za-z0-9_-])",
                params.voice_type
            )));
        }
        if !params.voice_type.ends_with("_v3_uranus_bigtts") {
            return Err(TtsError::Fatal(format!(
                "Doubao 3.0 only supports *_v3_uranus_bigtts voices, got `{}`",
                params.voice_type
            )));
        }
        let url = format!(
            "{}/api/v3/text-to-speech/{}/streaming",
            self.api_base, params.voice_type
        );
        let mut voice_settings = serde_json::json!({
            "speed": params.speed_ratio.clamp(0.5, 2.0),
            "volume": 1.0,
            "pitch": 0,
        });
        if let Some(instruction) =
            emotion_to_instruction(params.emotion.as_deref(), params.emotion_scale)
        {
            voice_settings["instructions"] = serde_json::json!([instruction]);
        }
        let body = serde_json::json!({
            "text": params.text,
            "model_id": DOUBAO3_MODEL_ID,
            "language_code": "zh",
            "output_format": { "format": "pcm", "sample_rate": params.sample_rate },
            "voice_settings": voice_settings,
            "enable_subtitle": false,
            "text_normalization": true,
        });

        let resp = self
            .client
            .post(&url)
            .header("X-Api-Key", &self.api_key)
            .header("X-Request-Id", Uuid::new_v4().to_string())
            .json(&body)
            .send()
            .await
            .map_err(|e| TtsError::Retryable(format!("HTTP send failed: {e}")))?;

        let status = resp.status();
        let text = read_body_capped(resp, MAX_HTTP_BODY_BYTES).await?;

        if !status.is_success() {
            let detail = describe_doubao3_error(&text);
            if status.as_u16() == 429 || status.is_server_error() {
                return Err(TtsError::Retryable(format!("HTTP {status}: {detail}")));
            }
            return Err(TtsError::Fatal(format!("HTTP {status}: {detail}")));
        }

        let mut pcm_bytes = Vec::new();
        let mut saw_final = false;
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let event: serde_json::Value = serde_json::from_str(trimmed)
                .map_err(|e| TtsError::Retryable(format!("bad Doubao 3.0 JSONL event: {e}")))?;
            match event.get("event").and_then(|v| v.as_str()).unwrap_or("") {
                "audio" => {
                    if let Some(b64) = event.get("audio").and_then(|v| v.as_str()) {
                        let decoded = BASE64.decode(b64).map_err(|e| {
                            TtsError::Retryable(format!("base64 decode failed: {e}"))
                        })?;
                        if pcm_bytes.len().saturating_add(decoded.len()) > MAX_PCM_BYTES {
                            return Err(TtsError::Retryable(format!(
                                "PCM payload exceeds cap {MAX_PCM_BYTES} bytes"
                            )));
                        }
                        pcm_bytes.extend_from_slice(&decoded);
                    }
                }
                "final" => {
                    saw_final = true;
                    break;
                }
                "error" => {
                    return Err(TtsError::Fatal(format!(
                        "Doubao 3.0 error: {}",
                        describe_doubao3_error(trimmed)
                    )));
                }
                _ => {}
            }
        }
        if !saw_final {
            return Err(TtsError::Retryable(
                "Doubao 3.0 stream ended without final event".to_string(),
            ));
        }
        decode_s16le_pcm(&pcm_bytes)
    }
}

fn describe_doubao3_error(text: &str) -> String {
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(trimmed) {
            if let Some(err) = v.get("error") {
                let typ = err.get("type").and_then(|x| x.as_str()).unwrap_or("");
                let code = err.get("code").and_then(|x| x.as_str()).unwrap_or("");
                let msg = err.get("message").and_then(|x| x.as_str()).unwrap_or("");
                return sanitize_error_text(&format!("{typ}/{code}: {msg}"));
            }
        }
    }
    sanitize_error_text(text)
}

pub struct DoubaoV1HttpProvider {
    client: reqwest::Client,
    api_base: String,
    app_id: String,
    access_token: String,
}

impl DoubaoV1HttpProvider {
    pub fn from_env() -> Result<Self, TtsError> {
        let app_id = optional_nonempty_env("DOUBAO_APP_ID")
            .ok_or_else(|| TtsError::Fatal("missing or empty env var DOUBAO_APP_ID".to_string()))?;
        let access_token = optional_nonempty_env("DOUBAO_ACCESS_TOKEN").ok_or_else(|| {
            TtsError::Fatal("missing or empty env var DOUBAO_ACCESS_TOKEN".to_string())
        })?;
        let api_base = validate_api_base(
            &optional_nonempty_env("DOUBAO_API_BASE")
                .unwrap_or_else(|| DEFAULT_DOUBAO_API_BASE.to_string()),
        )?;
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| TtsError::Fatal(format!("failed to build HTTP client: {e}")))?;

        Ok(Self {
            client,
            api_base,
            app_id,
            access_token,
        })
    }

    pub async fn synthesize_pcm(&self, params: &SynthParams) -> Result<Vec<i16>, TtsError> {
        let url = format!("{}/api/v1/tts", self.api_base);
        let req_id = Uuid::new_v4().to_string();
        let body = serde_json::json!({
            "app": {
                "appid": self.app_id,
                "token": self.access_token,
                "cluster": params.cluster,
            },
            "user": { "uid": "tj_voicegen_builder" },
            "audio": {
                "voice_type": params.voice_type,
                "encoding": "pcm",
                "rate": params.sample_rate,
                "speed_ratio": params.speed_ratio,
                "emotion": params.emotion.as_deref().unwrap_or(""),
            },
            "request": {
                "reqid": req_id,
                "text": params.text,
                "text_type": "plain",
                "operation": "query",
            }
        });

        let resp = self
            .client
            .post(&url)
            .header("Authorization", format!("Bearer;{}", self.access_token))
            .json(&body)
            .send()
            .await
            .map_err(|e| TtsError::Retryable(format!("HTTP send failed: {e}")))?;

        let status = resp.status();
        let text = read_body_capped(resp, MAX_HTTP_BODY_BYTES).await?;

        if status.is_client_error() && status.as_u16() != 429 {
            return Err(TtsError::Fatal(format!(
                "HTTP {status}: {}",
                sanitize_error_text(&text)
            )));
        }
        if !status.is_success() {
            return Err(TtsError::Retryable(format!(
                "HTTP {status}: {}",
                sanitize_error_text(&text)
            )));
        }

        let parsed: V1Response = serde_json::from_str(&text)
            .map_err(|e| TtsError::Retryable(format!("bad V1 JSON response: {e}")))?;
        if parsed.code != 3000 {
            return Err(TtsError::Fatal(format!(
                "Doubao V1 error {}: {}",
                parsed.code,
                sanitize_error_text(&parsed.message)
            )));
        }
        let b64 = parsed
            .data
            .ok_or_else(|| TtsError::Retryable("Doubao V1 response missing data".to_string()))?;
        let pcm_bytes = BASE64
            .decode(b64)
            .map_err(|e| TtsError::Retryable(format!("base64 decode failed: {e}")))?;
        if pcm_bytes.len() > MAX_PCM_BYTES {
            return Err(TtsError::Retryable(format!(
                "PCM payload exceeds cap {MAX_PCM_BYTES} bytes"
            )));
        }
        decode_s16le_pcm(&pcm_bytes)
    }
}

#[derive(Deserialize)]
struct V1Response {
    code: i64,
    #[serde(default)]
    message: String,
    data: Option<String>,
}

fn decode_s16le_pcm(pcm_bytes: &[u8]) -> Result<Vec<i16>, TtsError> {
    if pcm_bytes.len() < 4800 {
        return Err(TtsError::Retryable(format!(
            "PCM payload unexpectedly short ({} bytes)",
            pcm_bytes.len()
        )));
    }
    if pcm_bytes.len() % 2 != 0 {
        return Err(TtsError::Retryable(
            "PCM payload has odd byte count".to_string(),
        ));
    }
    Ok(pcm_bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes(*b))
        .collect())
}

/// Deterministic zero-credential placeholder tone synthesizer for offline dev/CI runs.
pub struct StubToneProvider;

impl StubToneProvider {
    pub fn synthesize_pcm(&self, params: &SynthParams) -> Vec<i16> {
        let mut hasher = Sha256::new();
        hasher.update(params.pack_id.as_bytes());
        hasher.update(b":");
        hasher.update(params.clip_id.as_bytes());
        hasher.update(b":");
        hasher.update([params.variant_index as u8]);
        let digest = hasher.finalize();

        let base_freq = if params.pack_id == "meme_copilot" {
            390.0 + (digest[0] as f32 / 255.0) * 260.0
        } else {
            280.0 + (digest[0] as f32 / 255.0) * 180.0
        };
        let second_freq = base_freq * if digest[1] % 2 == 0 { 1.25 } else { 1.5 };

        let char_count = tj_audio::effective_char_count(&params.text);
        let duration_ms = (320 + char_count * 24).clamp(320, 1_100);
        let sr = params.sample_rate.max(8_000) as f32;
        let len = (sr * duration_ms as f32 / 1000.0).round() as usize;
        let split = len / 2;
        let fade = (sr * 0.012).round().max(1.0) as usize;

        let mut out = Vec::with_capacity(len);
        for i in 0..len {
            let t = i as f32 / sr;
            let f = if i < split { base_freq } else { second_freq };
            let wave = 0.40 * (2.0 * PI * f * t).sin() + 0.08 * (2.0 * PI * (f * 2.0) * t).sin();
            let mut env = 1.0f32;
            if i < fade {
                env *= 0.5 - 0.5 * (PI * i as f32 / fade as f32).cos();
            }
            let from_end = len.saturating_sub(1).saturating_sub(i);
            if from_end < fade {
                env *= 0.5 - 0.5 * (PI * from_end as f32 / fade as f32).cos();
            }
            out.push((wave * env * i16::MAX as f32).round() as i16);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doubao_voice_resource_preflight_catches_mismatch() {
        assert!(validate_doubao_voice_resource("seed-tts-2.0", "zh_female_vv_uranus_bigtts").is_ok());
        assert!(validate_doubao_voice_resource("seed-tts-1.0", "zh_female_shuangkuaisisi_mars_bigtts").is_ok());
        assert!(validate_doubao_voice_resource("seed-tts-2.0", "zh_female_shuangkuaisisi_mars_bigtts").is_err());
        assert!(validate_doubao_voice_resource("seed-tts-2.0", "zh_female_test_moon_bigtts").is_err());
        assert!(validate_doubao_voice_resource("seed-tts-1.0", "zh_female_vv_uranus_bigtts").is_err());

        // 3.0 音色只配 seed-tts-3.0，2.0/1.0 音色不能配 3.0 资源。
        assert!(validate_doubao_voice_resource(
            "seed-tts-3.0",
            "multi_female_zhixingnv_v3_uranus_bigtts"
        )
        .is_ok());
        assert!(validate_doubao_voice_resource(
            "seed-tts-3.0",
            "multi_female_qiaopinv_v3_uranus_bigtts"
        )
        .is_ok());
        assert!(validate_doubao_voice_resource("seed-tts-3.0", "zh_female_vv_uranus_bigtts").is_err());
        assert!(validate_doubao_voice_resource(
            "seed-tts-2.0",
            "multi_female_zhixingnv_v3_uranus_bigtts"
        )
        .is_err());
        assert!(validate_doubao_voice_resource(
            "seed-tts-1.0",
            "multi_female_zhixingnv_v3_uranus_bigtts"
        )
        .is_err());
    }

    #[test]
    fn emotion_maps_to_doubao3_instructions() {
        assert_eq!(emotion_to_instruction(None, None), None);
        assert_eq!(emotion_to_instruction(Some(""), Some(5)), None);
        assert!(emotion_to_instruction(Some("happy"), Some(4))
            .unwrap()
            .contains("俏皮"));
        assert!(emotion_to_instruction(Some("angry"), Some(5))
            .unwrap()
            .contains("告警"));
        assert_eq!(
            emotion_to_instruction(Some("custom-mood"), None).as_deref(),
            Some("语气：custom-mood")
        );
    }

    #[test]
    fn v3_auth_prefers_api_key_then_falls_back_to_legacy() {
        let key = select_v3_auth(
            Some(" key-123 ".to_string()),
            Some("app".to_string()),
            Some("tok".to_string()),
        )
        .unwrap();
        assert_eq!(key, V3Auth::ApiKey("key-123".to_string()));

        let legacy =
            select_v3_auth(None, Some("app".to_string()), Some("tok".to_string())).unwrap();
        assert_eq!(
            legacy,
            V3Auth::Legacy {
                app_id: "app".to_string(),
                access_token: "tok".to_string()
            }
        );

        // 空白的 API key 不算；只有一半旧版凭据也不行。
        assert!(select_v3_auth(Some("   ".to_string()), Some("app".to_string()), None).is_err());
        assert!(select_v3_auth(None, None, None).is_err());
    }

    #[test]
    fn speed_ratio_maps_correctly_to_v3_speech_rate() {
        assert_eq!(speed_ratio_to_speech_rate(1.0), 0);
        assert_eq!(speed_ratio_to_speech_rate(1.15), 15);
        assert_eq!(speed_ratio_to_speech_rate(0.5), -50);
        assert_eq!(speed_ratio_to_speech_rate(2.0), 100);
        assert_eq!(speed_ratio_to_speech_rate(3.0), 100);
    }

    #[test]
    fn stub_provider_is_deterministic_and_distinct() {
        let p = StubToneProvider;
        let base = SynthParams {
            pack_id: "pro_nav".to_string(),
            clip_id: "gpws_pull_up".to_string(),
            variant_index: 0,
            text: "高度过低，立即拉起！".to_string(),
            voice_type: "stub".to_string(),
            resource_id: "stub".to_string(),
            cluster: "".to_string(),
            speed_ratio: 1.12,
            loudness_rate: 0,
            emotion: None,
            emotion_scale: None,
            sample_rate: 24_000,
        };
        let a = p.synthesize_pcm(&base);
        let b = p.synthesize_pcm(&base);
        assert_eq!(a, b);
        assert!(a.len() >= 7_000);

        let mut other = base.clone();
        other.variant_index = 1;
        assert_ne!(a, p.synthesize_pcm(&other));
    }

    #[test]
    fn voice_id_validation_rejects_url_injection_chars() {
        assert!(is_valid_voice_id("multi_female_tianmeitaozi_v3_uranus_bigtts"));
        assert!(is_valid_voice_id("voice-123_v3"));
        assert!(!is_valid_voice_id(""));
        assert!(!is_valid_voice_id("foo/bar_v3_uranus_bigtts"));
        assert!(!is_valid_voice_id("foo?x=1_v3_uranus_bigtts"));
        assert!(!is_valid_voice_id("../secret"));
    }
}
