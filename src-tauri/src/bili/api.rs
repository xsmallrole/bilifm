use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::time::Duration;

use regex::Regex;
use reqwest::header::{COOKIE, REFERER, SET_COOKIE, USER_AGENT};
use reqwest::Client;
use serde::Deserialize;
use url::Url;

use crate::bili::wbi::WbiSigner;
use crate::error::{AppError, AppResult};
use crate::models::FavFolder;

pub const DESKTOP_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

fn bvid_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"BV[0-9A-Za-z]{10}").expect("valid bvid regex"))
}

pub fn normalize_cover_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with("//") {
        format!("https:{trimmed}")
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        format!("https://{rest}")
    } else {
        trimmed.to_string()
    }
}

pub fn extract_bvid(input: &str) -> Option<String> {
    bvid_regex().find(input).map(|m| m.as_str().to_string())
}

pub fn extract_page_param(input: &str) -> Option<i64> {
    let parsed = Url::parse(input.trim()).ok()?;
    parsed
        .query_pairs()
        .find(|(k, _)| k == "p")
        .and_then(|(_, v)| v.parse::<i64>().ok())
        .filter(|p| *p >= 1)
}

pub fn extract_media_id(input: &str) -> Option<i64> {
    let trimmed = input.trim();
    if let Ok(id) = trimmed.parse::<i64>() {
        if id > 0 {
            return Some(id);
        }
    }
    if let Ok(parsed) = Url::parse(trimmed) {
        if let Some(fid) = parsed
            .query_pairs()
            .find(|(k, _)| k == "fid" || k == "media_id")
            .and_then(|(_, v)| v.parse::<i64>().ok())
        {
            if fid > 0 {
                return Some(fid);
            }
        }
    }
    None
}

#[derive(Clone)]
pub struct BiliClient {
    http: Client,
}

impl BiliClient {
    pub fn new() -> Self {
        let http = Client::builder()
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(10))
            .build()
            .expect("build reqwest client");
        Self { http }
    }

    pub fn http(&self) -> &Client {
        &self.http
    }

    /// 1. Generate login QR code
    pub async fn generate_qrcode(&self) -> AppResult<(String, String)> {
        let resp: BiliEnvelope<QrGenerateData> = self
            .http
            .get("https://passport.bilibili.com/x/passport-login/web/qrcode/generate")
            .header(USER_AGENT, DESKTOP_UA)
            .send()
            .await?
            .json()
            .await?;

        if resp.code != 0 {
            return Err(AppError::BiliApi {
                code: resp.code,
                message: resp.message,
            });
        }
        let data = resp
            .data
            .ok_or_else(|| AppError::Internal("missing qrcode generate data".into()))?;
        Ok((data.url, data.qrcode_key))
    }

    /// 2. Poll QR code login status. Returns (code, message, extracted_cookies).
    pub async fn poll_qrcode(
        &self,
        qrcode_key: &str,
    ) -> AppResult<(i64, String, BTreeMap<String, String>)> {
        let res = self
            .http
            .get("https://passport.bilibili.com/x/passport-login/web/qrcode/poll")
            .query(&[("qrcode_key", qrcode_key)])
            .header(USER_AGENT, DESKTOP_UA)
            .send()
            .await?;

        let mut cookies = BTreeMap::new();
        for hv in res.headers().get_all(SET_COOKIE) {
            if let Ok(s) = hv.to_str() {
                if let Some(pair) = s.split(';').next() {
                    if let Some((k, v)) = pair.split_once('=') {
                        let key = k.trim();
                        let val = v.trim();
                        if !key.is_empty() && !val.is_empty() {
                            cookies.insert(key.to_string(), val.to_string());
                        }
                    }
                }
            }
        }

        let env: BiliEnvelope<QrPollData> = res.json().await?;
        if env.code != 0 {
            return Err(AppError::BiliApi {
                code: env.code,
                message: env.message,
            });
        }
        let data = env
            .data
            .ok_or_else(|| AppError::Internal("missing qrcode poll data".into()))?;

        // Fallback: Bilibili also embeds SESSDATA/bili_jct/DedeUserID in data.url query params
        if data.code == 0 && !data.url.is_empty() {
            if let Ok(parsed) = Url::parse(&data.url) {
                for (k, v) in parsed.query_pairs() {
                    if matches!(
                        k.as_ref(),
                        "SESSDATA" | "bili_jct" | "DedeUserID" | "DedeUserID__ckMd5" | "sid"
                    ) {
                        cookies.entry(k.into_owned()).or_insert_with(|| v.into_owned());
                    }
                }
            }
        }

        Ok((data.code, data.message, cookies))
    }

    /// 3. Fetch buvid3 / buvid4 anti-risk cookies
    pub async fn fetch_buvid(&self) -> AppResult<BTreeMap<String, String>> {
        let env: BiliEnvelope<SpiData> = self
            .http
            .get("https://api.bilibili.com/x/frontend/finger/spi")
            .header(USER_AGENT, DESKTOP_UA)
            .header(REFERER, "https://www.bilibili.com")
            .send()
            .await?
            .json()
            .await?;

        if env.code != 0 {
            return Err(AppError::BiliApi {
                code: env.code,
                message: env.message,
            });
        }
        let mut map = BTreeMap::new();
        if let Some(data) = env.data {
            if !data.b_3.is_empty() {
                map.insert("buvid3".to_string(), data.b_3);
            }
            if !data.b_4.is_empty() {
                map.insert("buvid4".to_string(), data.b_4);
            }
        }
        Ok(map)
    }

    /// 4. Fetch nav info (login status, uname/face/mid, WBI img/sub keys)
    pub async fn fetch_nav(&self, cookie_header: &str) -> AppResult<NavInfo> {
        let mut req = self
            .http
            .get("https://api.bilibili.com/x/web-interface/nav")
            .header(USER_AGENT, DESKTOP_UA)
            .header(REFERER, "https://www.bilibili.com");
        if !cookie_header.is_empty() {
            req = req.header(COOKIE, cookie_header);
        }

        let env: BiliEnvelope<NavData> = req.send().await?.json().await?;
        let data = env.data.unwrap_or_default();
        let is_login = env.code == 0 && data.is_login;
        let is_vip = is_login
            && (data.vip_status == 1 || data.vip.as_ref().map(|v| v.status == 1).unwrap_or(false));

        Ok(NavInfo {
            code: env.code,
            is_login,
            is_vip,
            mid: data.mid,
            uname: data.uname,
            face: data.face.map(|f| normalize_cover_url(&f)),
            img_url: data.wbi_img.as_ref().map(|w| w.img_url.clone()).unwrap_or_default(),
            sub_url: data.wbi_img.as_ref().map(|w| w.sub_url.clone()).unwrap_or_default(),
        })
    }

    /// 5. Fetch watch history cursor page
    pub async fn fetch_history_cursor(
        &self,
        cookie_header: &str,
        max: i64,
        view_at: i64,
    ) -> AppResult<HistoryCursorData> {
        let env: BiliEnvelope<HistoryCursorData> = self
            .http
            .get("https://api.bilibili.com/x/web-interface/history/cursor")
            .query(&[
                ("max", max.to_string()),
                ("view_at", view_at.to_string()),
                ("ps", "30".to_string()),
                ("type", "archive".to_string()),
            ])
            .header(USER_AGENT, DESKTOP_UA)
            .header(REFERER, "https://www.bilibili.com")
            .header(COOKIE, cookie_header)
            .send()
            .await?
            .json()
            .await?;

        if env.code != 0 {
            return Err(AppError::BiliApi {
                code: env.code,
                message: env.message,
            });
        }
        Ok(env.data.unwrap_or_default())
    }

    /// 6. Fetch video details (multi-P expand & manual single video import)
    pub async fn fetch_video_view(
        &self,
        cookie_header: &str,
        bvid: &str,
    ) -> AppResult<VideoViewData> {
        let mut req = self
            .http
            .get("https://api.bilibili.com/x/web-interface/view")
            .query(&[("bvid", bvid)])
            .header(USER_AGENT, DESKTOP_UA)
            .header(REFERER, format!("https://www.bilibili.com/video/{bvid}"));
        if !cookie_header.is_empty() {
            req = req.header(COOKIE, cookie_header);
        }

        let env: BiliEnvelope<VideoViewData> = req.send().await?.json().await?;
        if env.code != 0 {
            return Err(AppError::BiliApi {
                code: env.code,
                message: env.message,
            });
        }
        env.data
            .ok_or_else(|| AppError::NotFound(format!("video {bvid} not found")))
    }

    /// Resolves raw BV id, full Bilibili URL, or b23.tv short URL into (bvid, optional page number).
    pub async fn resolve_video_input(&self, input: &str) -> AppResult<(String, Option<i64>)> {
        if let Some(bvid) = extract_bvid(input) {
            return Ok((bvid, extract_page_param(input)));
        }

        // Look for an http(s) URL (such as b23.tv short link) and follow redirects
        let trimmed = input.trim();
        let url_str = trimmed
            .split_whitespace()
            .find(|s| s.starts_with("http://") || s.starts_with("https://"))
            .ok_or_else(|| {
                AppError::BadRequest("unable to find BV id or valid Bilibili URL".into())
            })?;

        let resp = self
            .http
            .get(url_str)
            .header(USER_AGENT, DESKTOP_UA)
            .send()
            .await?;
        let final_url = resp.url().as_str().to_string();
        let bvid = extract_bvid(&final_url).ok_or_else(|| {
            AppError::BadRequest(format!("resolved URL contains no BV id: {final_url}"))
        })?;
        Ok((bvid, extract_page_param(&final_url)))
    }

    /// 7a. Fetch user's created favorite folders
    pub async fn fetch_fav_folders(
        &self,
        cookie_header: &str,
        up_mid: i64,
    ) -> AppResult<Vec<FavFolder>> {
        let env: BiliEnvelope<FavFoldersData> = self
            .http
            .get("https://api.bilibili.com/x/v3/fav/folder/created/list-all")
            .query(&[("up_mid", up_mid.to_string())])
            .header(USER_AGENT, DESKTOP_UA)
            .header(REFERER, "https://www.bilibili.com")
            .header(COOKIE, cookie_header)
            .send()
            .await?
            .json()
            .await?;

        if env.code != 0 {
            return Err(AppError::BiliApi {
                code: env.code,
                message: env.message,
            });
        }
        let folders = env
            .data
            .and_then(|d| d.list)
            .unwrap_or_default()
            .into_iter()
            .map(|f| FavFolder {
                id: f.id,
                title: f.title,
                media_count: f.media_count,
            })
            .collect();
        Ok(folders)
    }

    /// 7b. Fetch one page of a favorite folder's resources
    pub async fn fetch_fav_resources(
        &self,
        cookie_header: &str,
        media_id: i64,
        pn: usize,
    ) -> AppResult<FavResourceData> {
        let mut req = self
            .http
            .get("https://api.bilibili.com/x/v3/fav/resource/list")
            .query(&[
                ("media_id", media_id.to_string()),
                ("pn", pn.to_string()),
                ("ps", "20".to_string()),
                ("platform", "web".to_string()),
            ])
            .header(USER_AGENT, DESKTOP_UA)
            .header(REFERER, "https://www.bilibili.com");
        if !cookie_header.is_empty() {
            req = req.header(COOKIE, cookie_header);
        }

        let env: BiliEnvelope<FavResourceData> = req.send().await?.json().await?;
        if env.code != 0 {
            return Err(AppError::BiliApi {
                code: env.code,
                message: env.message,
            });
        }
        Ok(env.data.unwrap_or_default())
    }

    /// 6b. Fetch related video recommendations for a seed bvid
    pub async fn fetch_related_videos(
        &self,
        cookie_header: &str,
        bvid: &str,
    ) -> AppResult<Vec<RelatedVideoItem>> {
        let mut req = self
            .http
            .get("https://api.bilibili.com/x/web-interface/archive/related")
            .query(&[("bvid", bvid)])
            .header(USER_AGENT, DESKTOP_UA)
            .header(REFERER, format!("https://www.bilibili.com/video/{bvid}"));
        if !cookie_header.is_empty() {
            req = req.header(COOKIE, cookie_header);
        }

        let env: BiliEnvelope<Vec<RelatedVideoItem>> = req.send().await?.json().await?;
        if env.code != 0 {
            return Err(AppError::BiliApi {
                code: env.code,
                message: env.message,
            });
        }
        Ok(env.data.unwrap_or_default())
    }

    /// 8. Fetch DASH audio stream variants (Hi-Res FLAC, Dolby Atmos, and standard AAC)
    /// via WBI-signed playurl endpoint (`fnval=4048`).
    /// Classifies permanent unavailability (deleted / charging-only / no audio) as AppError::Gone.
    pub async fn fetch_audio_playurl(
        &self,
        wbi: &WbiSigner,
        cookie_header: &str,
        bvid: &str,
        cid: i64,
    ) -> AppResult<AudioStreamSet> {
        let params = [
            ("bvid", bvid.to_string()),
            ("cid", cid.to_string()),
            ("qn", "127".to_string()),
            ("fnval", "4048".to_string()),
            ("fnver", "0".to_string()),
            ("fourk", "1".to_string()),
        ];

        let query = wbi.sign_query(&params, self, cookie_header).await?;
        let url = format!("https://api.bilibili.com/x/player/wbi/playurl?{query}");

        let mut req = self
            .http
            .get(&url)
            .header(USER_AGENT, DESKTOP_UA)
            .header(REFERER, format!("https://www.bilibili.com/video/{bvid}"));
        if !cookie_header.is_empty() {
            req = req.header(COOKIE, cookie_header);
        }

        let env: BiliEnvelope<PlayUrlData> = req.send().await?.json().await?;
        if env.code != 0 {
            // Permanent unavailable / deleted / charging-only / copyright restricted codes
            if matches!(env.code, -404 | 62002 | 62004 | 87007 | 87008) {
                return Err(AppError::Gone(format!(
                    "Bilibili playurl unavailable ({}): {}",
                    env.code, env.message
                )));
            }
            return Err(AppError::BiliApi {
                code: env.code,
                message: env.message,
            });
        }

        let Some(dash) = env.data.and_then(|d| d.dash) else {
            return Err(AppError::Gone("no DASH streams available".into()));
        };

        let audios = dash.audio.unwrap_or_default();
        let aac_stream = select_best_aac_audio(&audios);
        let flac_streams = dash
            .flac
            .as_ref()
            .map(parse_dash_audio_from_value)
            .unwrap_or_default();
        let dolby_streams = dash
            .dolby
            .as_ref()
            .map(parse_dash_audio_from_value)
            .unwrap_or_default();

        let flac = flac_streams
            .iter()
            .max_by_key(|s| s.bandwidth)
            .and_then(|s| build_audio_variant(s, "hires"));
        let dolby = dolby_streams
            .iter()
            .max_by_key(|s| s.bandwidth)
            .and_then(|s| build_audio_variant(s, "dolby"));
        let aac = aac_stream
            .and_then(|s| build_audio_variant(s, "aac"))
            .or_else(|| flac.clone())
            .or_else(|| dolby.clone())
            .ok_or_else(|| AppError::Gone("no playable audio stream found".into()))?;

        Ok(AudioStreamSet { flac, dolby, aac })
    }
}

fn cdn_host_priority(raw_url: &str) -> u8 {
    let host = Url::parse(raw_url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
        .unwrap_or_default();

    if host.is_empty() {
        return 4;
    }
    // Deprioritize PCDN / MCDN / raw IP hosts which frequently stall or drop mid-stream
    if host.contains("mcdn")
        || host.contains("pcdn")
        || host.contains("szbdyd.com")
        || host.parse::<std::net::IpAddr>().is_ok()
    {
        return 3;
    }
    // Prefer official UPOS CDN mirrors (e.g. upos-sz-mirrorcos / mirrorali / mirrorhw)
    if host.starts_with("upos-") && host.ends_with(".bilivideo.com") {
        return 0;
    }
    if host.ends_with(".bilivideo.com") || host.ends_with(".bilivideo.cn") {
        return 1;
    }
    2
}

fn collect_sorted_urls(stream: &DashAudioStream) -> Vec<String> {
    let mut urls = Vec::new();
    let primary = stream.effective_base_url();
    if !primary.is_empty() {
        urls.push(primary.to_string());
    }
    for backup in stream.effective_backup_urls() {
        if !backup.is_empty() && !urls.contains(&backup) {
            urls.push(backup);
        }
    }
    urls.sort_by_key(|u| cdn_host_priority(u));
    urls
}

fn build_audio_variant(stream: &DashAudioStream, quality: &'static str) -> Option<AudioStreamVariant> {
    let urls = collect_sorted_urls(stream);
    if urls.is_empty() {
        return None;
    }
    let mime_type = if !stream.mime_type.is_empty() {
        stream.mime_type.clone()
    } else if !stream.mime_type_snake.is_empty() {
        stream.mime_type_snake.clone()
    } else {
        "audio/mp4".to_string()
    };

    Some(AudioStreamVariant {
        quality,
        audio_id: stream.id,
        codecs: stream.codecs.clone(),
        mime_type,
        bandwidth: stream.bandwidth,
        urls,
    })
}

fn parse_dash_audio_from_value(val: &serde_json::Value) -> Vec<DashAudioStream> {
    let Some(audio_val) = val.get("audio") else {
        return Vec::new();
    };
    if audio_val.is_array() {
        serde_json::from_value::<Vec<DashAudioStream>>(audio_val.clone()).unwrap_or_default()
    } else if audio_val.is_object() {
        serde_json::from_value::<DashAudioStream>(audio_val.clone())
            .map(|s| vec![s])
            .unwrap_or_default()
    } else {
        Vec::new()
    }
}

fn select_best_aac_audio(audios: &[DashAudioStream]) -> Option<&DashAudioStream> {
    let preferred_ids = [30280_i64, 30232, 30216];
    let aac_tracks: Vec<&DashAudioStream> = audios
        .iter()
        .filter(|a| a.codecs.to_lowercase().starts_with("mp4a"))
        .collect();

    for pid in preferred_ids {
        if let Some(found) = aac_tracks.iter().find(|a| a.id == pid) {
            return Some(*found);
        }
    }

    if let Some(best_aac) = aac_tracks.iter().max_by_key(|a| a.bandwidth) {
        return Some(*best_aac);
    }

    audios.iter().max_by_key(|a| a.bandwidth)
}

// ---- Deserialization Structs ----

#[derive(Debug, Deserialize)]
struct BiliEnvelope<T> {
    code: i64,
    #[serde(default)]
    message: String,
    data: Option<T>,
}

#[derive(Debug, Deserialize)]
struct QrGenerateData {
    url: String,
    qrcode_key: String,
}

#[derive(Debug, Deserialize)]
struct QrPollData {
    code: i64,
    #[serde(default)]
    message: String,
    #[serde(default)]
    url: String,
}

#[derive(Debug, Deserialize)]
struct SpiData {
    #[serde(default)]
    b_3: String,
    #[serde(default)]
    b_4: String,
}

#[derive(Debug, Default, Deserialize)]
struct NavVip {
    #[serde(default)]
    status: i64,
}

#[derive(Debug, Default, Deserialize)]
struct NavData {
    #[serde(default, rename = "isLogin")]
    is_login: bool,
    mid: Option<i64>,
    uname: Option<String>,
    face: Option<String>,
    #[serde(default, rename = "vipStatus")]
    vip_status: i64,
    vip: Option<NavVip>,
    wbi_img: Option<WbiImg>,
}

#[derive(Debug, Deserialize)]
struct WbiImg {
    #[serde(default)]
    img_url: String,
    #[serde(default)]
    sub_url: String,
}

#[derive(Debug, Clone)]
pub struct NavInfo {
    pub code: i64,
    pub is_login: bool,
    pub is_vip: bool,
    pub mid: Option<i64>,
    pub uname: Option<String>,
    pub face: Option<String>,
    pub img_url: String,
    pub sub_url: String,
}

#[derive(Debug, Default, Deserialize)]
pub struct HistoryCursorData {
    #[serde(default)]
    pub cursor: HistoryCursor,
    #[serde(default)]
    pub list: Vec<HistoryItem>,
}

#[derive(Debug, Default, Deserialize)]
pub struct HistoryCursor {
    #[serde(default)]
    pub max: i64,
    #[serde(default)]
    pub view_at: i64,
}

#[derive(Debug, Deserialize)]
pub struct HistoryItem {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub cover: String,
    #[serde(default)]
    pub covers: Option<Vec<String>>,
    #[serde(default)]
    pub author_name: String,
    #[serde(default)]
    pub author_mid: i64,
    #[serde(default)]
    pub tag_name: String,
    #[serde(default)]
    pub duration: i64,
    #[serde(default)]
    pub progress: i64,
    #[serde(default)]
    pub view_at: i64,
    #[serde(default)]
    pub videos: i64,
    pub history: HistoryMeta,
}

#[derive(Debug, Deserialize)]
pub struct HistoryMeta {
    #[serde(default)]
    pub oid: i64,
    #[serde(default)]
    pub bvid: String,
    #[serde(default)]
    pub page: i64,
    #[serde(default)]
    pub cid: i64,
    #[serde(default)]
    pub part: String,
    #[serde(default)]
    pub business: String,
}

#[derive(Debug, Deserialize)]
pub struct VideoViewData {
    pub bvid: String,
    #[serde(default)]
    pub aid: i64,
    #[serde(default)]
    pub videos: i64,
    #[serde(default)]
    pub tid: i64,
    #[serde(default)]
    pub tname: String,
    #[serde(default)]
    pub tname_v2: String,
    #[serde(default)]
    pub pic: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub duration: i64,
    #[serde(default)]
    pub cid: i64,
    pub owner: VideoOwner,
    #[serde(default)]
    pub pages: Vec<VideoPage>,
}

#[derive(Debug, Deserialize)]
pub struct VideoOwner {
    #[serde(default)]
    pub mid: i64,
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Deserialize)]
pub struct VideoPage {
    pub cid: i64,
    pub page: i64,
    #[serde(default)]
    pub part: String,
    #[serde(default)]
    pub duration: i64,
}

#[derive(Debug, Default, Deserialize)]
pub struct RelatedVideoRights {
    #[serde(default)]
    pub pay: i64,
    #[serde(default)]
    pub ugc_pay: i64,
    #[serde(default)]
    pub arc_pay: i64,
}

impl RelatedVideoRights {
    pub fn is_paid(&self) -> bool {
        self.pay != 0 || self.ugc_pay != 0 || self.arc_pay != 0
    }
}

#[derive(Debug, Deserialize)]
pub struct RelatedVideoItem {
    #[serde(default)]
    pub aid: i64,
    #[serde(default)]
    pub bvid: String,
    #[serde(default)]
    pub cid: i64,
    #[serde(default)]
    pub videos: i64,
    #[serde(default)]
    pub tid: i64,
    #[serde(default)]
    pub tname: String,
    #[serde(default)]
    pub tname_v2: Option<String>,
    #[serde(default)]
    pub pic: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub duration: i64,
    pub owner: VideoOwner,
    #[serde(default)]
    pub rights: Option<RelatedVideoRights>,
}

#[derive(Debug, Deserialize)]
struct FavFoldersData {
    list: Option<Vec<FavFolderItem>>,
}

#[derive(Debug, Deserialize)]
struct FavFolderItem {
    id: i64,
    title: String,
    #[serde(default)]
    media_count: i64,
}

#[derive(Debug, Default, Deserialize)]
pub struct FavResourceData {
    pub info: Option<FavResourceInfo>,
    pub medias: Option<Vec<FavMediaItem>>,
    #[serde(default)]
    pub has_more: bool,
}

#[derive(Debug, Deserialize)]
pub struct FavResourceInfo {
    #[serde(default)]
    pub title: String,
}

#[derive(Debug, Deserialize)]
pub struct FavMediaItem {
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub bvid: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub cover: String,
    #[serde(default)]
    pub duration: i64,
    #[serde(default)]
    pub page: i64,
    #[serde(default)]
    pub attr: i64,
    #[serde(default)]
    pub fav_time: i64,
    pub upper: Option<FavUpper>,
    pub ugc: Option<FavUgc>,
}

#[derive(Debug, Deserialize)]
pub struct FavUpper {
    #[serde(default)]
    pub mid: i64,
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Deserialize)]
pub struct FavUgc {
    #[serde(default)]
    pub first_cid: i64,
}

#[derive(Debug, Clone)]
pub struct AudioStreamVariant {
    pub quality: &'static str,
    pub audio_id: i64,
    pub codecs: String,
    pub mime_type: String,
    pub bandwidth: i64,
    /// Primary and backup URLs sorted with official UPOS CDN mirrors ahead of PCDN/MCDN
    pub urls: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct AudioStreamSet {
    pub flac: Option<AudioStreamVariant>,
    pub dolby: Option<AudioStreamVariant>,
    pub aac: AudioStreamVariant,
}

impl AudioStreamSet {
    /// Builds the ordered fallback chain for the current account, settings, client codec caps,
    /// and runtime downgrade ceiling (`max_tier`: `"dolby"` | `"hires"` | `"aac"`).
    ///
    /// Rules:
    /// - Without an active Bilibili VIP (`!is_vip`) or when `hq_enabled == false`, the high-res/Dolby
    ///   fallback chain is NOT activated and only standard AAC is returned.
    /// - With VIP + `hq_enabled == true`, strictly follows: **Dolby -> Hi-Res -> AAC**.
    pub fn fallback_chain(
        &self,
        hq_enabled: bool,
        is_vip: bool,
        allow_dolby: bool,
        allow_flac: bool,
        max_tier: &str,
    ) -> Vec<&AudioStreamVariant> {
        if !is_vip || !hq_enabled || max_tier == "aac" {
            return vec![&self.aac];
        }

        let mut chain = Vec::with_capacity(3);
        if max_tier == "dolby" && allow_dolby {
            if let Some(ref dolby) = self.dolby {
                chain.push(dolby);
            }
        }
        if matches!(max_tier, "dolby" | "hires") && allow_flac {
            if let Some(ref flac) = self.flac {
                chain.push(flac);
            }
        }
        chain.push(&self.aac);
        chain
    }

    pub fn select(
        &self,
        hq_enabled: bool,
        is_vip: bool,
        allow_dolby: bool,
        allow_flac: bool,
        max_tier: &str,
    ) -> &AudioStreamVariant {
        self.fallback_chain(hq_enabled, is_vip, allow_dolby, allow_flac, max_tier)
            .into_iter()
            .next()
            .unwrap_or(&self.aac)
    }
}

#[derive(Debug, Deserialize)]
struct PlayUrlData {
    dash: Option<DashData>,
}

#[derive(Debug, Deserialize)]
struct DashData {
    audio: Option<Vec<DashAudioStream>>,
    dolby: Option<serde_json::Value>,
    flac: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct DashAudioStream {
    #[serde(default)]
    id: i64,
    #[serde(default, rename = "baseUrl")]
    base_url: String,
    #[serde(default, rename = "base_url")]
    base_url_snake: String,
    #[serde(default, rename = "backupUrl")]
    backup_url: Option<Vec<String>>,
    #[serde(default, rename = "backup_url")]
    backup_url_snake: Option<Vec<String>>,
    #[serde(default)]
    bandwidth: i64,
    #[serde(default, rename = "mimeType")]
    mime_type: String,
    #[serde(default, rename = "mime_type")]
    mime_type_snake: String,
    #[serde(default)]
    codecs: String,
}

impl DashAudioStream {
    fn effective_base_url(&self) -> &str {
        if !self.base_url.is_empty() {
            &self.base_url
        } else {
            &self.base_url_snake
        }
    }

    fn effective_backup_urls(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(list) = &self.backup_url {
            out.extend(list.iter().cloned());
        }
        if let Some(list) = &self.backup_url_snake {
            out.extend(list.iter().cloned());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_variant(quality: &'static str, id: i64, codecs: &str) -> AudioStreamVariant {
        AudioStreamVariant {
            quality,
            audio_id: id,
            codecs: codecs.to_string(),
            mime_type: "audio/mp4".to_string(),
            bandwidth: 320_000,
            urls: vec!["https://upos-sz-mirrorcos.bilivideo.com/a.m4s".to_string()],
        }
    }

    #[test]
    fn sorts_official_upos_ahead_of_mcdn_pcdn() {
        let stream = DashAudioStream {
            id: 30280,
            base_url: "https://xy123x45x67x89xy.mcdn.bilivideo.cn:4483/test.m4s".to_string(),
            base_url_snake: String::new(),
            backup_url: Some(vec![
                "https://upos-sz-mirrorali.bilivideo.com/test.m4s".to_string(),
                "https://120.24.1.1:4483/test.m4s".to_string(),
            ]),
            backup_url_snake: None,
            bandwidth: 320_000,
            mime_type: "audio/mp4".to_string(),
            mime_type_snake: String::new(),
            codecs: "mp4a.40.2".to_string(),
        };
        let urls = collect_sorted_urls(&stream);
        assert_eq!(urls[0], "https://upos-sz-mirrorali.bilivideo.com/test.m4s");
        assert_eq!(urls.len(), 3);
    }

    #[test]
    fn selects_vip_dolby_hires_aac_fallback_chain() {
        let set = AudioStreamSet {
            flac: Some(mk_variant("hires", 30251, "fLaC")),
            dolby: Some(mk_variant("dolby", 30250, "ec-3")),
            aac: mk_variant("aac", 30280, "mp4a.40.2"),
        };

        // Non-VIP never activates Dolby/Hi-Res fallback
        assert_eq!(set.select(true, false, true, true, "dolby").quality, "aac");
        assert_eq!(
            set.fallback_chain(true, false, true, true, "dolby")
                .iter()
                .map(|v| v.quality)
                .collect::<Vec<_>>(),
            vec!["aac"]
        );

        // VIP with toggle disabled stays on AAC
        assert_eq!(set.select(false, true, true, true, "dolby").quality, "aac");

        // VIP with toggle enabled: Dolby -> Hi-Res -> AAC
        assert_eq!(
            set.fallback_chain(true, true, true, true, "dolby")
                .iter()
                .map(|v| v.quality)
                .collect::<Vec<_>>(),
            vec!["dolby", "hires", "aac"]
        );

        // Runtime downgrade after Dolby fails -> Hi-Res -> AAC
        assert_eq!(
            set.fallback_chain(true, true, true, true, "hires")
                .iter()
                .map(|v| v.quality)
                .collect::<Vec<_>>(),
            vec!["hires", "aac"]
        );

        // Client without Dolby support falls straight to Hi-Res -> AAC
        assert_eq!(set.select(true, true, false, true, "dolby").quality, "hires");
        // Client without Dolby or FLAC falls to AAC
        assert_eq!(set.select(true, true, false, false, "dolby").quality, "aac");
        // Explicit max_tier=aac
        assert_eq!(set.select(true, true, true, true, "aac").quality, "aac");
    }
}
