use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use rand::Rng;
use rusqlite::{params, Connection, OptionalExtension, Row};
use sha2::{Digest, Sha256};

use crate::error::{AppError, AppResult};
use crate::models::{AppSettings, BlockedAuthor, ChannelStats, NewTrack, Track};

const KV_COOKIES: &str = "bili_cookies";
const KV_SETTINGS: &str = "app_settings";
const KV_LAST_SYNCED_VIEW_AT: &str = "last_synced_view_at";
const KV_LAST_SYNCED_AT: &str = "last_synced_at";
const PIN_SALT: &str = "bilifm-pin-v1:";

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

pub fn hash_pin(pin: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(PIN_SALT.as_bytes());
    hasher.update(pin.as_bytes());
    hex::encode(hasher.finalize())
}

pub struct Database {
    conn: Mutex<Connection>,
}

impl Database {
    pub fn open(path: &Path) -> AppResult<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| AppError::Internal(format!("create db dir failed: {e}")))?;
            }
        }

        let conn = Connection::open(path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }

        let db = Self {
            conn: Mutex::new(conn),
        };
        db.init_schema()?;
        Ok(db)
    }

    pub fn open_in_memory() -> AppResult<Self> {
        let conn = Connection::open_in_memory()?;
        let db = Self {
            conn: Mutex::new(conn),
        };
        db.init_schema()?;
        Ok(db)
    }

    fn lock_conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().expect("sqlite mutex poisoned")
    }

    fn init_schema(&self) -> AppResult<()> {
        let conn = self.lock_conn();
        conn.execute_batch(
            r#"
            PRAGMA journal_mode = WAL;
            PRAGMA foreign_keys = ON;
            PRAGMA busy_timeout = 5000;

            CREATE TABLE IF NOT EXISTS tracks (
                id              INTEGER PRIMARY KEY AUTOINCREMENT,
                bvid            TEXT NOT NULL,
                cid             INTEGER NOT NULL,
                aid             INTEGER NOT NULL DEFAULT 0,
                page_num        INTEGER NOT NULL DEFAULT 1,
                page_count      INTEGER NOT NULL DEFAULT 1,
                part_title      TEXT NOT NULL DEFAULT '',
                title           TEXT NOT NULL,
                author_name     TEXT NOT NULL,
                author_mid      INTEGER NOT NULL,
                cover_url       TEXT NOT NULL,
                tag_name        TEXT NOT NULL DEFAULT '',
                channel_tag     TEXT NOT NULL DEFAULT 'acg_other',
                source          TEXT NOT NULL DEFAULT 'history',
                duration        INTEGER NOT NULL DEFAULT 0,
                bili_view_at    INTEGER NOT NULL DEFAULT 0,
                weight          REAL NOT NULL DEFAULT 100.0,
                is_liked        INTEGER NOT NULL DEFAULT 0,
                status          TEXT NOT NULL DEFAULT 'active',
                error_reason    TEXT NOT NULL DEFAULT '',
                play_count      INTEGER NOT NULL DEFAULT 0,
                skip_count      INTEGER NOT NULL DEFAULT 0,
                last_played_at  INTEGER NOT NULL DEFAULT 0,
                created_at      INTEGER NOT NULL,
                updated_at      INTEGER NOT NULL,
                seed_title      TEXT NOT NULL DEFAULT '',
                UNIQUE(bvid, cid)
            );

            CREATE INDEX IF NOT EXISTS idx_tracks_channel_status ON tracks(status, channel_tag);
            CREATE INDEX IF NOT EXISTS idx_tracks_liked ON tracks(status, is_liked);
            CREATE INDEX IF NOT EXISTS idx_tracks_author ON tracks(author_mid);
            CREATE INDEX IF NOT EXISTS idx_tracks_source_status ON tracks(source, status);

            CREATE TABLE IF NOT EXISTS blocked_authors (
                author_mid      INTEGER PRIMARY KEY,
                author_name     TEXT NOT NULL,
                created_at      INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS play_logs (
                id              INTEGER PRIMARY KEY AUTOINCREMENT,
                track_id        INTEGER NOT NULL,
                played_sec      INTEGER NOT NULL DEFAULT 0,
                event_type      TEXT NOT NULL,
                created_at      INTEGER NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_play_logs_created ON play_logs(created_at DESC);

            CREATE TABLE IF NOT EXISTS kv_store (
                key             TEXT PRIMARY KEY,
                value           TEXT NOT NULL,
                updated_at      INTEGER NOT NULL
            );
            "#,
        )?;

        // Idempotent migration for existing databases lacking `seed_title`
        let has_seed_title: bool = {
            let mut stmt = conn.prepare("PRAGMA table_info(tracks)")?;
            let cols = stmt.query_map([], |r| r.get::<_, String>(1))?;
            let found = cols.filter_map(|r| r.ok()).any(|name| name == "seed_title");
            found
        };
        if !has_seed_title {
            conn.execute(
                "ALTER TABLE tracks ADD COLUMN seed_title TEXT NOT NULL DEFAULT ''",
                [],
            )?;
        }

        Ok(())
    }

    fn map_track(row: &Row<'_>) -> rusqlite::Result<Track> {
        Ok(Track {
            id: row.get(0)?,
            bvid: row.get(1)?,
            cid: row.get(2)?,
            aid: row.get(3)?,
            page_num: row.get(4)?,
            page_count: row.get(5)?,
            part_title: row.get(6)?,
            title: row.get(7)?,
            author_name: row.get(8)?,
            author_mid: row.get(9)?,
            cover_url: row.get(10)?,
            tag_name: row.get(11)?,
            channel_tag: row.get(12)?,
            source: row.get(13)?,
            duration: row.get(14)?,
            bili_view_at: row.get(15)?,
            weight: row.get(16)?,
            is_liked: row.get::<_, i64>(17)? != 0,
            status: row.get(18)?,
            error_reason: row.get(19)?,
            play_count: row.get(20)?,
            skip_count: row.get(21)?,
            last_played_at: row.get(22)?,
            created_at: row.get(23)?,
            updated_at: row.get(24)?,
            seed_title: row.get(25)?,
        })
    }

    // ---- KV Store ----

    pub fn kv_get(&self, key: &str) -> AppResult<Option<String>> {
        let conn = self.lock_conn();
        let val = conn
            .query_row("SELECT value FROM kv_store WHERE key = ?1", params![key], |r| {
                r.get(0)
            })
            .optional()?;
        Ok(val)
    }

    pub fn kv_set(&self, key: &str, value: &str) -> AppResult<()> {
        let conn = self.lock_conn();
        let now = now_unix();
        conn.execute(
            "INSERT INTO kv_store(key, value, updated_at) VALUES(?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![key, value, now],
        )?;
        Ok(())
    }

    pub fn kv_delete(&self, key: &str) -> AppResult<()> {
        let conn = self.lock_conn();
        conn.execute("DELETE FROM kv_store WHERE key = ?1", params![key])?;
        Ok(())
    }

    // ---- Cookies ----

    pub fn get_cookies(&self) -> AppResult<BTreeMap<String, String>> {
        match self.kv_get(KV_COOKIES)? {
            Some(raw) => Ok(serde_json::from_str(&raw).unwrap_or_default()),
            None => Ok(BTreeMap::new()),
        }
    }

    pub fn merge_cookies(&self, updates: &BTreeMap<String, String>) -> AppResult<BTreeMap<String, String>> {
        let mut cookies = self.get_cookies()?;
        for (k, v) in updates {
            if !k.is_empty() && !v.is_empty() {
                cookies.insert(k.clone(), v.clone());
            }
        }
        let raw = serde_json::to_string(&cookies)
            .map_err(|e| AppError::Internal(format!("serialize cookies failed: {e}")))?;
        self.kv_set(KV_COOKIES, &raw)?;
        Ok(cookies)
    }

    /// Removes Bilibili login session cookies while keeping buvid3/buvid4.
    pub fn clear_auth_cookies(&self) -> AppResult<()> {
        let mut cookies = self.get_cookies()?;
        for k in ["SESSDATA", "bili_jct", "DedeUserID", "DedeUserID__ckMd5", "sid"] {
            cookies.remove(k);
        }
        let raw = serde_json::to_string(&cookies)
            .map_err(|e| AppError::Internal(format!("serialize cookies failed: {e}")))?;
        self.kv_set(KV_COOKIES, &raw)?;
        Ok(())
    }

    pub fn has_auth_cookies(&self) -> AppResult<bool> {
        let cookies = self.get_cookies()?;
        Ok(cookies.contains_key("SESSDATA"))
    }

    pub fn format_cookie_header(&self) -> AppResult<String> {
        let cookies = self.get_cookies()?;
        let joined = cookies
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ");
        Ok(joined)
    }

    // ---- Settings & Sync Cursors ----

    pub fn get_settings(&self) -> AppResult<AppSettings> {
        match self.kv_get(KV_SETTINGS)? {
            Some(raw) => Ok(serde_json::from_str(&raw).unwrap_or_default()),
            None => Ok(AppSettings::default()),
        }
    }

    pub fn save_settings(&self, settings: &AppSettings) -> AppResult<()> {
        let raw = serde_json::to_string(settings)
            .map_err(|e| AppError::Internal(format!("serialize settings failed: {e}")))?;
        self.kv_set(KV_SETTINGS, &raw)
    }

    pub fn get_last_synced_view_at(&self) -> AppResult<i64> {
        Ok(self
            .kv_get(KV_LAST_SYNCED_VIEW_AT)?
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(0))
    }

    pub fn set_last_synced_view_at(&self, ts: i64) -> AppResult<()> {
        self.kv_set(KV_LAST_SYNCED_VIEW_AT, &ts.to_string())
    }

    pub fn get_last_synced_at(&self) -> AppResult<i64> {
        Ok(self
            .kv_get(KV_LAST_SYNCED_AT)?
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(0))
    }

    pub fn set_last_synced_at(&self, ts: i64) -> AppResult<()> {
        self.kv_set(KV_LAST_SYNCED_AT, &ts.to_string())
    }

    // ---- Blocked Authors ----

    pub fn is_author_blocked(&self, author_mid: i64) -> AppResult<bool> {
        let conn = self.lock_conn();
        let exists: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM blocked_authors WHERE author_mid = ?1",
                params![author_mid],
                |r| r.get(0),
            )
            .optional()?;
        Ok(exists.is_some())
    }

    pub fn list_blocked_authors(&self) -> AppResult<Vec<BlockedAuthor>> {
        let conn = self.lock_conn();
        let mut stmt = conn.prepare(
            "SELECT author_mid, author_name, created_at FROM blocked_authors ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(BlockedAuthor {
                author_mid: r.get(0)?,
                author_name: r.get(1)?,
                created_at: r.get(2)?,
            })
        })?;
        let mut res = Vec::new();
        for item in rows {
            res.push(item?);
        }
        Ok(res)
    }

    pub fn block_author(&self, author_mid: i64, author_name: &str) -> AppResult<usize> {
        let conn = self.lock_conn();
        let now = now_unix();
        let resolved_name = if author_name.trim().is_empty() {
            conn.query_row(
                "SELECT author_name FROM tracks WHERE author_mid = ?1 LIMIT 1",
                params![author_mid],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .unwrap_or_else(|| format!("UID {author_mid}"))
        } else {
            author_name.trim().to_string()
        };

        conn.execute(
            "INSERT INTO blocked_authors(author_mid, author_name, created_at) VALUES(?1, ?2, ?3)
             ON CONFLICT(author_mid) DO UPDATE SET author_name = excluded.author_name",
            params![author_mid, resolved_name, now],
        )?;

        let affected = conn.execute(
            "UPDATE tracks SET status = 'blocked', updated_at = ?1
             WHERE author_mid = ?2 AND is_liked = 0 AND status = 'active'",
            params![now, author_mid],
        )?;
        Ok(affected)
    }

    pub fn unblock_author(&self, author_mid: i64, restore_tracks: bool) -> AppResult<usize> {
        let conn = self.lock_conn();
        let now = now_unix();
        conn.execute(
            "DELETE FROM blocked_authors WHERE author_mid = ?1",
            params![author_mid],
        )?;
        if restore_tracks {
            let affected = conn.execute(
                "UPDATE tracks SET status = 'active', updated_at = ?1
                 WHERE author_mid = ?2 AND status = 'blocked'",
                params![now, author_mid],
            )?;
            Ok(affected)
        } else {
            Ok(0)
        }
    }

    // ---- Tracks ----

    /// Upserts a track. Returns `true` if a new track was inserted (or reactivated/upgraded).
    /// When `restore_if_blocked` is false, existing `blocked` or `unavailable` tracks are left untouched.
    pub fn upsert_track(&self, t: &NewTrack, restore_if_blocked: bool) -> AppResult<bool> {
        let conn = self.lock_conn();
        let now = now_unix();

        let existing: Option<(i64, String, String)> = conn
            .query_row(
                "SELECT id, status, source FROM tracks WHERE bvid = ?1 AND cid = ?2",
                params![t.bvid, t.cid],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;

        match existing {
            Some((id, status, existing_source)) => {
                if status != "active" && !restore_if_blocked {
                    return Ok(false);
                }
                let reactivated = status != "active" && restore_if_blocked;
                let upgraded_from_recommend =
                    existing_source == "recommend" && t.source != "recommend";
                conn.execute(
                    "UPDATE tracks
                     SET aid = CASE WHEN ?1 > 0 THEN ?1 ELSE aid END,
                         page_num = ?2,
                         page_count = MAX(page_count, ?3),
                         part_title = CASE WHEN ?4 != '' THEN ?4 ELSE part_title END,
                         title = ?5,
                         author_name = ?6,
                         cover_url = CASE WHEN ?7 != '' THEN ?7 ELSE cover_url END,
                         tag_name = CASE WHEN ?8 != '' THEN ?8 ELSE tag_name END,
                         channel_tag = ?9,
                         duration = CASE WHEN ?10 > 0 THEN ?10 ELSE duration END,
                         bili_view_at = MAX(bili_view_at, ?11),
                         source = CASE WHEN source = 'recommend' AND ?12 != 'recommend' THEN ?12 ELSE source END,
                         skip_count = CASE WHEN source = 'recommend' AND ?12 != 'recommend' THEN 0 ELSE skip_count END,
                         status = 'active',
                         error_reason = '',
                         updated_at = ?13
                     WHERE id = ?14",
                    params![
                        t.aid,
                        t.page_num.max(1),
                        t.page_count.max(1),
                        t.part_title,
                        t.title,
                        t.author_name,
                        t.cover_url,
                        t.tag_name,
                        t.channel_tag,
                        t.duration,
                        t.bili_view_at,
                        t.source,
                        now,
                        id
                    ],
                )?;
                Ok(reactivated || upgraded_from_recommend)
            }
            None => {
                conn.execute(
                    "INSERT INTO tracks (
                        bvid, cid, aid, page_num, page_count, part_title,
                        title, author_name, author_mid, cover_url, tag_name,
                        channel_tag, source, duration, bili_view_at,
                        weight, is_liked, status, error_reason,
                        play_count, skip_count, last_played_at, created_at, updated_at, seed_title
                    ) VALUES (
                        ?1, ?2, ?3, ?4, ?5, ?6,
                        ?7, ?8, ?9, ?10, ?11,
                        ?12, ?13, ?14, ?15,
                        100.0, 0, 'active', '',
                        0, 0, 0, ?16, ?16, ?17
                    )",
                    params![
                        t.bvid,
                        t.cid,
                        t.aid,
                        t.page_num.max(1),
                        t.page_count.max(1),
                        t.part_title,
                        t.title,
                        t.author_name,
                        t.author_mid,
                        t.cover_url,
                        t.tag_name,
                        t.channel_tag,
                        t.source,
                        t.duration,
                        t.bili_view_at,
                        now,
                        t.seed_title
                    ],
                )?;
                Ok(true)
            }
        }
    }

    pub fn bvid_exists(&self, bvid: &str) -> AppResult<bool> {
        let conn = self.lock_conn();
        let exists: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM tracks WHERE bvid = ?1 LIMIT 1",
                params![bvid],
                |r| r.get(0),
            )
            .optional()?;
        Ok(exists.is_some())
    }

    pub fn count_discover_ready(&self) -> AppResult<i64> {
        let conn = self.lock_conn();
        let count = conn.query_row(
            "SELECT COUNT(*) FROM tracks WHERE status = 'active' AND source = 'recommend' AND skip_count = 0",
            [],
            |r| r.get(0),
        )?;
        Ok(count)
    }

    /// Selects up to `limit` diverse trusted tracks (never un-promoted recommendations)
    /// as seeds for Discover MHz. Liked and high-weight tracks are strongly preferred.
    pub fn pick_discover_seeds(&self, limit: usize, recent_bvids: &[String]) -> AppResult<Vec<Track>> {
        if limit == 0 {
            return Ok(Vec::new());
        }

        let conn = self.lock_conn();
        let query_tracks = |where_clause: &str| -> rusqlite::Result<Vec<Track>> {
            let sql = format!(
                "SELECT id, bvid, cid, aid, page_num, page_count, part_title,
                        title, author_name, author_mid, cover_url, tag_name,
                        channel_tag, source, duration, bili_view_at,
                        weight, is_liked, status, error_reason,
                        play_count, skip_count, last_played_at, created_at, updated_at, seed_title
                 FROM tracks WHERE {where_clause}"
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map([], Self::map_track)?;
            let mut list = Vec::new();
            for item in rows {
                list.push(item?);
            }
            Ok(list)
        };

        let mut all = query_tracks("status = 'active' AND source != 'recommend' AND duration < 900")?;
        if all.is_empty() {
            all = query_tracks("status = 'active' AND source != 'recommend'")?;
        }
        if all.is_empty() {
            return Ok(Vec::new());
        }

        // Deduplicate multi-P pages by bvid, keeping the highest-scored representative
        let mut by_bvid: BTreeMap<String, Track> = BTreeMap::new();
        for t in all {
            match by_bvid.get(&t.bvid) {
                Some(existing)
                    if (existing.is_liked as i32, existing.weight as i64)
                        >= (t.is_liked as i32, t.weight as i64) => {}
                _ => {
                    by_bvid.insert(t.bvid.clone(), t);
                }
            }
        }
        let unique_tracks: Vec<Track> = by_bvid.into_values().collect();
        let recent_set: HashSet<&str> = recent_bvids.iter().map(|s| s.as_str()).collect();
        let fresh: Vec<Track> = unique_tracks
            .iter()
            .filter(|t| !recent_set.contains(t.bvid.as_str()))
            .cloned()
            .collect();

        let mut pool = if fresh.len() >= limit {
            fresh
        } else {
            unique_tracks
        };

        let now = now_unix();
        let thirty_days = 30 * 86400;
        let mut rng = rand::thread_rng();
        let mut picked: Vec<Track> = Vec::with_capacity(limit.min(pool.len()));
        let mut used_authors: HashSet<i64> = HashSet::new();

        while picked.len() < limit && !pool.is_empty() {
            let weights: Vec<f64> = pool
                .iter()
                .map(|t| {
                    let base = t.weight.clamp(10.0, 500.0);
                    let liked_boost = if t.is_liked { 3.0 } else { 1.0 };
                    let freshness = if t.bili_view_at > 0 && now - t.bili_view_at <= thirty_days {
                        1.4
                    } else {
                        1.0
                    };
                    let author_diversity = if t.author_mid > 0 && used_authors.contains(&t.author_mid) {
                        0.25
                    } else {
                        1.0
                    };
                    base * liked_boost * freshness * author_diversity
                })
                .collect();

            let total: f64 = weights.iter().sum();
            let mut roll = rng.gen_range(0.0..total);
            let mut idx = pool.len() - 1;
            for (i, w) in weights.iter().enumerate() {
                if roll < *w {
                    idx = i;
                    break;
                }
                roll -= *w;
            }

            let chosen = pool.swap_remove(idx);
            if chosen.author_mid > 0 {
                used_authors.insert(chosen.author_mid);
            }
            picked.push(chosen);
        }

        Ok(picked)
    }

    pub fn get_track_by_id(&self, id: i64) -> AppResult<Option<Track>> {
        let conn = self.lock_conn();
        let track = conn
            .query_row(
                "SELECT id, bvid, cid, aid, page_num, page_count, part_title,
                        title, author_name, author_mid, cover_url, tag_name,
                        channel_tag, source, duration, bili_view_at,
                        weight, is_liked, status, error_reason,
                        play_count, skip_count, last_played_at, created_at, updated_at, seed_title
                 FROM tracks WHERE id = ?1",
                params![id],
                Self::map_track,
            )
            .optional()?;
        Ok(track)
    }

    pub fn mark_track_unavailable(&self, bvid: &str, cid: i64, reason: &str) -> AppResult<()> {
        let conn = self.lock_conn();
        let now = now_unix();
        conn.execute(
            "UPDATE tracks SET status = 'unavailable', error_reason = ?1, updated_at = ?2
             WHERE bvid = ?3 AND cid = ?4",
            params![reason, now, bvid, cid],
        )?;
        Ok(())
    }

    pub fn get_channel_stats(&self) -> AppResult<ChannelStats> {
        let conn = self.lock_conn();
        let mut stats = ChannelStats::default();

        stats.personal = conn.query_row(
            "SELECT COUNT(*) FROM tracks WHERE status = 'active' AND source != 'recommend' AND duration < 900",
            [],
            |r| r.get(0),
        )?;
        stats.discover = conn.query_row(
            "SELECT COUNT(*) FROM tracks WHERE status = 'active' AND source = 'recommend' AND skip_count = 0",
            [],
            |r| r.get(0),
        )?;
        stats.liked = conn.query_row(
            "SELECT COUNT(*) FROM tracks WHERE status = 'active' AND is_liked = 1",
            [],
            |r| r.get(0),
        )?;
        stats.live_cover = conn.query_row(
            "SELECT COUNT(*) FROM tracks WHERE status = 'active' AND source != 'recommend' AND channel_tag = 'live_cover'",
            [],
            |r| r.get(0),
        )?;
        stats.acg_other = conn.query_row(
            "SELECT COUNT(*) FROM tracks WHERE status = 'active' AND source != 'recommend' AND channel_tag = 'acg_other'",
            [],
            |r| r.get(0),
        )?;
        stats.long_mix = conn.query_row(
            "SELECT COUNT(*) FROM tracks WHERE status = 'active' AND source != 'recommend' AND channel_tag = 'long_mix'",
            [],
            |r| r.get(0),
        )?;
        stats.total_active = conn.query_row(
            "SELECT COUNT(*) FROM tracks WHERE status = 'active' AND source != 'recommend'",
            [],
            |r| r.get(0),
        )?;
        stats.blocked = conn.query_row(
            "SELECT COUNT(*) FROM tracks WHERE status = 'blocked'",
            [],
            |r| r.get(0),
        )?;
        stats.unavailable = conn.query_row(
            "SELECT COUNT(*) FROM tracks WHERE status = 'unavailable'",
            [],
            |r| r.get(0),
        )?;

        Ok(stats)
    }

    pub fn pick_next_track(&self, channel: &str, exclude_id: Option<i64>) -> AppResult<Option<Track>> {
        let where_clause = match channel {
            "personal" | "" => "status = 'active' AND source != 'recommend' AND duration < 900",
            "discover" => "status = 'active' AND source = 'recommend' AND skip_count = 0",
            "liked" => "status = 'active' AND is_liked = 1",
            "live_cover" => "status = 'active' AND source != 'recommend' AND channel_tag = 'live_cover'",
            "acg_other" => "status = 'active' AND source != 'recommend' AND channel_tag = 'acg_other'",
            "long_mix" => "status = 'active' AND source != 'recommend' AND channel_tag = 'long_mix'",
            other => {
                return Err(AppError::BadRequest(format!("unknown channel: {other}")));
            }
        };

        let conn = self.lock_conn();
        let sql = format!(
            "SELECT id, bvid, cid, aid, page_num, page_count, part_title,
                    title, author_name, author_mid, cover_url, tag_name,
                    channel_tag, source, duration, bili_view_at,
                    weight, is_liked, status, error_reason,
                    play_count, skip_count, last_played_at, created_at, updated_at, seed_title
             FROM tracks WHERE {where_clause}"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map([], Self::map_track)?;
        let mut all_tracks = Vec::new();
        for item in rows {
            all_tracks.push(item?);
        }

        if all_tracks.is_empty() {
            return Ok(None);
        }
        if all_tracks.len() == 1 {
            return Ok(Some(all_tracks.remove(0)));
        }

        let n = all_tracks.len();
        let recent_limit = if n < 25 { n / 2 } else { 20 };

        let mut excluded: HashSet<i64> = HashSet::new();
        if let Some(ex) = exclude_id {
            excluded.insert(ex);
        }

        if recent_limit > 0 {
            let mut log_stmt = conn.prepare(
                "SELECT DISTINCT track_id FROM (
                    SELECT track_id FROM play_logs
                    WHERE event_type IN ('start', 'complete', 'skip', 'block')
                    ORDER BY created_at DESC
                    LIMIT ?1
                 )",
            )?;
            // Fetch slightly more rows to get `recent_limit` distinct track_ids
            let log_rows = log_stmt.query_map(params![(recent_limit * 3) as i64], |r| r.get::<_, i64>(0))?;
            for r in log_rows {
                if excluded.len() >= recent_limit + usize::from(exclude_id.is_some()) {
                    break;
                }
                excluded.insert(r?);
            }
        }

        let mut candidates: Vec<&Track> = all_tracks
            .iter()
            .filter(|t| !excluded.contains(&t.id))
            .collect();

        if candidates.is_empty() {
            // Fall back to excluding only current track if possible
            if let Some(ex) = exclude_id {
                candidates = all_tracks.iter().filter(|t| t.id != ex).collect();
            }
            if candidates.is_empty() {
                candidates = all_tracks.iter().collect();
            }
        }

        // In Discover MHz, prefer completely unplayed discoveries first
        if channel == "discover" {
            let unplayed: Vec<&Track> = candidates
                .iter()
                .copied()
                .filter(|t| t.play_count == 0)
                .collect();
            if !unplayed.is_empty() {
                candidates = unplayed;
            }
        }

        let now = now_unix();
        let thirty_days = 30 * 86400;
        let weights: Vec<f64> = candidates
            .iter()
            .map(|t| {
                let freshness = if channel == "discover" {
                    if now - t.created_at <= 3600 {
                        1.5
                    } else {
                        1.0
                    }
                } else if t.bili_view_at > 0 && now - t.bili_view_at <= thirty_days {
                    1.4
                } else {
                    1.0
                };
                (t.weight.clamp(10.0, 500.0)) * freshness
            })
            .collect();

        let total_weight: f64 = weights.iter().sum();
        let mut rng = rand::thread_rng();
        let mut roll = rng.gen_range(0.0..total_weight);

        let mut chosen_idx = candidates.len() - 1;
        for (i, w) in weights.iter().enumerate() {
            if roll < *w {
                chosen_idx = i;
                break;
            }
            roll -= *w;
        }

        Ok(Some(candidates[chosen_idx].clone()))
    }

    pub fn apply_feedback(&self, track_id: i64, event: &str, played_sec: i64) -> AppResult<Track> {
        let mut track = self
            .get_track_by_id(track_id)?
            .ok_or_else(|| AppError::NotFound(format!("track {track_id} not found")))?;

        let conn = self.lock_conn();
        let now = now_unix();

        match event {
            "start" => {
                track.play_count += 1;
                track.last_played_at = now;
                conn.execute(
                    "UPDATE tracks SET play_count = ?1, last_played_at = ?2, updated_at = ?3 WHERE id = ?4",
                    params![track.play_count, track.last_played_at, now, track_id],
                )?;
                conn.execute(
                    "INSERT INTO play_logs(track_id, played_sec, event_type, created_at) VALUES(?1, 0, 'start', ?2)",
                    params![track_id, now],
                )?;
            }
            "complete" => {
                let completed_enough =
                    track.duration <= 0 || (played_sec * 100 >= track.duration * 80);
                if completed_enough {
                    track.weight = (track.weight + 15.0).min(500.0);
                    if track.source == "recommend" {
                        track.source = "discover_saved".to_string();
                        track.bili_view_at = track.bili_view_at.max(now);
                    }
                }
                track.last_played_at = now;
                conn.execute(
                    "UPDATE tracks SET weight = ?1, source = ?2, bili_view_at = ?3, last_played_at = ?4, updated_at = ?5 WHERE id = ?6",
                    params![
                        track.weight,
                        track.source,
                        track.bili_view_at,
                        track.last_played_at,
                        now,
                        track_id
                    ],
                )?;
                conn.execute(
                    "INSERT INTO play_logs(track_id, played_sec, event_type, created_at) VALUES(?1, ?2, 'complete', ?3)",
                    params![track_id, played_sec.max(0), now],
                )?;
            }
            "skip" => {
                track.skip_count += 1;
                if played_sec < 15 {
                    track.weight = (track.weight - 25.0).max(10.0);
                }
                track.last_played_at = now;
                conn.execute(
                    "UPDATE tracks SET weight = ?1, skip_count = ?2, last_played_at = ?3, updated_at = ?4 WHERE id = ?5",
                    params![track.weight, track.skip_count, track.last_played_at, now, track_id],
                )?;
                conn.execute(
                    "INSERT INTO play_logs(track_id, played_sec, event_type, created_at) VALUES(?1, ?2, 'skip', ?3)",
                    params![track_id, played_sec.max(0), now],
                )?;
            }
            "like" => {
                let promoted = track.source == "recommend";
                if !track.is_liked || promoted {
                    if !track.is_liked {
                        track.is_liked = true;
                        track.weight = (track.weight + 60.0).min(500.0);
                    }
                    if promoted {
                        track.source = "discover_saved".to_string();
                        track.bili_view_at = track.bili_view_at.max(now);
                    }
                    conn.execute(
                        "UPDATE tracks SET is_liked = 1, weight = ?1, source = ?2, bili_view_at = ?3, updated_at = ?4 WHERE id = ?5",
                        params![track.weight, track.source, track.bili_view_at, now, track_id],
                    )?;
                }
            }
            "unlike" => {
                if track.is_liked {
                    track.is_liked = false;
                    conn.execute(
                        "UPDATE tracks SET is_liked = 0, updated_at = ?1 WHERE id = ?2",
                        params![now, track_id],
                    )?;
                }
            }
            "block" => {
                track.status = "blocked".to_string();
                conn.execute(
                    "UPDATE tracks SET status = 'blocked', updated_at = ?1 WHERE id = ?2",
                    params![now, track_id],
                )?;
                conn.execute(
                    "INSERT INTO play_logs(track_id, played_sec, event_type, created_at) VALUES(?1, ?2, 'block', ?3)",
                    params![track_id, played_sec.max(0), now],
                )?;
            }
            "unblock" => {
                track.status = "active".to_string();
                track.error_reason.clear();
                conn.execute(
                    "UPDATE tracks SET status = 'active', error_reason = '', updated_at = ?1 WHERE id = ?2",
                    params![now, track_id],
                )?;
            }
            other => {
                return Err(AppError::BadRequest(format!("unknown feedback event: {other}")));
            }
        }

        track.updated_at = now;
        Ok(track)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_track(bvid: &str, cid: i64, channel_tag: &str, duration: i64) -> NewTrack {
        NewTrack {
            bvid: bvid.to_string(),
            cid,
            aid: cid,
            page_num: 1,
            page_count: 1,
            part_title: String::new(),
            title: format!("Song {bvid}"),
            author_name: "TestUP".to_string(),
            author_mid: 1001,
            cover_url: "https://i0.hdslb.com/test.jpg".to_string(),
            tag_name: "翻唱".to_string(),
            channel_tag: channel_tag.to_string(),
            source: "history".to_string(),
            duration,
            bili_view_at: now_unix(),
            seed_title: String::new(),
        }
    }

    #[test]
    fn upsert_and_feedback_weights() {
        let db = Database::open_in_memory().unwrap();
        let inserted = db
            .upsert_track(&sample_track("BV1test00001", 101, "live_cover", 200), false)
            .unwrap();
        assert!(inserted);

        // Duplicate upsert returns false
        let dup = db
            .upsert_track(&sample_track("BV1test00001", 101, "live_cover", 200), false)
            .unwrap();
        assert!(!dup);

        let t = db.pick_next_track("personal", None).unwrap().unwrap();
        assert_eq!(t.weight, 100.0);

        let t = db.apply_feedback(t.id, "like", 0).unwrap();
        assert!(t.is_liked);
        assert_eq!(t.weight, 160.0);

        let t = db.apply_feedback(t.id, "skip", 5).unwrap();
        assert_eq!(t.weight, 135.0);

        let t = db.apply_feedback(t.id, "complete", 180).unwrap();
        assert_eq!(t.weight, 150.0);
    }

    #[test]
    fn block_author_preserves_liked_tracks() {
        let db = Database::open_in_memory().unwrap();
        db.upsert_track(&sample_track("BV1test00001", 101, "live_cover", 200), false)
            .unwrap();
        db.upsert_track(&sample_track("BV1test00002", 102, "live_cover", 200), false)
            .unwrap();

        db.apply_feedback(1, "like", 0).unwrap();
        let blocked_count = db.block_author(1001, "TestUP").unwrap();
        assert_eq!(blocked_count, 1);

        let stats = db.get_channel_stats().unwrap();
        assert_eq!(stats.liked, 1);
        assert_eq!(stats.blocked, 1);
        assert_eq!(stats.total_active, 1);
    }

    #[test]
    fn radio_excludes_recent_and_current() {
        let db = Database::open_in_memory().unwrap();
        db.upsert_track(&sample_track("BV1test00001", 101, "acg_other", 200), false)
            .unwrap();
        db.upsert_track(&sample_track("BV1test00002", 102, "acg_other", 200), false)
            .unwrap();

        let next = db.pick_next_track("personal", Some(1)).unwrap().unwrap();
        assert_eq!(next.id, 2);
    }

    #[test]
    fn discover_isolation_promotion_and_seed_guard() {
        let db = Database::open_in_memory().unwrap();
        let seed = sample_track("BV1seed00001", 101, "live_cover", 220);
        db.upsert_track(&seed, false).unwrap();

        let mut rec1 = sample_track("BV1rec000001", 201, "live_cover", 210);
        rec1.source = "recommend".to_string();
        rec1.bili_view_at = 0;
        rec1.seed_title = "Song BV1seed00001".to_string();
        db.upsert_track(&rec1, false).unwrap();

        let mut rec2 = sample_track("BV1rec000002", 202, "acg_other", 230);
        rec2.source = "recommend".to_string();
        rec2.bili_view_at = 0;
        rec2.seed_title = "Song BV1seed00001".to_string();
        db.upsert_track(&rec2, false).unwrap();

        let mut rec3 = sample_track("BV1rec000003", 203, "acg_other", 190);
        rec3.source = "recommend".to_string();
        rec3.bili_view_at = 0;
        db.upsert_track(&rec3, false).unwrap();

        let stats = db.get_channel_stats().unwrap();
        assert_eq!(stats.personal, 1);
        assert_eq!(stats.total_active, 1);
        assert_eq!(stats.discover, 3);

        // Seeds never include un-promoted recommend tracks
        let seeds = db.pick_discover_seeds(5, &[]).unwrap();
        assert_eq!(seeds.len(), 1);
        assert_eq!(seeds[0].bvid, "BV1seed00001");

        // Like promotes rec1 into personal + liked
        let liked = db.apply_feedback(2, "like", 0).unwrap();
        assert_eq!(liked.source, "discover_saved");
        assert!(liked.is_liked);
        assert!(liked.bili_view_at > 0);

        // Complete (>=80%) promotes rec2 into personal
        let completed = db.apply_feedback(3, "complete", 200).unwrap();
        assert_eq!(completed.source, "discover_saved");

        // Skip removes rec3 from discover ready pool while keeping bvid_exists = true
        db.apply_feedback(4, "skip", 8).unwrap();
        assert!(db.bvid_exists("BV1rec000003").unwrap());

        let stats = db.get_channel_stats().unwrap();
        assert_eq!(stats.discover, 0);
        assert_eq!(stats.personal, 3);
        assert_eq!(stats.liked, 1);
        assert_eq!(stats.total_active, 3);
    }
}
