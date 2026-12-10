//! Lyrics: word-synced where the catalogue has it (LRCLIB lyricsfile, enhanced
//! LRC), line-synced LRC otherwise, and plain text from YouTube Music last.

use crate::http;
use crate::model::Song;
use serde::{Deserialize, Serialize};
use serde_json::Value;

const UA: &str = "BitChord-Linux/0.1 (https://github.com/RayAngga/BitChord-Dynamic-Island)";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Word {
    pub start: u64,
    pub end: u64,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub start: u64,
    pub end: u64,
    pub text: String,
    #[serde(default)]
    pub words: Vec<Word>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Lyrics {
    pub lines: Vec<Line>,
    pub synced: bool,
    pub word_synced: bool,
    pub source: String,
}

impl Lyrics {
    /// The line being sung at `ms`, if any.
    pub fn index_at(&self, ms: u64) -> Option<usize> {
        if !self.synced || self.lines.is_empty() {
            return None;
        }
        let i = self.lines.partition_point(|l| l.start <= ms);
        i.checked_sub(1)
    }
}

/// Strips "(Official Video)", "[Lyrics]", "- Topic" and friends from a title
/// before asking a lyrics catalogue for it.
pub fn clean_title(title: &str) -> String {
    let mut t = crate::model::plain_text(title).into_owned();
    for (open, close) in [('(', ')'), ('[', ']'), ('【', '】')] {
        loop {
            let Some(a) = t.find(open) else { break };
            let Some(b) = t[a..].find(close) else { break };
            let inner = t[a + open.len_utf8()..a + b].to_lowercase();
            let noise = ["official", "lyric", "video", "audio", "mv", "visualizer", "live", "remaster", "hd", "4k"];
            if noise.iter().any(|n| inner.contains(n)) {
                t.replace_range(a..a + b + close.len_utf8(), "");
            } else {
                break;
            }
        }
    }
    for sep in [" | ", " feat.", " ft.", " (feat", " (ft"] {
        if let Some(i) = t.to_lowercase().find(sep) {
            t.truncate(i);
        }
    }
    t.trim().trim_end_matches(['-', '–']).trim().to_string()
}

fn cache_path(id: &str) -> std::path::PathBuf {
    crate::config::cache_dir().join("lyrics").join(format!("{id}.json"))
}

/// Fetches lyrics for `song`, from the disk cache when it has them.
pub fn fetch(song: &Song, lyrics_browse_id: Option<&str>) -> Option<Lyrics> {
    let path = cache_path(&song.id);
    if let Ok(bytes) = std::fs::read(&path) {
        if let Ok(l) = serde_json::from_slice::<Lyrics>(&bytes) {
            // Synced lyrics keep; plain ones are a stand-in, and LRCLIB may
            // have synced ones a few days later.
            let age = std::fs::metadata(&path).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
            if l.synced || age.is_some_and(|a| a < std::time::Duration::from_secs(3 * 24 * 3600)) {
                return Some(l);
            }
        }
    }
    let lrc = if song.title.is_empty() { None } else { lrclib(song) };
    let found = lrc.or_else(|| {
        let id = lyrics_browse_id.map(String::from).or_else(|| {
            crate::ytm::up_next(&song.id, None).ok().and_then(|u| u.lyrics_browse_id)
        })?;
        let (text, footer) = crate::ytm::plain_lyrics(&id).ok().flatten()?;
        let lines = text
            .lines()
            .map(|l| Line { start: 0, end: 0, text: l.trim().to_string(), words: vec![] })
            .collect();
        Some(Lyrics { lines, synced: false, word_synced: false, source: footer.trim_start_matches("Source: ").to_string() })
    })?;
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
        if let Ok(json) = serde_json::to_vec(&found) {
            let _ = std::fs::write(&path, json);
        }
    }
    Some(found)
}

fn lrclib(song: &Song) -> Option<Lyrics> {
    let title = clean_title(&song.title);
    let artist = crate::model::plain_text(song.primary_artist()).into_owned();
    let mut url = format!(
        "https://lrclib.net/api/get?artist_name={}&track_name={}",
        http::encode(&artist),
        http::encode(&title)
    );
    if let Some(album) = &song.album {
        url.push_str(&format!("&album_name={}", http::encode(album)));
    }
    if let Some(d) = song.duration_ms {
        url.push_str(&format!("&duration={}", d / 1000));
    }
    let headers = [("User-Agent", UA), ("Lrclib-Client", UA)];
    if let Ok(Some(v)) = http::get_json(&url, &headers) {
        if let Some(l) = from_lrclib(&v) {
            return Some(l);
        }
    }
    // No exact match: search, and take the closest duration that has timing.
    let url = format!(
        "https://lrclib.net/api/search?track_name={}&artist_name={}",
        http::encode(&title),
        http::encode(&artist)
    );
    let list = http::get_json(&url, &headers).ok()??;
    let target = song.duration_ms.map(|d| d as f64 / 1000.0);
    let mut candidates: Vec<&Value> = list.as_array()?.iter().collect();
    candidates.sort_by(|a, b| {
        let score = |v: &Value| {
            let dur = v.get("duration").and_then(Value::as_f64).unwrap_or(0.0);
            let off = target.map(|t| (t - dur).abs()).unwrap_or(0.0);
            let synced = v.get("syncedLyrics").and_then(Value::as_str).is_some_and(|s| !s.is_empty());
            off + if synced { 0.0 } else { 1000.0 }
        };
        score(a).partial_cmp(&score(b)).unwrap_or(std::cmp::Ordering::Equal)
    });
    candidates.into_iter().filter(|v| {
        let dur = v.get("duration").and_then(Value::as_f64).unwrap_or(0.0);
        target.is_none_or(|t| (t - dur).abs() < 8.0)
    }).find_map(from_lrclib)
}

fn from_lrclib(v: &Value) -> Option<Lyrics> {
    if v.get("instrumental").and_then(Value::as_bool) == Some(true) {
        return Some(Lyrics { lines: vec![], synced: false, word_synced: false, source: "LRCLIB · instrumental".into() });
    }
    if let Some(file) = v.get("lyricsfile").and_then(Value::as_str) {
        let lines = parse_lyricsfile(file);
        if !lines.is_empty() {
            let word_synced = lines.iter().any(|l| !l.words.is_empty());
            return Some(Lyrics { lines, synced: true, word_synced, source: "LRCLIB".into() });
        }
    }
    if let Some(lrc) = v.get("syncedLyrics").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
        let lines = parse_lrc(lrc);
        if !lines.is_empty() {
            let word_synced = lines.iter().any(|l| !l.words.is_empty());
            return Some(Lyrics { lines, synced: true, word_synced, source: "LRCLIB".into() });
        }
    }
    let plain = v.get("plainLyrics").and_then(Value::as_str).filter(|s| !s.trim().is_empty())?;
    Some(Lyrics {
        lines: plain.lines().map(|l| Line { start: 0, end: 0, text: l.trim().into(), words: vec![] }).collect(),
        synced: false,
        word_synced: false,
        source: "LRCLIB".into(),
    })
}

// ── Parsers ────────────────────────────────────────────────────────────────

fn yaml_scalar(raw: &str) -> String {
    let raw = raw.trim();
    if let Some(inner) = raw.strip_prefix('\'').and_then(|r| r.strip_suffix('\'')) {
        return inner.replace("''", "'");
    }
    if let Some(inner) = raw.strip_prefix('"').and_then(|r| r.strip_suffix('"')) {
        return serde_json::from_str::<String>(&format!("\"{inner}\"")).unwrap_or_else(|_| inner.to_string());
    }
    raw.to_string()
}

/// LRCLIB's `lyricsfile`: a small, regular YAML document of lines and words.
pub fn parse_lyricsfile(doc: &str) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    let mut in_lines = false;
    let mut in_words = false;
    for raw in doc.lines() {
        if raw.trim().is_empty() {
            continue;
        }
        let indent = raw.len() - raw.trim_start().len();
        let t = raw.trim_start();
        if indent == 0 && !t.starts_with('-') {
            in_lines = t.starts_with("lines:");
            in_words = false;
            continue;
        }
        if !in_lines {
            continue;
        }
        let (is_item, body) = match t.strip_prefix("- ") {
            Some(b) => (true, b),
            None => (false, t),
        };
        let Some((key, value)) = body.split_once(':') else { continue };
        let key = key.trim();
        if is_item && indent == 0 {
            lines.push(Line { start: 0, end: 0, text: String::new(), words: vec![] });
            in_words = false;
        } else if is_item && in_words {
            if let Some(l) = lines.last_mut() {
                l.words.push(Word { start: 0, end: 0, text: String::new() });
            }
        }
        if key == "words" && !is_item {
            in_words = true;
            continue;
        }
        let Some(line) = lines.last_mut() else { continue };
        let word_level = in_words && (indent >= 2) && !line.words.is_empty() && (is_item || indent >= 4);
        let num = || value.trim().parse::<u64>().ok();
        if word_level {
            let w = line.words.last_mut().unwrap();
            match key {
                "text" => w.text = yaml_scalar(value),
                "start_ms" => w.start = num().unwrap_or(0),
                "end_ms" => w.end = num().unwrap_or(0),
                _ => {}
            }
        } else {
            match key {
                "text" => line.text = yaml_scalar(value),
                "start_ms" => line.start = num().unwrap_or(0),
                "end_ms" => line.end = num().unwrap_or(0),
                _ => {}
            }
        }
    }
    finish(lines)
}

fn parse_stamp(s: &str) -> Option<u64> {
    let (m, rest) = s.split_once(':')?;
    let m: u64 = m.trim().parse().ok()?;
    let (sec, frac) = rest.split_once(['.', ':']).unwrap_or((rest, "0"));
    let sec: u64 = sec.trim().parse().ok()?;
    let frac_ms = match frac.len() {
        0 => 0,
        1 => frac.parse::<u64>().ok()? * 100,
        2 => frac.parse::<u64>().ok()? * 10,
        _ => frac[..3].parse::<u64>().ok()?,
    };
    Some(m * 60_000 + sec * 1000 + frac_ms)
}

/// LRC, including enhanced `<mm:ss.xx>` word stamps and `[offset:]`.
pub fn parse_lrc(lrc: &str) -> Vec<Line> {
    let mut offset: i64 = 0;
    let mut lines = Vec::new();
    for raw in lrc.lines() {
        let mut rest = raw.trim();
        let mut stamps = Vec::new();
        while let Some(r) = rest.strip_prefix('[') {
            let Some(close) = r.find(']') else { break };
            let tag = &r[..close];
            if let Some(o) = tag.strip_prefix("offset:") {
                offset = o.trim().parse().unwrap_or(0);
            } else if let Some(ms) = parse_stamp(tag) {
                stamps.push(ms);
            }
            rest = &r[close + 1..];
        }
        if stamps.is_empty() {
            continue;
        }
        // Enhanced word runs.
        let mut words = Vec::new();
        let mut plain = String::new();
        if rest.contains('<') {
            let mut cursor = rest;
            let mut current: Option<u64> = None;
            while !cursor.is_empty() {
                if let Some(r) = cursor.strip_prefix('<') {
                    if let Some(close) = r.find('>') {
                        if let Some(ms) = parse_stamp(&r[..close]) {
                            current = Some(ms);
                            cursor = &r[close + 1..];
                            continue;
                        }
                    }
                }
                let next = cursor[1..].find('<').map(|i| i + 1).unwrap_or(cursor.len());
                let chunk = &cursor[..next];
                plain.push_str(chunk);
                if let Some(ms) = current.take() {
                    if !chunk.trim().is_empty() {
                        words.push(Word { start: ms, end: 0, text: chunk.to_string() });
                    }
                } else if let Some(w) = words.last_mut() {
                    w.text.push_str(chunk);
                }
                cursor = &cursor[next..];
            }
        } else {
            plain = rest.to_string();
        }
        for s in stamps {
            let shift = |ms: u64| (ms as i64 - offset).max(0) as u64;
            lines.push(Line {
                start: shift(s),
                end: 0,
                text: plain.trim().to_string(),
                words: words.iter().map(|w| Word { start: shift(w.start), end: 0, text: w.text.clone() }).collect(),
            });
        }
    }
    lines.sort_by_key(|l| l.start);
    finish(lines)
}

/// Fills in missing end times: a word ends where the next begins, a line where
/// the next line begins (or a few seconds on, for the last).
fn finish(mut lines: Vec<Line>) -> Vec<Line> {
    lines.retain(|l| !(l.text.is_empty() && l.words.is_empty() && l.start == 0));
    let starts: Vec<u64> = lines.iter().map(|l| l.start).collect();
    for (i, l) in lines.iter_mut().enumerate() {
        if l.end <= l.start {
            l.end = starts.get(i + 1).copied().unwrap_or(l.start + 5000).max(l.start + 500);
        }
        let n = l.words.len();
        for j in 0..n {
            if l.words[j].end <= l.words[j].start {
                let next = if j + 1 < n { l.words[j + 1].start } else { l.end };
                l.words[j].end = next.max(l.words[j].start + 80);
            }
        }
        if l.text.is_empty() {
            l.text = l.words.iter().map(|w| w.text.as_str()).collect::<String>().trim().to_string();
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lyricsfile() {
        let doc = "version: '1.0'\nmetadata:\n  title: X\nlines:\n- text: Perjalanan membawamu\n  start_ms: 13280\n  end_ms: 16634\n  words:\n  - text: 'Perjalanan '\n    start_ms: 13280\n  - text: membawamu\n    start_ms: 15406\n- text: Konon s'perti\n  start_ms: 18140\n  end_ms: 24068\n  words:\n  - text: 's''perti '\n    start_ms: 18140\n";
        let lines = parse_lyricsfile(doc);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].words.len(), 2);
        assert_eq!(lines[0].words[0].text, "Perjalanan ");
        assert_eq!(lines[0].words[0].end, 15406);
        assert_eq!(lines[0].words[1].end, 16634);
        assert_eq!(lines[1].words[0].text, "s'perti ");
        assert_eq!(lines[1].start, 18140);
    }

    #[test]
    fn lrc_lines_and_words() {
        let lines = parse_lrc("[ar:x]\n[00:13.24] Perjalanan membawamu\n[00:18.10]<00:18.10>Bertemu <00:18.87>denganku\n");
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].start, 13_240);
        assert_eq!(lines[0].end, 18_100);
        assert_eq!(lines[1].words.len(), 2);
        assert_eq!(lines[1].text, "Bertemu denganku");
    }

    #[test]
    fn titles() {
        assert_eq!(clean_title("Hati-Hati di Jalan (Official Music Video)"), "Hati-Hati di Jalan");
        assert_eq!(clean_title("Song (Remix)"), "Song (Remix)");
    }

    #[test]
    fn index() {
        let l = Lyrics { lines: parse_lrc("[00:01.00]a\n[00:03.00]b\n"), synced: true, word_synced: false, source: String::new() };
        assert_eq!(l.index_at(500), None);
        assert_eq!(l.index_at(1500), Some(0));
        assert_eq!(l.index_at(9000), Some(1));
    }
}
