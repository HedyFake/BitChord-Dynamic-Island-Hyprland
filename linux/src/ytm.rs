//! YouTube Music through InnerTube: search, home, browse pages, the radio
//! queue ("up next") and playable audio streams.
//!
//! Streams come from the VISIONOS client first: it answers in well under a
//! second with plain googlevideo URLs that need no PoToken or signature work.
//! When that fails, yt-dlp (with its JS challenge solver) is the fallback.

use crate::http;
use crate::model::{parse_duration, Item, Link, LinkKind, Page, Section, SectionLayout, Song};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const MUSIC: &str = "https://music.youtube.com/youtubei/v1";
const WEB_REMIX_VERSION: &str = "1.20260707.12.00";

pub const VISIONOS_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 \
    (KHTML, like Gecko) Version/26.0 Safari/605.1.15";

/// The songs-only search filter.
const SONGS_FILTER: &str = "EgWKAQIIAWoKEAkQBRAKEAMQBA%3D%3D";

fn locale() -> (String, String) {
    let lang = std::env::var("LANG").unwrap_or_default();
    let hl = lang.split(['_', '.']).next().filter(|s| s.len() == 2).unwrap_or("id").to_string();
    let gl = lang
        .split('_')
        .nth(1)
        .and_then(|s| s.split('.').next())
        .filter(|s| s.len() == 2)
        .unwrap_or("ID")
        .to_string();
    (hl, gl)
}

fn remix_context() -> Value {
    let (hl, gl) = locale();
    json!({ "client": { "clientName": "WEB_REMIX", "clientVersion": WEB_REMIX_VERSION, "hl": hl, "gl": gl } })
}

fn music_call(endpoint: &str, query: &str, mut body: Value) -> http::Result<Value> {
    body["context"] = remix_context();
    let url = format!("{MUSIC}/{endpoint}?prettyPrint=false{query}");
    let v = http::post_json(
        &url,
        &[
            ("Origin", "https://music.youtube.com"),
            ("Referer", "https://music.youtube.com/"),
            ("X-YouTube-Client-Name", "67"),
            ("X-YouTube-Client-Version", WEB_REMIX_VERSION),
        ],
        &body,
    )?;
    remember_visitor(&v);
    Ok(v)
}

// ── JSON helpers ────────────────────────────────────────────────────────────

fn text(v: &Value) -> String {
    if let Some(s) = v.get("simpleText").and_then(Value::as_str) {
        return s.to_string();
    }
    v.get("runs")
        .and_then(Value::as_array)
        .map(|runs| runs.iter().filter_map(|r| r.get("text").and_then(Value::as_str)).collect())
        .unwrap_or_default()
}

/// The largest thumbnail anywhere under `v` (bounded depth).
fn thumbnail(v: &Value) -> Option<String> {
    fn find<'a>(v: &'a Value, depth: u32) -> Option<&'a Vec<Value>> {
        if depth > 7 {
            return None;
        }
        match v {
            Value::Object(m) => {
                if let Some(Value::Array(a)) = m.get("thumbnails") {
                    if !a.is_empty() {
                        return Some(a);
                    }
                }
                m.values().find_map(|c| find(c, depth + 1))
            }
            Value::Array(a) => a.iter().find_map(|c| find(c, depth + 1)),
            _ => None,
        }
    }
    let list = find(v, 0)?;
    list.iter()
        .max_by_key(|t| t.get("width").and_then(Value::as_u64).unwrap_or(0))
        .and_then(|t| t.get("url"))
        .and_then(Value::as_str)
        .map(|u| if u.starts_with("//") { format!("https:{u}") } else { u.to_string() })
}

/// Rewrites a googleusercontent/ytimg artwork URL to the requested square size.
pub fn sized_thumb(url: &str, size: u32) -> String {
    if url.contains("googleusercontent.com") || url.contains("ggpht.com") {
        if let Some(eq) = url.rfind('=') {
            let tail = &url[eq + 1..];
            if tail.starts_with('w') || tail.starts_with('s') {
                return format!("{}=w{size}-h{size}-l90-rj", &url[..eq]);
            }
        }
        return format!("{url}=w{size}-h{size}-l90-rj");
    }
    if url.contains("i.ytimg.com/vi/") && size > 200 {
        if let Some(pos) = url.rfind('/') {
            return format!("{}/hqdefault.jpg", &url[..pos]);
        }
    }
    url.to_string()
}

fn page_type(endpoint: &Value) -> Option<&str> {
    endpoint
        .pointer("/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType")
        .and_then(Value::as_str)
}

fn link_kind(browse_id: &str, page_type: Option<&str>) -> LinkKind {
    match page_type {
        Some("MUSIC_PAGE_TYPE_ALBUM") | Some("MUSIC_PAGE_TYPE_AUDIOBOOK") => LinkKind::Album,
        Some("MUSIC_PAGE_TYPE_PLAYLIST") => LinkKind::Playlist,
        Some("MUSIC_PAGE_TYPE_ARTIST") | Some("MUSIC_PAGE_TYPE_USER_CHANNEL") => LinkKind::Artist,
        _ if browse_id.starts_with("MPRE") => LinkKind::Album,
        _ if browse_id.starts_with("VL") || browse_id.starts_with("RD") => LinkKind::Playlist,
        _ if browse_id.starts_with("UC") => LinkKind::Artist,
        _ => LinkKind::Other,
    }
}

fn find_video_id(v: &Value) -> Option<String> {
    for p in [
        "/playlistItemData/videoId",
        "/navigationEndpoint/watchEndpoint/videoId",
        "/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId",
        "/flexColumns/0/musicResponsiveListItemFlexColumnRenderer/text/runs/0/navigationEndpoint/watchEndpoint/videoId",
        "/thumbnailOverlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId",
    ] {
        if let Some(id) = v.pointer(p).and_then(Value::as_str) {
            return Some(id.to_string());
        }
    }
    None
}

/// Splits a byline's runs into artists, album and duration.
fn byline(runs: &[Value]) -> (String, Option<String>, Option<u64>) {
    let mut artists: Vec<String> = Vec::new();
    let mut album = None;
    let mut duration = None;
    let mut plain: Vec<String> = Vec::new();
    for r in runs {
        let t = r.get("text").and_then(Value::as_str).unwrap_or("");
        let id = r.pointer("/navigationEndpoint/browseEndpoint/browseId").and_then(Value::as_str);
        let pt = r.pointer("/navigationEndpoint/browseEndpoint").and_then(page_type);
        match id {
            Some(id) if id.starts_with("MPRE") || pt == Some("MUSIC_PAGE_TYPE_ALBUM") => album = Some(t.to_string()),
            Some(id)
                if id.starts_with("UC")
                    || matches!(pt, Some("MUSIC_PAGE_TYPE_ARTIST") | Some("MUSIC_PAGE_TYPE_USER_CHANNEL")) =>
            {
                artists.push(t.to_string())
            }
            _ => {
                let t = t.trim();
                if t == "•" || t == "," || t == "&" || t.is_empty() {
                    continue;
                }
                if let Some(d) = parse_duration(t) {
                    duration = Some(d);
                } else {
                    plain.push(t.to_string());
                }
            }
        }
    }
    if artists.is_empty() {
        // "Lagu • Tulus • Manusia" carries a type label first; "Tulus" alone does not.
        let pick = if plain.len() >= 3 { 1 } else { 0 };
        if let Some(a) = plain.get(pick) {
            artists.push(a.clone());
        }
    }
    (artists.join(", "), album, duration)
}

fn flex_runs(item: &Value, col: usize) -> Vec<Value> {
    item.pointer(&format!("/flexColumns/{col}/musicResponsiveListItemFlexColumnRenderer/text/runs"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn responsive_item(r: &Value) -> Option<Item> {
    let title_runs = flex_runs(r, 0);
    let title: String = title_runs.iter().filter_map(|x| x.get("text").and_then(Value::as_str)).collect();
    if title.is_empty() {
        return None;
    }
    let sub_runs = flex_runs(r, 1);
    let thumb = r.get("thumbnail").and_then(thumbnail);
    if let Some(id) = find_video_id(r) {
        let (artists, album, mut duration) = byline(&sub_runs);
        if duration.is_none() {
            duration = r
                .pointer("/fixedColumns/0/musicResponsiveListItemFixedColumnRenderer/text")
                .map(text)
                .and_then(|t| parse_duration(&t));
        }
        return Some(Item::Song(Song { id, title, artists, album, thumb, duration_ms: duration }));
    }
    let ep = r.pointer("/navigationEndpoint/browseEndpoint")?;
    let browse_id = ep.get("browseId")?.as_str()?.to_string();
    Some(Item::Link(Link {
        kind: link_kind(&browse_id, page_type(ep)),
        params: ep.get("params").and_then(Value::as_str).map(String::from),
        browse_id,
        title,
        subtitle: sub_runs.iter().filter_map(|x| x.get("text").and_then(Value::as_str)).collect(),
        thumb,
    }))
}

fn two_row_item(r: &Value) -> Option<Item> {
    let title = text(r.get("title")?);
    let subtitle_runs = r.pointer("/subtitle/runs").and_then(Value::as_array).cloned().unwrap_or_default();
    let subtitle: String = subtitle_runs.iter().filter_map(|x| x.get("text").and_then(Value::as_str)).collect();
    let thumb = r.get("thumbnailRenderer").and_then(thumbnail);
    if let Some(id) = r.pointer("/navigationEndpoint/watchEndpoint/videoId").and_then(Value::as_str) {
        let (artists, album, duration) = byline(&subtitle_runs);
        return Some(Item::Song(Song { id: id.into(), title, artists, album, thumb, duration_ms: duration }));
    }
    let ep = r.pointer("/navigationEndpoint/browseEndpoint")?;
    let browse_id = ep.get("browseId")?.as_str()?.to_string();
    Some(Item::Link(Link {
        kind: link_kind(&browse_id, page_type(ep)),
        params: ep.get("params").and_then(Value::as_str).map(String::from),
        browse_id,
        title,
        subtitle,
        thumb,
    }))
}

fn parse_items(contents: &Value) -> Vec<Item> {
    contents
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|c| {
                    if let Some(r) = c.get("musicResponsiveListItemRenderer") {
                        responsive_item(r)
                    } else if let Some(r) = c.get("musicTwoRowItemRenderer") {
                        two_row_item(r)
                    } else if let Some(r) = c.get("playlistPanelVideoRenderer") {
                        panel_song(r).map(Item::Song)
                    } else {
                        None
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

fn section_from(key: &str, r: &Value) -> Option<Section> {
    match key {
        "musicCarouselShelfRenderer" => {
            let title = r
                .pointer("/header/musicCarouselShelfBasicHeaderRenderer/title")
                .map(text)
                .unwrap_or_default();
            let items = parse_items(r.get("contents")?);
            let list = r
                .pointer("/contents/0/musicResponsiveListItemRenderer")
                .is_some();
            Some(Section { title, items, layout: if list { SectionLayout::List } else { SectionLayout::Carousel } })
        }
        "musicShelfRenderer" | "musicPlaylistShelfRenderer" => {
            let title = r.get("title").map(text).unwrap_or_default();
            let items = parse_items(r.get("contents")?);
            let songs = items.iter().filter(|i| matches!(i, Item::Song(_))).count();
            let layout = if songs * 2 >= items.len() { SectionLayout::List } else { SectionLayout::Carousel };
            Some(Section { title, items, layout })
        }
        "gridRenderer" => {
            let title = r
                .pointer("/header/gridHeaderRenderer/title")
                .map(text)
                .unwrap_or_default();
            Some(Section { title, items: parse_items(r.get("items")?), layout: SectionLayout::Carousel })
        }
        "musicCardShelfRenderer" => {
            // The search "top result" card.
            let title = r.get("title").map(text).unwrap_or_default();
            let thumb = r.get("thumbnail").and_then(thumbnail);
            let sub_runs = r.pointer("/subtitle/runs").and_then(Value::as_array).cloned().unwrap_or_default();
            let mut items = Vec::new();
            if let Some(id) = r
                .pointer("/title/runs/0/navigationEndpoint/watchEndpoint/videoId")
                .and_then(Value::as_str)
            {
                let (artists, album, duration) = byline(&sub_runs);
                items.push(Item::Song(Song { id: id.into(), title: title.clone(), artists, album, thumb, duration_ms: duration }));
            } else if let Some(ep) = r.pointer("/title/runs/0/navigationEndpoint/browseEndpoint") {
                let browse_id = ep.get("browseId").and_then(Value::as_str).unwrap_or_default().to_string();
                items.push(Item::Link(Link {
                    kind: link_kind(&browse_id, page_type(ep)),
                    params: None,
                    browse_id,
                    title: title.clone(),
                    subtitle: sub_runs.iter().filter_map(|x| x.get("text").and_then(Value::as_str)).collect(),
                    thumb,
                }));
            }
            if let Some(c) = r.get("contents") {
                items.extend(parse_items(c));
            }
            Some(Section { title: "Hasil teratas".into(), items, layout: SectionLayout::List })
        }
        _ => None,
    }
}

const SECTION_KEYS: [&str; 5] = [
    "musicCarouselShelfRenderer",
    "musicShelfRenderer",
    "musicPlaylistShelfRenderer",
    "gridRenderer",
    "musicCardShelfRenderer",
];

fn collect_sections(v: &Value, out: &mut Vec<Section>, depth: u32) {
    if depth > 24 {
        return;
    }
    match v {
        Value::Object(m) => {
            for key in SECTION_KEYS {
                if let Some(r) = m.get(key) {
                    if let Some(s) = section_from(key, r) {
                        if !s.items.is_empty() {
                            out.push(s);
                        }
                    }
                    return;
                }
            }
            // Headers before content, so a page reads top to bottom.
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort_by_key(|k| match k.as_str() {
                "header" => 0,
                "tabs" | "contents" => 1,
                "secondaryContents" => 2,
                _ => 3,
            });
            for k in keys {
                if k == "header" || k == "frameworkUpdates" || k == "responseContext" {
                    continue;
                }
                collect_sections(&m[k], out, depth + 1);
            }
        }
        Value::Array(a) => a.iter().for_each(|c| collect_sections(c, out, depth + 1)),
        _ => {}
    }
}

fn find_key<'a>(v: &'a Value, key: &str, depth: u32) -> Option<&'a Value> {
    if depth > 14 {
        return None;
    }
    match v {
        Value::Object(m) => m.get(key).or_else(|| m.values().find_map(|c| find_key(c, key, depth + 1))),
        Value::Array(a) => a.iter().find_map(|c| find_key(c, key, depth + 1)),
        _ => None,
    }
}

fn continuation_of(v: &Value) -> Option<String> {
    find_key(v, "nextContinuationData", 0)
        .and_then(|c| c.get("continuation"))
        .and_then(Value::as_str)
        .map(String::from)
}

fn page_header(v: &Value) -> (String, String, Option<String>) {
    for key in [
        "musicResponsiveHeaderRenderer",
        "musicImmersiveHeaderRenderer",
        "musicVisualHeaderRenderer",
        "musicDetailHeaderRenderer",
        "musicEditablePlaylistDetailHeaderRenderer",
    ] {
        if let Some(h) = find_key(v, key, 0) {
            let h = h.pointer("/header/musicResponsiveHeaderRenderer").unwrap_or(h);
            let title = h.get("title").map(text).unwrap_or_default();
            let mut parts = Vec::new();
            for k in ["straplineTextOne", "subtitle", "secondSubtitle"] {
                if let Some(t) = h.get(k).map(text).filter(|t| !t.is_empty()) {
                    parts.push(t);
                }
            }
            let thumb = h
                .get("thumbnail")
                .or_else(|| h.get("foregroundThumbnail"))
                .and_then(thumbnail)
                .or_else(|| thumbnail(h));
            return (title, parts.join(" • "), thumb);
        }
    }
    (String::new(), String::new(), None)
}

// ── Public API ─────────────────────────────────────────────────────────────

/// Unfiltered search: a top result plus shelves of songs, albums, artists…
pub fn search(query: &str) -> http::Result<Vec<Section>> {
    let v = music_call("search", "", json!({ "query": query }))?;
    let mut out = Vec::new();
    collect_sections(&v, &mut out, 0);
    Ok(out)
}

/// Songs-only search.
pub fn search_songs(query: &str) -> http::Result<Vec<Song>> {
    let v = music_call("search", "", json!({ "query": query, "params": SONGS_FILTER.replace("%3D", "=") }))?;
    let mut out = Vec::new();
    collect_sections(&v, &mut out, 0);
    Ok(out
        .into_iter()
        .flat_map(|s| s.items)
        .filter_map(|i| match i {
            Item::Song(s) => Some(s),
            _ => None,
        })
        .collect())
}

pub fn suggestions(query: &str) -> http::Result<Vec<String>> {
    let v = music_call("music/get_search_suggestions", "", json!({ "input": query }))?;
    let mut out = Vec::new();
    fn walk(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::Object(m) => {
                if let Some(s) = m.get("searchSuggestionRenderer") {
                    if let Some(t) = s.get("suggestion").map(text) {
                        out.push(t);
                    }
                    return;
                }
                m.values().for_each(|c| walk(c, out));
            }
            Value::Array(a) => a.iter().for_each(|c| walk(c, out)),
            _ => {}
        }
    }
    walk(&v, &mut out);
    out.truncate(8);
    Ok(out)
}

pub fn browse(browse_id: &str, params: Option<&str>) -> http::Result<Page> {
    let mut body = json!({ "browseId": browse_id });
    if let Some(p) = params {
        body["params"] = json!(p);
    }
    let v = music_call("browse", "", body)?;
    let (title, subtitle, thumb) = page_header(&v);
    let mut sections = Vec::new();
    collect_sections(&v, &mut sections, 0);
    // Album tracks carry no artwork or album of their own: lend them the page's.
    if browse_id.starts_with("MPRE") {
        let artist = subtitle.split(" • ").next().unwrap_or_default().to_string();
        for s in &mut sections {
            for i in &mut s.items {
                if let Item::Song(song) = i {
                    if song.thumb.is_none() {
                        song.thumb = thumb.clone();
                    }
                    if song.album.is_none() {
                        song.album = Some(title.clone());
                    }
                    if song.artists.is_empty() {
                        song.artists = artist.clone();
                    }
                }
            }
        }
    }
    Ok(Page { continuation: continuation_of(&v), title, subtitle, thumb, sections })
}

pub fn home() -> http::Result<Page> {
    browse("FEmusic_home", None)
}

pub fn explore() -> http::Result<Page> {
    browse("FEmusic_explore", None)
}

/// The next page of a home/browse feed.
pub fn browse_continue(token: &str) -> http::Result<(Vec<Section>, Option<String>)> {
    let q = format!("&ctoken={0}&continuation={0}&type=next", http::encode(token));
    let v = music_call("browse", &q, json!({}))?;
    let mut sections = Vec::new();
    collect_sections(&v, &mut sections, 0);
    Ok((sections, continuation_of(&v)))
}

fn panel_song(r: &Value) -> Option<Song> {
    let id = r.get("videoId")?.as_str()?.to_string();
    let title = r.get("title").map(text).unwrap_or_default();
    let runs = r
        .pointer("/longBylineText/runs")
        .or_else(|| r.pointer("/shortBylineText/runs"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let (artists, album, _) = byline(&runs);
    let duration_ms = r.get("lengthText").map(text).and_then(|t| parse_duration(&t));
    Some(Song { id, title, artists, album, thumb: r.get("thumbnail").and_then(thumbnail), duration_ms })
}

/// The radio that follows `video_id`, plus the token for more of it, and the
/// browse id of its lyrics tab.
pub struct UpNext {
    pub songs: Vec<Song>,
    pub continuation: Option<String>,
    pub lyrics_browse_id: Option<String>,
}

pub fn up_next(video_id: &str, playlist_id: Option<&str>) -> http::Result<UpNext> {
    let radio = format!("RDAMVM{video_id}");
    let v = music_call(
        "next",
        "",
        json!({ "videoId": video_id, "playlistId": playlist_id.unwrap_or(&radio), "isAudioOnly": true,
                "enablePersistentPlaylistPanel": true, "tunerSettingValue": "AUTOMIX_SETTING_NORMAL" }),
    )?;
    let panel = find_key(&v, "playlistPanelRenderer", 0);
    let songs = panel
        .and_then(|p| p.get("contents"))
        .map(|c| {
            parse_items(c)
                .into_iter()
                .filter_map(|i| match i {
                    Item::Song(s) => Some(s),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    let continuation = panel
        .and_then(|p| p.pointer("/continuations/0/nextRadioContinuationData/continuation"))
        .and_then(Value::as_str)
        .map(String::from);
    let lyrics_browse_id = v
        .pointer("/contents/singleColumnMusicWatchNextResultsRenderer/tabbedRenderer/watchNextTabbedResultsRenderer/tabs")
        .and_then(Value::as_array)
        .and_then(|tabs| {
            tabs.iter().find_map(|t| {
                t.pointer("/tabRenderer/endpoint/browseEndpoint/browseId")
                    .and_then(Value::as_str)
                    .filter(|id| id.starts_with("MPLY"))
                    .map(String::from)
            })
        });
    Ok(UpNext { songs, continuation, lyrics_browse_id })
}

pub fn up_next_continue(token: &str) -> http::Result<(Vec<Song>, Option<String>)> {
    let v = music_call("next", "", json!({ "continuation": token, "isAudioOnly": true }))?;
    let panel = find_key(&v, "playlistPanelContinuation", 0);
    let songs = panel
        .and_then(|p| p.get("contents"))
        .map(|c| {
            parse_items(c)
                .into_iter()
                .filter_map(|i| match i {
                    Item::Song(s) => Some(s),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    let next = panel
        .and_then(|p| p.pointer("/continuations/0/nextRadioContinuationData/continuation"))
        .and_then(Value::as_str)
        .map(String::from);
    Ok((songs, next))
}

/// Unsynced lyrics from YouTube Music's own lyrics tab.
pub fn plain_lyrics(browse_id: &str) -> http::Result<Option<(String, String)>> {
    let v = music_call("browse", "", json!({ "browseId": browse_id }))?;
    let Some(shelf) = find_key(&v, "musicDescriptionShelfRenderer", 0) else {
        return Ok(None);
    };
    let body = shelf.get("description").map(text).unwrap_or_default();
    let footer = shelf.get("footer").map(text).unwrap_or_default();
    Ok((!body.is_empty()).then_some((body, footer)))
}

// ── Streams ─────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, Default)]
pub enum Quality {
    #[default]
    High,
    Medium,
    Low,
}

#[derive(Clone, Debug)]
pub struct Stream {
    pub url: String,
    pub user_agent: String,
    pub mime: String,
    pub bitrate: u64,
    pub duration_ms: Option<u64>,
    pub loudness_db: Option<f64>,
    pub client: &'static str,
    /// Title/author/thumbnail as the player reports them, for songs that
    /// arrived with only an id (MPRIS open-uri, restored queues).
    pub title: Option<String>,
    pub author: Option<String>,
    pub thumb: Option<String>,
}

static STREAMS: Mutex<Option<HashMap<(String, Quality), (Stream, Instant)>>> = Mutex::new(None);
const STREAM_TTL: Duration = Duration::from_secs(4 * 3600);

/// A playable audio stream for `video_id`, cached for a few hours.
pub fn stream(video_id: &str, quality: Quality) -> http::Result<Stream> {
    let key = (video_id.to_string(), quality);
    if let Some((s, at)) = STREAMS.lock().unwrap().get_or_insert_with(HashMap::new).get(&key) {
        if at.elapsed() < STREAM_TTL {
            return Ok(s.clone());
        }
    }
    let s = match visionos_stream(video_id, quality) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[stream] VISIONOS failed for {video_id}: {e}; falling back to yt-dlp");
            ytdlp_stream(video_id, quality)?
        }
    };
    STREAMS
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(key, (s.clone(), Instant::now()));
    Ok(s)
}

/// Drops a cached stream that turned out not to play (expired, 403).
pub fn forget_stream(video_id: &str) {
    if let Some(m) = STREAMS.lock().unwrap().as_mut() {
        m.retain(|(id, _), _| id != video_id);
    }
}

fn itag_order(quality: Quality) -> &'static [u64] {
    match quality {
        Quality::High => &[251, 140, 250, 249, 139],
        Quality::Medium => &[250, 140, 251, 249, 139],
        Quality::Low => &[249, 139, 250, 140, 251],
    }
}

/// YouTube's anonymous visitor id. Player requests that carry one are far
/// less likely to be met with "confirm you're not a bot".
static VISITOR: Mutex<Option<String>> = Mutex::new(None);

fn visitor_path() -> std::path::PathBuf {
    crate::config::cache_dir().join("visitor")
}

fn visitor() -> Option<String> {
    let mut v = VISITOR.lock().unwrap();
    if v.is_none() {
        *v = std::fs::read_to_string(visitor_path()).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    }
    v.clone()
}

fn remember_visitor(reply: &Value) {
    let Some(vd) = reply.pointer("/responseContext/visitorData").and_then(Value::as_str) else { return };
    let mut v = VISITOR.lock().unwrap();
    if v.as_deref() != Some(vd) {
        *v = Some(vd.to_string());
        let _ = std::fs::create_dir_all(crate::config::cache_dir());
        let _ = std::fs::write(visitor_path(), vd);
    }
}

fn visionos_player(video_id: &str, visitor: Option<&str>) -> http::Result<Value> {
    let (hl, gl) = locale();
    let mut client = json!({
        "clientName": "VISIONOS", "clientVersion": "1.02", "deviceMake": "Apple",
        "deviceModel": "RealityDevice17,1", "osName": "visionOS", "osVersion": "26.5.23O471",
        "hl": hl, "gl": gl });
    if let Some(vd) = visitor {
        client["visitorData"] = json!(vd);
    }
    let body = json!({
        "videoId": video_id,
        "context": { "client": client },
        "contentCheckOk": true,
        "racyCheckOk": true,
    });
    let mut headers = vec![
        ("User-Agent", VISIONOS_UA),
        ("X-YouTube-Client-Name", "101"),
        ("X-YouTube-Client-Version", "1.02"),
    ];
    if let Some(vd) = visitor {
        headers.push(("X-Goog-Visitor-Id", vd));
    }
    let v = http::post_json("https://www.youtube.com/youtubei/v1/player?prettyPrint=false", &headers, &body)?;
    remember_visitor(&v);
    Ok(v)
}

fn visionos_stream(video_id: &str, quality: Quality) -> http::Result<Stream> {
    let known = visitor();
    let mut v = visionos_player(video_id, known.as_deref())?;
    if v.pointer("/playabilityStatus/status").and_then(Value::as_str) == Some("LOGIN_REQUIRED") {
        // The bot check: ask again as the visitor this reply just named.
        let fresh = visitor();
        if fresh.is_some() && fresh != known {
            v = visionos_player(video_id, fresh.as_deref())?;
        }
    }
    let status = v.pointer("/playabilityStatus/status").and_then(Value::as_str).unwrap_or("");
    if status != "OK" {
        let reason = v.pointer("/playabilityStatus/reason").and_then(Value::as_str).unwrap_or(status);
        return Err(format!("not playable: {reason}"));
    }
    let formats = v
        .pointer("/streamingData/adaptiveFormats")
        .and_then(Value::as_array)
        .ok_or("no adaptive formats")?;
    let pick = itag_order(quality).iter().find_map(|tag| {
        formats.iter().find(|f| f.get("itag").and_then(Value::as_u64) == Some(*tag) && f.get("url").is_some())
    });
    let f = pick.ok_or("no direct audio format")?;
    Ok(Stream {
        url: f["url"].as_str().unwrap_or_default().to_string(),
        user_agent: VISIONOS_UA.to_string(),
        mime: f.get("mimeType").and_then(Value::as_str).unwrap_or_default().to_string(),
        bitrate: f.get("bitrate").and_then(Value::as_u64).unwrap_or(0),
        duration_ms: v
            .pointer("/videoDetails/lengthSeconds")
            .and_then(Value::as_str)
            .and_then(|s| s.parse::<u64>().ok())
            .map(|s| s * 1000),
        loudness_db: v.pointer("/playerConfig/audioConfig/loudnessDb").and_then(Value::as_f64),
        client: "VISIONOS",
        title: v.pointer("/videoDetails/title").and_then(Value::as_str).map(String::from),
        author: v.pointer("/videoDetails/author").and_then(Value::as_str).map(|a| a.trim_end_matches(" - Topic").to_string()),
        thumb: v.pointer("/videoDetails/thumbnail").and_then(thumbnail),
    })
}

fn ytdlp_stream(video_id: &str, quality: Quality) -> http::Result<Stream> {
    let format = match quality {
        Quality::High => "bestaudio",
        Quality::Medium => "bestaudio[abr<=96]/bestaudio",
        Quality::Low => "worstaudio",
    };
    let out = std::process::Command::new("yt-dlp")
        .args(["-f", format, "--no-playlist", "--no-warnings", "-j"])
        .arg(format!("https://music.youtube.com/watch?v={video_id}"))
        .output()
        .map_err(|e| format!("yt-dlp: {e}"))?;
    if !out.status.success() {
        return Err(format!("yt-dlp: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    let v: Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    Ok(Stream {
        url: v.get("url").and_then(Value::as_str).ok_or("yt-dlp gave no url")?.to_string(),
        user_agent: v
            .pointer("/http_headers/User-Agent")
            .and_then(Value::as_str)
            .unwrap_or(http::WEB_UA)
            .to_string(),
        mime: format!(
            "audio/{}; codecs=\"{}\"",
            v.get("ext").and_then(Value::as_str).unwrap_or(""),
            v.get("acodec").and_then(Value::as_str).unwrap_or("")
        ),
        bitrate: v.get("abr").and_then(Value::as_f64).map(|k| (k * 1000.0) as u64).unwrap_or(0),
        duration_ms: v.get("duration").and_then(Value::as_f64).map(|d| (d * 1000.0) as u64),
        loudness_db: None,
        client: "yt-dlp",
        title: v.get("title").and_then(Value::as_str).map(String::from),
        author: v.get("uploader").and_then(Value::as_str).map(String::from),
        thumb: v.get("thumbnail").and_then(Value::as_str).map(String::from),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumb_sizes() {
        assert_eq!(
            sized_thumb("https://lh3.googleusercontent.com/abc=w60-h60-l90-rj", 544),
            "https://lh3.googleusercontent.com/abc=w544-h544-l90-rj"
        );
    }

    #[test]
    fn byline_with_type_label() {
        let runs = vec![json!({"text": "Lagu"}), json!({"text": " • "}), json!({"text": "Tulus"}), json!({"text": " • "}), json!({"text": "Manusia"}), json!({"text": " • "}), json!({"text": "4:02"})];
        let (a, _, d) = byline(&runs);
        assert_eq!(a, "Tulus");
        assert_eq!(d, Some(242_000));
    }
}
