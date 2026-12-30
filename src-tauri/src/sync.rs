use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use rand::Rng;
use tokio::sync::Mutex as AsyncMutex;
use tracing::{info, warn};

use crate::bili::api::{extract_media_id, normalize_cover_url, BiliClient};
use crate::bili::filter::{
    classify_channel, evaluate_discover_item, evaluate_history_item, tid_to_tag_name,
    DiscoverCandidate, FilterDecision, HistoryCandidate,
};
use crate::db::{now_unix, Database};
use crate::error::{AppError, AppResult};
use crate::models::{
    DiscoverRefreshResponse, ImportFavRequest, ImportResultResponse, ImportVideoRequest, NewTrack,
    SyncStatusResponse, SyncTriggerResponse,
};

const MAX_HISTORY_PAGES: usize = 20;
const MAX_FAV_PAGES: usize = 20;
const DISCOVER_SEEDS_PER_REFRESH: usize = 3;
const DISCOVER_MAX_PER_SEED: usize = 8;
const DISCOVER_MAX_PER_REFRESH: usize = 20;
const RECENT_SEEDS_CAPACITY: usize = 24;

pub struct SyncManager {
    syncing: AtomicBool,
    discovering: AtomicBool,
    cookie_expired: AtomicBool,
    is_vip: AtomicBool,
    vip_checked: AtomicBool,
    last_added: AtomicUsize,
    last_error: RwLock<Option<String>>,
    discover_lock: AsyncMutex<()>,
    recent_seed_bvids: Mutex<VecDeque<String>>,
}

struct SyncingGuard<'a>(&'a AtomicBool);
impl Drop for SyncingGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl SyncManager {
    pub fn new() -> Self {
        Self {
            syncing: AtomicBool::new(false),
            discovering: AtomicBool::new(false),
            cookie_expired: AtomicBool::new(false),
            is_vip: AtomicBool::new(false),
            vip_checked: AtomicBool::new(false),
            last_added: AtomicUsize::new(0),
            last_error: RwLock::new(None),
            discover_lock: AsyncMutex::new(()),
            recent_seed_bvids: Mutex::new(VecDeque::new()),
        }
    }

    pub fn is_syncing(&self) -> bool {
        self.syncing.load(Ordering::SeqCst)
    }

    pub fn is_discovering(&self) -> bool {
        self.discovering.load(Ordering::SeqCst)
    }

    pub fn is_cookie_expired(&self) -> bool {
        self.cookie_expired.load(Ordering::SeqCst)
    }

    pub fn set_cookie_expired(&self, expired: bool) {
        self.cookie_expired.store(expired, Ordering::SeqCst);
    }

    pub fn is_vip(&self) -> bool {
        self.is_vip.load(Ordering::SeqCst)
    }

    pub fn set_vip(&self, vip: bool) {
        self.is_vip.store(vip, Ordering::SeqCst);
        self.vip_checked.store(true, Ordering::SeqCst);
    }

    pub fn reset_vip(&self) {
        self.is_vip.store(false, Ordering::SeqCst);
        self.vip_checked.store(false, Ordering::SeqCst);
    }

    /// Returns cached Bilibili VIP status, querying `/x/web-interface/nav` once if not yet checked.
    pub async fn ensure_vip_status(&self, db: &Database, bili: &BiliClient) -> bool {
        if !db.has_auth_cookies().unwrap_or(false) {
            self.set_vip(false);
            return false;
        }
        if self.vip_checked.load(Ordering::SeqCst) {
            return self.is_vip();
        }
        let Ok(cookie_header) = db.format_cookie_header() else {
            return false;
        };
        match bili.fetch_nav(&cookie_header).await {
            Ok(nav) => {
                let vip = nav.is_login && nav.is_vip;
                self.set_vip(vip);
                vip
            }
            Err(e) => {
                warn!("failed to probe VIP status via nav (non-fatal): {e}");
                false
            }
        }
    }

    pub fn set_last_error(&self, err: Option<String>) {
        if let Ok(mut guard) = self.last_error.write() {
            *guard = err;
        }
    }

    pub fn status(&self, db: &Database) -> AppResult<SyncStatusResponse> {
        let stats = db.get_channel_stats()?;
        let last_synced_at = db.get_last_synced_at()?;
        let last_synced_view_at = db.get_last_synced_view_at()?;
        let last_error = self.last_error.read().ok().and_then(|g| g.clone());

        Ok(SyncStatusResponse {
            syncing: self.is_syncing(),
            last_synced_at,
            last_synced_view_at,
            last_added_count: self.last_added.load(Ordering::SeqCst),
            last_error,
            stats,
        })
    }

    /// Ensures buvid3 and buvid4 exist in the local cookie store to mitigate -352 / -412 risk control.
    pub async fn ensure_buvid(&self, db: &Database, bili: &BiliClient) {
        let cookies = match db.get_cookies() {
            Ok(c) => c,
            Err(_) => return,
        };
        if cookies.contains_key("buvid3") && cookies.contains_key("buvid4") {
            return;
        }
        match bili.fetch_buvid().await {
            Ok(buvids) if !buvids.is_empty() => {
                if let Err(e) = db.merge_cookies(&buvids) {
                    warn!("failed to persist buvid cookies: {e}");
                } else {
                    info!("fetched and cached buvid3/buvid4 cookies");
                }
            }
            Ok(_) => {}
            Err(e) => {
                warn!("failed to fetch buvid3/buvid4 (non-fatal): {e}");
            }
        }
    }

    /// Runs incremental (or initial up to 20 pages) Bilibili watch history sync.
    pub async fn sync_history(
        &self,
        db: &Database,
        bili: &BiliClient,
    ) -> AppResult<SyncTriggerResponse> {
        if !db.has_auth_cookies()? {
            return Err(AppError::Unauthorized("not logged in to Bilibili".into()));
        }

        if self
            .syncing
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err(AppError::BadRequest("sync already in progress".into()));
        }
        let _guard = SyncingGuard(&self.syncing);

        self.ensure_buvid(db, bili).await;
        let cookie_header = db.format_cookie_header()?;
        let settings = db.get_settings()?;
        let last_cursor = db.get_last_synced_view_at()?;

        let mut max_oid: i64 = 0;
        let mut cursor_view_at: i64 = 0;
        let mut newest_view_at: i64 = last_cursor;

        let mut scanned = 0usize;
        let mut added = 0usize;
        let mut skipped = 0usize;
        let mut pages_fetched = 0usize;

        for page_idx in 0..MAX_HISTORY_PAGES {
            let page = match bili
                .fetch_history_cursor(&cookie_header, max_oid, cursor_view_at)
                .await
            {
                Ok(p) => p,
                Err(AppError::BiliApi { code: -101, message }) => {
                    self.set_cookie_expired(true);
                    self.set_last_error(Some("Cookie expired (-101), please scan QR code again".into()));
                    return Err(AppError::BiliApi { code: -101, message });
                }
                Err(e) => {
                    self.set_last_error(Some(e.to_string()));
                    return Err(e);
                }
            };

            pages_fetched += 1;
            if page.list.is_empty() {
                break;
            }

            let mut reached_cursor = false;

            for item in &page.list {
                if item.view_at > newest_view_at {
                    newest_view_at = item.view_at;
                }

                if last_cursor > 0 && item.view_at <= last_cursor {
                    reached_cursor = true;
                    // Always scan the full newest page (up to 30 items) as an overlap
                    // safety window so tracks whose watch progress just crossed 20s/50%
                    // or synced from mobile with slight delay are never missed.
                    if page_idx > 0 {
                        break;
                    }
                }

                // Only process archive (video) records
                if !item.history.business.is_empty() && item.history.business != "archive" {
                    continue;
                }

                scanned += 1;

                if db.is_author_blocked(item.author_mid)? {
                    skipped += 1;
                    continue;
                }

                let candidate = HistoryCandidate {
                    bvid: &item.history.bvid,
                    cid: item.history.cid,
                    title: &item.title,
                    tag_name: &item.tag_name,
                    duration: item.duration,
                    progress: item.progress,
                };

                match evaluate_history_item(
                    &candidate,
                    &settings.custom_deny_keywords,
                    &settings.custom_allow_keywords,
                ) {
                    FilterDecision::Accept { channel_tag } => {
                        let raw_cover = if !item.cover.is_empty() {
                            item.cover.as_str()
                        } else {
                            item.covers
                                .as_ref()
                                .and_then(|v| v.first())
                                .map(|s| s.as_str())
                                .unwrap_or("")
                        };

                        let new_track = NewTrack {
                            bvid: item.history.bvid.clone(),
                            cid: item.history.cid,
                            aid: item.history.oid,
                            page_num: item.history.page.max(1),
                            page_count: item.videos.max(1),
                            part_title: item.history.part.clone(),
                            title: item.title.clone(),
                            author_name: item.author_name.clone(),
                            author_mid: item.author_mid,
                            cover_url: normalize_cover_url(raw_cover),
                            tag_name: item.tag_name.clone(),
                            channel_tag: channel_tag.to_string(),
                            source: "history".to_string(),
                            duration: item.duration,
                            bili_view_at: item.view_at,
                            seed_title: String::new(),
                        };

                        if db.upsert_track(&new_track, false)? {
                            added += 1;
                        }
                    }
                    FilterDecision::Reject(_) => {
                        skipped += 1;
                    }
                }
            }

            if reached_cursor || page.cursor.view_at <= 0 {
                break;
            }

            max_oid = page.cursor.max;
            cursor_view_at = page.cursor.view_at;

            if page_idx + 1 < MAX_HISTORY_PAGES {
                let delay_ms = rand::thread_rng().gen_range(500..=900);
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            }
        }

        self.set_cookie_expired(false);
        self.set_last_error(None);
        self.last_added.store(added, Ordering::SeqCst);
        db.set_last_synced_at(now_unix())?;
        if newest_view_at > last_cursor {
            db.set_last_synced_view_at(newest_view_at)?;
        }

        info!(
            pages = pages_fetched,
            scanned,
            added,
            skipped,
            "watch history sync finished"
        );

        Ok(SyncTriggerResponse {
            scanned,
            added,
            skipped,
            pages_fetched,
        })
    }

    /// Manual import of a single video (or all pages of a multi-P video).
    /// Bypasses watch-history filters.
    pub async fn import_video(
        &self,
        db: &Database,
        bili: &BiliClient,
        req: &ImportVideoRequest,
    ) -> AppResult<ImportResultResponse> {
        self.ensure_buvid(db, bili).await;
        let (bvid, requested_p) = bili.resolve_video_input(&req.input).await?;
        let cookie_header = db.format_cookie_header()?;
        let view = bili.fetch_video_view(&cookie_header, &bvid).await?;

        let now = now_unix();
        let cover_url = normalize_cover_url(&view.pic);
        let total_pages = (view.pages.len() as i64).max(view.videos).max(1);

        let target_pages: Vec<(i64, i64, String, i64)> = if view.pages.is_empty() {
            vec![(view.cid, 1, String::new(), view.duration)]
        } else if req.all_pages || view.pages.len() == 1 {
            view.pages
                .iter()
                .map(|p| (p.cid, p.page, p.part.clone(), p.duration))
                .collect()
        } else {
            let target_p = requested_p.unwrap_or(1);
            let chosen = view
                .pages
                .iter()
                .find(|p| p.page == target_p)
                .unwrap_or(&view.pages[0]);
            vec![(chosen.cid, chosen.page, chosen.part.clone(), chosen.duration)]
        };

        let resolved_tag = if !view.tname.is_empty() {
            view.tname.clone()
        } else if !view.tname_v2.is_empty() {
            view.tname_v2.clone()
        } else {
            tid_to_tag_name(view.tid).to_string()
        };

        let mut imported = 0usize;
        let mut skipped = 0usize;

        for (cid, page_num, part_title, dur) in target_pages {
            if cid <= 0 {
                skipped += 1;
                continue;
            }
            let duration = if dur > 0 { dur } else { view.duration };
            let channel_tag = classify_channel(duration, &resolved_tag);
            let new_track = NewTrack {
                bvid: view.bvid.clone(),
                cid,
                aid: view.aid,
                page_num,
                page_count: total_pages,
                part_title,
                title: view.title.clone(),
                author_name: view.owner.name.clone(),
                author_mid: view.owner.mid,
                cover_url: cover_url.clone(),
                tag_name: resolved_tag.clone(),
                channel_tag: channel_tag.to_string(),
                source: "manual".to_string(),
                duration,
                bili_view_at: now,
                seed_title: String::new(),
            };
            if db.upsert_track(&new_track, true)? {
                imported += 1;
            } else {
                skipped += 1;
            }
        }

        Ok(ImportResultResponse {
            imported,
            skipped,
            title: view.title,
        })
    }

    /// Expands all pages of a multi-P track already in the database.
    pub async fn expand_track_pages(
        &self,
        db: &Database,
        bili: &BiliClient,
        track_id: i64,
    ) -> AppResult<ImportResultResponse> {
        let track = db
            .get_track_by_id(track_id)?
            .ok_or_else(|| AppError::NotFound(format!("track {track_id} not found")))?;

        self.ensure_buvid(db, bili).await;
        let cookie_header = db.format_cookie_header()?;
        let view = bili.fetch_video_view(&cookie_header, &track.bvid).await?;

        let now = now_unix();
        let cover_url = normalize_cover_url(&view.pic);
        let total_pages = (view.pages.len() as i64).max(view.videos).max(1);

        let resolved_tag = if !view.tname.is_empty() {
            view.tname.clone()
        } else if !view.tname_v2.is_empty() {
            view.tname_v2.clone()
        } else {
            tid_to_tag_name(view.tid).to_string()
        };

        let mut imported = 0usize;
        let mut skipped = 0usize;

        for p in &view.pages {
            if p.cid <= 0 {
                skipped += 1;
                continue;
            }
            let duration = if p.duration > 0 { p.duration } else { track.duration };
            let channel_tag = classify_channel(duration, &resolved_tag);
            let new_track = NewTrack {
                bvid: view.bvid.clone(),
                cid: p.cid,
                aid: view.aid,
                page_num: p.page,
                page_count: total_pages,
                part_title: p.part.clone(),
                title: view.title.clone(),
                author_name: view.owner.name.clone(),
                author_mid: view.owner.mid,
                cover_url: cover_url.clone(),
                tag_name: resolved_tag.clone(),
                channel_tag: channel_tag.to_string(),
                source: track.source.clone(),
                duration,
                bili_view_at: track.bili_view_at.max(now),
                seed_title: track.seed_title.clone(),
            };
            if db.upsert_track(&new_track, false)? {
                imported += 1;
            } else {
                skipped += 1;
            }
        }

        Ok(ImportResultResponse {
            imported,
            skipped,
            title: view.title,
        })
    }

    /// Imports videos from a Bilibili favorite folder (up to 20 pages / 400 items).
    /// Bypasses watch-history filters, skips invalid/deleted items and blocked authors.
    pub async fn import_fav(
        &self,
        db: &Database,
        bili: &BiliClient,
        req: &ImportFavRequest,
    ) -> AppResult<ImportResultResponse> {
        let media_id = req
            .media_id
            .filter(|id| *id > 0)
            .or_else(|| req.input.as_deref().and_then(extract_media_id))
            .ok_or_else(|| {
                AppError::BadRequest("provide valid media_id or favorite folder URL".into())
            })?;

        self.ensure_buvid(db, bili).await;
        let cookie_header = db.format_cookie_header()?;
        let now = now_unix();

        let mut folder_title = format!("收藏夹 {media_id}");
        let mut imported = 0usize;
        let mut skipped = 0usize;

        for pn in 1..=MAX_FAV_PAGES {
            let data = bili.fetch_fav_resources(&cookie_header, media_id, pn).await?;
            if pn == 1 {
                if let Some(info) = &data.info {
                    if !info.title.is_empty() {
                        folder_title = info.title.clone();
                    }
                }
            }

            let medias = data.medias.unwrap_or_default();
            if medias.is_empty() {
                break;
            }

            for item in medias {
                // attr != 0 indicates deleted or invalid video in Bilibili fav list
                if item.attr != 0 || item.bvid.is_empty() {
                    skipped += 1;
                    continue;
                }
                let cid = item.ugc.as_ref().map(|u| u.first_cid).unwrap_or(0);
                if cid <= 0 {
                    skipped += 1;
                    continue;
                }

                let (author_mid, author_name) = match item.upper {
                    Some(u) => (u.mid, u.name),
                    None => (0, String::new()),
                };

                if author_mid > 0 && db.is_author_blocked(author_mid)? {
                    skipped += 1;
                    continue;
                }

                let channel_tag = classify_channel(item.duration, "");
                let new_track = NewTrack {
                    bvid: item.bvid,
                    cid,
                    aid: item.id,
                    page_num: 1,
                    page_count: item.page.max(1),
                    part_title: String::new(),
                    title: item.title,
                    author_name,
                    author_mid,
                    cover_url: normalize_cover_url(&item.cover),
                    tag_name: String::new(),
                    channel_tag: channel_tag.to_string(),
                    source: "fav".to_string(),
                    duration: item.duration,
                    bili_view_at: if item.fav_time > 0 { item.fav_time } else { now },
                    seed_title: String::new(),
                };

                if db.upsert_track(&new_track, false)? {
                    imported += 1;
                } else {
                    skipped += 1;
                }
            }

            if !data.has_more {
                break;
            }

            if pn < MAX_FAV_PAGES {
                let delay_ms = rand::thread_rng().gen_range(300..=500);
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            }
        }

        Ok(ImportResultResponse {
            imported,
            skipped,
            title: folder_title,
        })
    }

    /// Refreshes the Discover MHz pool by querying Bilibili's related-video recommendations
    /// seeded from the user's liked / high-weight non-recommend tracks.
    pub async fn refresh_discover(
        &self,
        db: &Database,
        bili: &BiliClient,
        only_if_below: Option<i64>,
    ) -> AppResult<DiscoverRefreshResponse> {
        let _lock = self.discover_lock.lock().await;
        if let Some(min_ready) = only_if_below {
            let current = db.count_discover_ready()?;
            if current >= min_ready {
                return Ok(DiscoverRefreshResponse {
                    added: 0,
                    pool_size: current,
                    seeds: Vec::new(),
                });
            }
        }

        self.discovering.store(true, Ordering::SeqCst);
        let _guard = SyncingGuard(&self.discovering);

        self.ensure_buvid(db, bili).await;
        let cookie_header = db.format_cookie_header()?;
        let settings = db.get_settings()?;

        let recent_snapshot: Vec<String> = self
            .recent_seed_bvids
            .lock()
            .map(|q| q.iter().cloned().collect())
            .unwrap_or_default();

        let seeds = db.pick_discover_seeds(DISCOVER_SEEDS_PER_REFRESH, &recent_snapshot)?;
        if seeds.is_empty() {
            let pool_size = db.count_discover_ready()?;
            return Ok(DiscoverRefreshResponse {
                added: 0,
                pool_size,
                seeds: Vec::new(),
            });
        }

        if let Ok(mut recent) = self.recent_seed_bvids.lock() {
            for s in &seeds {
                recent.push_back(s.bvid.clone());
                while recent.len() > RECENT_SEEDS_CAPACITY {
                    recent.pop_front();
                }
            }
        }

        let mut seen_bvids: HashSet<String> = seeds.iter().map(|s| s.bvid.clone()).collect();
        let mut added = 0usize;
        let mut used_seed_titles = Vec::new();
        let mut last_err: Option<AppError> = None;
        let mut succeeded_seeds = 0usize;

        for (idx, seed) in seeds.iter().enumerate() {
            if added >= DISCOVER_MAX_PER_REFRESH {
                break;
            }

            let related = match bili.fetch_related_videos(&cookie_header, &seed.bvid).await {
                Ok(list) => {
                    succeeded_seeds += 1;
                    list
                }
                Err(e) => {
                    warn!(bvid = %seed.bvid, "discover related fetch failed: {e}");
                    last_err = Some(e);
                    continue;
                }
            };

            let mut seed_added = 0usize;
            for item in related {
                if added >= DISCOVER_MAX_PER_REFRESH || seed_added >= DISCOVER_MAX_PER_SEED {
                    break;
                }
                if item.bvid.is_empty() || !seen_bvids.insert(item.bvid.clone()) {
                    continue;
                }
                if db.bvid_exists(&item.bvid)? {
                    continue;
                }
                if item.owner.mid > 0 && db.is_author_blocked(item.owner.mid)? {
                    continue;
                }

                let resolved_tag = if !item.tname.is_empty() {
                    item.tname.as_str()
                } else if let Some(t2) = item.tname_v2.as_deref().filter(|s| !s.is_empty()) {
                    t2
                } else {
                    tid_to_tag_name(item.tid)
                };

                let is_paid = item.rights.as_ref().map(|r| r.is_paid()).unwrap_or(false);
                let candidate = DiscoverCandidate {
                    bvid: &item.bvid,
                    cid: item.cid,
                    title: &item.title,
                    tag_name: resolved_tag,
                    duration: item.duration,
                    is_paid,
                };

                if let FilterDecision::Accept { channel_tag } = evaluate_discover_item(
                    &candidate,
                    &settings.custom_deny_keywords,
                    &settings.custom_allow_keywords,
                ) {
                    let new_track = NewTrack {
                        bvid: item.bvid,
                        cid: item.cid,
                        aid: item.aid,
                        page_num: 1,
                        page_count: item.videos.max(1),
                        part_title: String::new(),
                        title: item.title,
                        author_name: item.owner.name,
                        author_mid: item.owner.mid,
                        cover_url: normalize_cover_url(&item.pic),
                        tag_name: resolved_tag.to_string(),
                        channel_tag: channel_tag.to_string(),
                        source: "recommend".to_string(),
                        duration: item.duration,
                        bili_view_at: 0,
                        seed_title: seed.title.clone(),
                    };
                    if db.upsert_track(&new_track, false)? {
                        added += 1;
                        seed_added += 1;
                    }
                }
            }

            if seed_added > 0 {
                used_seed_titles.push(seed.title.clone());
            }

            if idx + 1 < seeds.len() && added < DISCOVER_MAX_PER_REFRESH {
                let delay_ms = rand::thread_rng().gen_range(250..=450);
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            }
        }

        if succeeded_seeds == 0 {
            if let Some(err) = last_err {
                return Err(err);
            }
        }

        let pool_size = db.count_discover_ready()?;
        info!(
            seeds = seeds.len(),
            added,
            pool_size,
            "discover recommendations refreshed"
        );

        Ok(DiscoverRefreshResponse {
            added,
            pool_size,
            seeds: used_seed_titles,
        })
    }
}

pub fn spawn_periodic_sync(db: Arc<Database>, bili: BiliClient, sync: Arc<SyncManager>) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(15 * 60));
        // Skip immediate first tick (startup/login handles initial sync)
        interval.tick().await;
        loop {
            interval.tick().await;
            if let Ok(true) = db.has_auth_cookies() {
                if !sync.is_syncing() {
                    if let Err(e) = sync.sync_history(&db, &bili).await {
                        warn!("periodic watch history sync failed: {e}");
                    }
                }
            }
        }
    });
}
