use serde::{Deserialize, Serialize};

pub const DEFAULT_PORT: u16 = 18420;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Track {
    pub id: i64,
    pub bvid: String,
    pub cid: i64,
    pub aid: i64,
    pub page_num: i64,
    pub page_count: i64,
    pub part_title: String,
    pub title: String,
    pub author_name: String,
    pub author_mid: i64,
    pub cover_url: String,
    pub tag_name: String,
    pub channel_tag: String,
    pub source: String,
    pub duration: i64,
    pub bili_view_at: i64,
    pub weight: f64,
    pub is_liked: bool,
    pub status: String,
    pub error_reason: String,
    pub play_count: i64,
    pub skip_count: i64,
    pub last_played_at: i64,
    pub created_at: i64,
    pub updated_at: i64,
    #[serde(default)]
    pub seed_title: String,
}

#[derive(Debug, Clone)]
pub struct NewTrack {
    pub bvid: String,
    pub cid: i64,
    pub aid: i64,
    pub page_num: i64,
    pub page_count: i64,
    pub part_title: String,
    pub title: String,
    pub author_name: String,
    pub author_mid: i64,
    pub cover_url: String,
    pub tag_name: String,
    pub channel_tag: String,
    pub source: String,
    pub duration: i64,
    pub bili_view_at: i64,
    pub seed_title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlockedAuthor {
    pub author_mid: i64,
    pub author_name: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChannelStats {
    pub personal: i64,
    pub discover: i64,
    pub liked: i64,
    pub live_cover: i64,
    pub acg_other: i64,
    pub long_mix: i64,
    pub total_active: i64,
    pub blocked: i64,
    pub unavailable: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiscoverRefreshResponse {
    pub added: usize,
    pub pool_size: i64,
    pub seeds: Vec<String>,
}

pub fn default_hq_audio_enabled() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub lan_enabled: bool,
    pub preferred_port: u16,
    #[serde(default)]
    pub pin_hash: Option<String>,
    #[serde(default)]
    pub custom_deny_keywords: Vec<String>,
    #[serde(default)]
    pub custom_allow_keywords: Vec<String>,
    /// Enables VIP-only Dolby -> Hi-Res -> AAC fallback chain when logged in with Bilibili VIP.
    #[serde(default = "default_hq_audio_enabled")]
    pub hq_audio_enabled: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            lan_enabled: false,
            preferred_port: DEFAULT_PORT,
            pin_hash: None,
            custom_deny_keywords: Vec::new(),
            custom_allow_keywords: Vec::new(),
            hq_audio_enabled: default_hq_audio_enabled(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SettingsResponse {
    pub lan_enabled: bool,
    pub preferred_port: u16,
    pub actual_port: u16,
    pub lan_urls: Vec<String>,
    pub has_pin: bool,
    pub custom_deny_keywords: Vec<String>,
    pub custom_allow_keywords: Vec<String>,
    pub hq_audio_enabled: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateSettingsRequest {
    pub lan_enabled: Option<bool>,
    pub preferred_port: Option<u16>,
    /// Set Some("") to clear PIN, Some("1234") to set a 4-6 digit PIN, None to keep unchanged.
    pub pin: Option<String>,
    pub custom_deny_keywords: Option<Vec<String>>,
    pub custom_allow_keywords: Option<Vec<String>>,
    pub hq_audio_enabled: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AuthStatusResponse {
    pub logged_in: bool,
    pub is_vip: bool,
    pub mid: Option<i64>,
    pub uname: Option<String>,
    pub face: Option<String>,
    pub cookie_expired: bool,
    pub pin_required: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct QrCodeResponse {
    pub url: String,
    pub qrcode_key: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct QrPollResponse {
    /// 0 = success, 86101 = not scanned, 86090 = scanned awaiting confirm, 86038 = expired
    pub code: i64,
    pub status: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SyncStatusResponse {
    pub syncing: bool,
    pub last_synced_at: i64,
    pub last_synced_view_at: i64,
    pub last_added_count: usize,
    pub last_error: Option<String>,
    pub stats: ChannelStats,
}

#[derive(Debug, Clone, Serialize)]
pub struct SyncTriggerResponse {
    pub scanned: usize,
    pub added: usize,
    pub skipped: usize,
    pub pages_fetched: usize,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FeedbackRequest {
    pub event: String,
    #[serde(default)]
    pub played_sec: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct FeedbackResponse {
    pub track: Track,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ImportVideoRequest {
    pub input: String,
    #[serde(default)]
    pub all_pages: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImportResultResponse {
    pub imported: usize,
    pub skipped: usize,
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FavFolder {
    pub id: i64,
    pub title: String,
    pub media_count: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ImportFavRequest {
    pub media_id: Option<i64>,
    pub input: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BlockAuthorRequest {
    #[serde(default)]
    pub author_name: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct BlockAuthorResponse {
    pub author_mid: i64,
    pub blocked_tracks: usize,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PinAuthRequest {
    pub pin: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PrefetchRequest {
    pub bvid: String,
    pub cid: i64,
    #[serde(default)]
    pub caps: Option<String>,
    #[serde(default)]
    pub max_tier: Option<String>,
    #[serde(default)]
    pub force_aac: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PrefetchResponse {
    pub ok: bool,
    pub quality: String,
    pub audio_id: i64,
    pub codecs: String,
    pub mime_type: String,
    pub bandwidth: i64,
}
