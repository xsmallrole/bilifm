use std::time::{Duration, Instant};

use md5::{Digest, Md5};
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use tokio::sync::RwLock;

use crate::bili::api::BiliClient;
use crate::db::now_unix;
use crate::error::{AppError, AppResult};

const WBI_CACHE_TTL: Duration = Duration::from_secs(12 * 3600);

const MIXIN_KEY_ENC_TAB: [usize; 64] = [
    46, 47, 18, 2, 53, 8, 23, 32, 15, 50, 10, 31, 58, 3, 45, 35, 27, 43, 5, 49, 33, 9, 42, 19, 29,
    28, 14, 39, 12, 38, 41, 13, 37, 48, 7, 16, 24, 55, 40, 61, 26, 17, 0, 1, 60, 51, 30, 4, 22, 25,
    54, 21, 56, 59, 6, 63, 57, 62, 11, 36, 20, 34, 44, 52,
];

/// RFC3986 unreserved characters: ALPHA / DIGIT / '-' / '.' / '_' / '~'
const RFC3986_ENCODE_SET: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

struct CachedMixinKey {
    mixin_key: String,
    fetched_at: Instant,
}

pub struct WbiSigner {
    cache: RwLock<Option<CachedMixinKey>>,
}

impl WbiSigner {
    pub fn new() -> Self {
        Self {
            cache: RwLock::new(None),
        }
    }

    pub async fn invalidate(&self) {
        let mut guard = self.cache.write().await;
        *guard = None;
    }

    pub async fn get_mixin_key(
        &self,
        bili: &BiliClient,
        cookie_header: &str,
    ) -> AppResult<String> {
        {
            let guard = self.cache.read().await;
            if let Some(entry) = guard.as_ref() {
                if entry.fetched_at.elapsed() < WBI_CACHE_TTL {
                    return Ok(entry.mixin_key.clone());
                }
            }
        }

        let nav = bili.fetch_nav(cookie_header).await?;
        let img_key = extract_key_stem(&nav.img_url);
        let sub_key = extract_key_stem(&nav.sub_url);
        if img_key.is_empty() || sub_key.is_empty() {
            return Err(AppError::Internal(
                "failed to extract WBI img_key/sub_key from /nav".into(),
            ));
        }

        let mixin_key = derive_mixin_key(&img_key, &sub_key);
        let mut guard = self.cache.write().await;
        *guard = Some(CachedMixinKey {
            mixin_key: mixin_key.clone(),
            fetched_at: Instant::now(),
        });
        Ok(mixin_key)
    }

    /// Signs query parameters with WBI (`wts` + `w_rid`) and returns the encoded query string.
    pub async fn sign_query(
        &self,
        params: &[(&str, String)],
        bili: &BiliClient,
        cookie_header: &str,
    ) -> AppResult<String> {
        let mixin_key = self.get_mixin_key(bili, cookie_header).await?;
        let wts = now_unix();
        Ok(sign_query_with_key(params, &mixin_key, wts))
    }
}

pub fn extract_key_stem(url: &str) -> String {
    url.rsplit('/')
        .next()
        .unwrap_or("")
        .split('.')
        .next()
        .unwrap_or("")
        .to_string()
}

pub fn derive_mixin_key(img_key: &str, sub_key: &str) -> String {
    let orig: Vec<char> = format!("{img_key}{sub_key}").chars().collect();
    MIXIN_KEY_ENC_TAB
        .iter()
        .filter_map(|&idx| orig.get(idx).copied())
        .take(32)
        .collect()
}

fn filter_wbi_value(val: &str) -> String {
    val.chars()
        .filter(|c| !matches!(c, '!' | '\'' | '(' | ')' | '*'))
        .collect()
}

fn rfc3986_encode(input: &str) -> String {
    utf8_percent_encode(input, RFC3986_ENCODE_SET).to_string()
}

pub fn sign_query_with_key(params: &[(&str, String)], mixin_key: &str, wts: i64) -> String {
    let mut pairs: Vec<(String, String)> = params
        .iter()
        .map(|(k, v)| ((*k).to_string(), filter_wbi_value(v)))
        .collect();
    pairs.push(("wts".to_string(), wts.to_string()));
    pairs.sort_by(|a, b| a.0.cmp(&b.0));

    let query = pairs
        .iter()
        .map(|(k, v)| format!("{}={}", rfc3986_encode(k), rfc3986_encode(v)))
        .collect::<Vec<_>>()
        .join("&");

    let mut hasher = Md5::new();
    hasher.update(query.as_bytes());
    hasher.update(mixin_key.as_bytes());
    let w_rid = hex::encode(hasher.finalize());

    format!("{query}&w_rid={w_rid}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derives_expected_mixin_key() {
        // Official Bilibili API docs reference vector
        let img = "7cd084941338484aae1ad9425b84077c";
        let sub = "4932caff0ff746eab6f01bf08b70ac45";
        let mixin = derive_mixin_key(img, sub);
        assert_eq!(mixin, "ea1db124af3c7062474693fa704f4ff8");
    }

    #[test]
    fn extracts_key_stem_from_url() {
        assert_eq!(
            extract_key_stem(
                "https://i0.hdslb.com/bfs/wbi/7cd084941338484aae1ad9425b84077c.png"
            ),
            "7cd084941338484aae1ad9425b84077c"
        );
    }

    #[test]
    fn signs_query_with_rfc3986_and_filtering() {
        let mixin = "ea1db124af3c7062474693fa704f4ff8";
        let signed = sign_query_with_key(
            &[
                ("foo", "114".to_string()),
                ("bar", "514".to_string()),
                ("zab", "1919810".to_string()),
            ],
            mixin,
            1702204169,
        );
        assert_eq!(
            signed,
            "bar=514&foo=114&wts=1702204169&zab=1919810&w_rid=8f6f2b5b3d485fe1886cec6a0be8c5d4"
        );
    }

    #[test]
    fn strips_forbidden_chars_and_encodes_spaces_as_percent20() {
        let signed = sign_query_with_key(
            &[("q", "hello! (world)*'".to_string())],
            "testkey",
            1700000000,
        );
        assert!(signed.starts_with("q=hello%20world&wts=1700000000&w_rid="));
    }
}
