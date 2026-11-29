//! Shared error type for the service layer.

#[derive(Debug, thiserror::Error)]
pub enum ServiceError {
    #[error("I/O 错误：{0}")]
    Io(#[from] std::io::Error),
    #[error("JSON 错误：{0}")]
    Json(#[from] serde_json::Error),
    #[error("配置生成失败：{0}")]
    Config(#[from] crate::config::ConfigError),
    #[error("meow API 错误：{0}")]
    Api(#[from] meow_core::ApiError),
    #[error("找不到内核资源：{0}")]
    Bundle(String),
    #[error("订阅错误：{0}")]
    Subscription(String),
    #[error("安装失败：{0}")]
    Installer(String),
    #[error("配置校验失败：{0}")]
    Validation(String),
    #[error("授权失败：{0}")]
    Authorization(String),
    #[error("需要 root 权限")]
    NotRoot,
    #[error("当前平台不支持：{0}")]
    Unsupported(&'static str),
    #[error("{0}")]
    Other(String),
}
