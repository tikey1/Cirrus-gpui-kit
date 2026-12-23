//! `cirrus-net` — NetEase Cloud Music client.
//!
//! Ported from the shared .NET assembly `Cirrus.Network`:
//!
//! | .NET | Rust |
//! | --- | --- |
//! | `EncryptionHandlers/WeapiHandler.cs` | [`crypto::weapi_encrypt`] |
//! | `EncryptionHandlers/EapiHandler.cs` | [`crypto::eapi_encrypt`] |
//! | `Api/**` (partial `MusicApi`) | [`api::Api`] |
//! | `Primitives/ApiConfig.cs`, `Constants.cs` | private consts in [`api`] |
//! | `Utilities/Rsa.cs` | `crypto::rsa_encrypt_raw` |
//! | lyric deserialization | [`lyrics`] |

pub mod api;
pub mod crypto;
pub mod error;
pub mod lyrics;
pub mod model;
pub mod session;

pub use api::{Api, AudioQuality, QrState, SearchResult};
pub use error::{Error, Result};
pub use model::{
    fmt_duration, resized, Album, Artist, LyricLine, Playlist, Track, TrackLyrics, User,
};
pub use session::Session;
