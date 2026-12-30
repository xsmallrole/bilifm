use std::sync::OnceLock;

use regex::Regex;

pub const MUSIC_TAG_WHITELIST: &[&str] = &[
    "原创音乐",
    "翻唱",
    "演奏",
    "VOCALOID·UTAU",
    "音乐现场",
    "MV",
    "电音",
    "音乐综合",
    "鬼畜调教",
    "人力VOCALOID",
    "AI音乐",
];

pub const DEFAULT_DENY_KEYWORDS: &[&str] = &[
    "乐理",
    "教程",
    "教学",
    "评测",
    "开箱",
    "盘点",
    "锐评",
    "解析",
    "声乐课",
];

pub const DISCOVER_EXTRA_DENY_KEYWORDS: &[&str] = &[
    "reaction",
    "反应",
    "访谈",
    "幕后",
    "花絮",
    "直播回放",
    "录播",
    "科普",
    "乐评",
];

pub const LIVE_COVER_TAGS: &[&str] = &["翻唱", "音乐现场", "演奏", "MV"];

fn stage2_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(OST|BGM|Cover|翻唱|主题曲|片头曲|片尾曲|插曲|完整版|纯音乐|音乐合集|Live|MV|Vocal|钢琴版|吉他弹唱)")
            .expect("valid stage2 regex")
    })
}

/// Stricter cross-partition rescue regex for Discover recommendations (no watch progress signal).
fn discover_stage2_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(OST|BGM|纯音乐|翻唱|钢琴版|吉他弹唱|主题曲|片头曲|片尾曲|插曲)")
            .expect("valid discover stage2 regex")
    })
}

#[derive(Debug, Clone)]
pub struct HistoryCandidate<'a> {
    pub bvid: &'a str,
    pub cid: i64,
    pub title: &'a str,
    pub tag_name: &'a str,
    pub duration: i64,
    pub progress: i64,
}

#[derive(Debug, Clone)]
pub struct DiscoverCandidate<'a> {
    pub bvid: &'a str,
    pub cid: i64,
    pub title: &'a str,
    pub tag_name: &'a str,
    pub duration: i64,
    pub is_paid: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilterDecision {
    Accept { channel_tag: &'static str },
    Reject(&'static str),
}

pub fn tid_to_tag_name(tid: i64) -> &'static str {
    match tid {
        28 => "原创音乐",
        31 => "翻唱",
        30 => "VOCALOID·UTAU",
        59 => "演奏",
        193 => "MV",
        29 => "音乐现场",
        130 => "音乐综合",
        194 => "电音",
        265 => "AI音乐",
        22 => "鬼畜调教",
        126 => "人力VOCALOID",
        _ => "",
    }
}

pub fn classify_channel(duration: i64, tag_name: &str) -> &'static str {
    if duration >= 900 {
        "long_mix"
    } else if LIVE_COVER_TAGS.contains(&tag_name) {
        "live_cover"
    } else {
        "acg_other"
    }
}

fn contains_any_case_insensitive(haystack_lower: &str, keywords: &[String]) -> bool {
    keywords.iter().any(|kw| {
        let trimmed = kw.trim();
        !trimmed.is_empty() && haystack_lower.contains(&trimmed.to_lowercase())
    })
}

fn contains_deny_keyword(title: &str, custom_deny: &[String]) -> bool {
    let lower = title.to_lowercase();
    if DEFAULT_DENY_KEYWORDS
        .iter()
        .any(|kw| lower.contains(&kw.to_lowercase()))
    {
        return true;
    }
    contains_any_case_insensitive(&lower, custom_deny)
}

/// Evaluates whether a watch-history archive item qualifies as a music track.
/// Note: caller should already check blocked_authors and existing blocked/unavailable tracks.
pub fn evaluate_history_item(
    item: &HistoryCandidate<'_>,
    custom_deny: &[String],
    custom_allow: &[String],
) -> FilterDecision {
    if item.bvid.is_empty() || item.cid <= 0 {
        return FilterDecision::Reject("missing_bvid_or_cid");
    }

    // Hard exclusion: invalid watch duration (progress != -1 && progress < 20s)
    if item.progress != -1 && item.progress < 20 {
        return FilterDecision::Reject("short_watch_progress");
    }

    // Hard exclusion: short clip (< 45s)
    if item.duration < 45 {
        return FilterDecision::Reject("short_video_duration");
    }

    // Deny keywords apply to both stage 1 and stage 2 to block tutorials/reviews
    if contains_deny_keyword(item.title, custom_deny) {
        return FilterDecision::Reject("deny_keyword");
    }

    // Stage 1: music sub-partition whitelist
    if MUSIC_TAG_WHITELIST.contains(&item.tag_name) {
        return FilterDecision::Accept {
            channel_tag: classify_channel(item.duration, item.tag_name),
        };
    }

    // Stage 2: cross-partition rescue (title regex or custom allow keywords + >=50% watched)
    let watched_half = item.progress == -1 || (item.duration > 0 && item.progress * 2 >= item.duration);
    if watched_half {
        let lower_title = item.title.to_lowercase();
        if stage2_regex().is_match(item.title)
            || contains_any_case_insensitive(&lower_title, custom_allow)
        {
            return FilterDecision::Accept {
                channel_tag: classify_channel(item.duration, item.tag_name),
            };
        }
    }

    FilterDecision::Reject("not_music")
}

/// Evaluates whether a Bilibili related-video recommendation qualifies for Discover MHz.
/// Stricter than watch-history filtering since there is no user watch-progress signal.
pub fn evaluate_discover_item(
    item: &DiscoverCandidate<'_>,
    custom_deny: &[String],
    custom_allow: &[String],
) -> FilterDecision {
    if item.bvid.is_empty() || item.cid <= 0 {
        return FilterDecision::Reject("missing_bvid_or_cid");
    }
    if item.is_paid {
        return FilterDecision::Reject("paid_video");
    }
    // Single-track range: 1 min to 10 min (skip short clips and long mixes/streams)
    if item.duration < 60 || item.duration > 600 {
        return FilterDecision::Reject("duration_out_of_range");
    }

    if contains_deny_keyword(item.title, custom_deny) {
        return FilterDecision::Reject("deny_keyword");
    }
    let lower_title = item.title.to_lowercase();
    if DISCOVER_EXTRA_DENY_KEYWORDS
        .iter()
        .any(|kw| lower_title.contains(&kw.to_lowercase()))
    {
        return FilterDecision::Reject("discover_deny_keyword");
    }

    // Stage 1: music sub-partition whitelist
    if MUSIC_TAG_WHITELIST.contains(&item.tag_name) {
        return FilterDecision::Accept {
            channel_tag: classify_channel(item.duration, item.tag_name),
        };
    }

    // Stage 2: strict cross-partition rescue (unmistakable OST/BGM/cover titles)
    if discover_stage2_regex().is_match(item.title)
        || contains_any_case_insensitive(&lower_title, custom_allow)
    {
        return FilterDecision::Accept {
            channel_tag: classify_channel(item.duration, item.tag_name),
        };
    }

    FilterDecision::Reject("not_music")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_stage1_music_partition() {
        let c = HistoryCandidate {
            bvid: "BV1xx411c7mD",
            cid: 12345,
            title: "夜に駆ける / 翻唱",
            tag_name: "翻唱",
            duration: 260,
            progress: 120,
        };
        assert_eq!(
            evaluate_history_item(&c, &[], &[]),
            FilterDecision::Accept {
                channel_tag: "live_cover"
            }
        );
    }

    #[test]
    fn rejects_stage1_with_deny_keyword() {
        let c = HistoryCandidate {
            bvid: "BV1xx411c7mD",
            cid: 12345,
            title: "五分钟学会乐理基础教程",
            tag_name: "音乐综合",
            duration: 300,
            progress: -1,
        };
        assert_eq!(
            evaluate_history_item(&c, &[], &[]),
            FilterDecision::Reject("deny_keyword")
        );
    }

    #[test]
    fn rescues_stage2_cross_partition_when_watched_half() {
        let c = HistoryCandidate {
            bvid: "BV1xx411c7mD",
            cid: 12345,
            title: "葬送的芙莉莲 ED 完整版",
            tag_name: "综合",
            duration: 240,
            progress: 130,
        };
        assert_eq!(
            evaluate_history_item(&c, &[], &[]),
            FilterDecision::Accept {
                channel_tag: "acg_other"
            }
        );
    }

    #[test]
    fn rejects_stage2_when_progress_below_half() {
        let c = HistoryCandidate {
            bvid: "BV1xx411c7mD",
            cid: 12345,
            title: "葬送的芙莉莲 OST 纯音乐",
            tag_name: "综合",
            duration: 240,
            progress: 60,
        };
        assert_eq!(
            evaluate_history_item(&c, &[], &[]),
            FilterDecision::Reject("not_music")
        );
    }

    #[test]
    fn classifies_long_mix_over_900s() {
        let c = HistoryCandidate {
            bvid: "BV1xx411c7mD",
            cid: 12345,
            title: "深夜写代码学习纯音乐 BGM 音乐合集",
            tag_name: "音乐综合",
            duration: 3600,
            progress: 500,
        };
        assert_eq!(
            evaluate_history_item(&c, &[], &[]),
            FilterDecision::Accept {
                channel_tag: "long_mix"
            }
        );
    }

    #[test]
    fn rejects_short_watch_and_short_duration() {
        let short_watch = HistoryCandidate {
            bvid: "BV1xx411c7mD",
            cid: 12345,
            title: "好听的翻唱",
            tag_name: "翻唱",
            duration: 200,
            progress: 12,
        };
        assert_eq!(
            evaluate_history_item(&short_watch, &[], &[]),
            FilterDecision::Reject("short_watch_progress")
        );

        let short_dur = HistoryCandidate {
            bvid: "BV1xx411c7mD",
            cid: 12345,
            title: "30秒翻唱片段",
            tag_name: "翻唱",
            duration: 30,
            progress: -1,
        };
        assert_eq!(
            evaluate_history_item(&short_dur, &[], &[]),
            FilterDecision::Reject("short_video_duration")
        );
    }

    #[test]
    fn honors_custom_keywords() {
        let c = HistoryCandidate {
            bvid: "BV1xx411c7mD",
            cid: 12345,
            title: "深夜电台 Lo-Fi 氛围",
            tag_name: "日常",
            duration: 600,
            progress: -1,
        };
        assert_eq!(
            evaluate_history_item(&c, &[], &["lo-fi".to_string()]),
            FilterDecision::Accept {
                channel_tag: "acg_other"
            }
        );
        assert_eq!(
            evaluate_history_item(&c, &["氛围".to_string()], &["lo-fi".to_string()]),
            FilterDecision::Reject("deny_keyword")
        );
    }

    #[test]
    fn discover_filter_enforces_strict_music_rules() {
        let ok = DiscoverCandidate {
            bvid: "BV1disc00001",
            cid: 111,
            title: "夜に駆ける / 女声翻唱",
            tag_name: "翻唱",
            duration: 245,
            is_paid: false,
        };
        assert_eq!(
            evaluate_discover_item(&ok, &[], &[]),
            FilterDecision::Accept {
                channel_tag: "live_cover"
            }
        );

        let paid = DiscoverCandidate { is_paid: true, ..ok.clone() };
        assert_eq!(
            evaluate_discover_item(&paid, &[], &[]),
            FilterDecision::Reject("paid_video")
        );

        let too_long = DiscoverCandidate { duration: 900, ..ok.clone() };
        assert_eq!(
            evaluate_discover_item(&too_long, &[], &[]),
            FilterDecision::Reject("duration_out_of_range")
        );

        let reaction = DiscoverCandidate {
            title: "专业声乐老师首次 Reaction 这首神曲",
            ..ok.clone()
        };
        assert_eq!(
            evaluate_discover_item(&reaction, &[], &[]),
            FilterDecision::Reject("discover_deny_keyword")
        );

        let ost_rescue = DiscoverCandidate {
            title: "空洞骑士 泪水之城 OST 纯音乐",
            tag_name: "单机游戏",
            duration: 195,
            ..ok.clone()
        };
        assert_eq!(
            evaluate_discover_item(&ost_rescue, &[], &[]),
            FilterDecision::Accept {
                channel_tag: "acg_other"
            }
        );

        let loose_non_music = DiscoverCandidate {
            title: "某游戏最新实机演示完整版",
            tag_name: "单机游戏",
            duration: 220,
            ..ok
        };
        assert_eq!(
            evaluate_discover_item(&loose_non_music, &[], &[]),
            FilterDecision::Reject("not_music")
        );
    }
}
