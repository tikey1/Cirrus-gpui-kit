//! Error type shared by the network, playback and UI layers.

use std::fmt;

#[derive(Debug)]
pub enum Error {
    /// Transport level failure (DNS, TLS, connection reset, ...).
    Network(String),
    /// NetEase returned a non-success `code`.
    Api { code: i32, message: String },
    /// Response could not be deserialized.
    Json(String),
    /// Encryption/decryption failed (should never happen with the fixed keys).
    Crypto(String),
    /// Local filesystem problem (cache directory, audio file, ...).
    Io(String),
    /// The action needs an authenticated session.
    NotLoggedIn,
    /// Anything else.
    Other(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Network(m) => write!(f, "网络请求失败：{m}"),
            Error::Api { code, message } if message.is_empty() => {
                write!(f, "接口返回错误码 {code}")
            }
            Error::Api { code, message } => write!(f, "接口返回错误码 {code}：{message}"),
            Error::Json(m) => write!(f, "响应解析失败：{m}"),
            Error::Crypto(m) => write!(f, "请求加密失败：{m}"),
            Error::Io(m) => write!(f, "本地文件错误：{m}"),
            Error::NotLoggedIn => write!(f, "请先登录"),
            Error::Other(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(value: std::io::Error) -> Self {
        Error::Io(value.to_string())
    }
}

impl From<serde_json::Error> for Error {
    fn from(value: serde_json::Error) -> Self {
        Error::Json(value.to_string())
    }
}

impl From<ureq::Error> for Error {
    fn from(value: ureq::Error) -> Self {
        Error::Network(value.to_string())
    }
}
