use thiserror::Error;

/// Errors surfaced by the meow client. The messages are user-facing (the app
/// shows them in the error banner), so they include the endpoint as context but
/// never contain credentials.
#[derive(Debug, Error)]
pub enum ApiError {
    #[error("无法连接 {url}：{message}")]
    Transport { url: String, message: String },

    #[error("meow API 返回 HTTP {status}（{url}）：{body}")]
    Status {
        url: String,
        status: u16,
        body: String,
    },

    #[error("无法解析 meow API 响应：{0}")]
    Decode(String),

    #[error("API 地址无效：{0}（需要以 http:// 或 https:// 开头）")]
    InvalidBaseUrl(String),
}
