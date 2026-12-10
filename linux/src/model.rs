//! Plain data shared by the player, the UI and the YouTube Music client.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Song {
    pub id: String,
    pub title: String,
    pub artists: String,
    #[serde(default)]
    pub album: Option<String>,
    #[serde(default)]
    pub thumb: Option<String>,
    #[serde(default)]
    pub duration_ms: Option<u64>,
}

impl Song {
    /// The first credited artist, which is what lyric catalogues index by.
    pub fn primary_artist(&self) -> &str {
        let a = self.artists.as_str();
        let cut = [", ", " & ", " x ", " feat", " ft."]
            .iter()
            .filter_map(|sep| a.find(sep))
            .min()
            .unwrap_or(a.len());
        a[..cut].trim()
    }
}

/// Uploaders style names with Unicode's mathematical letters (𝐀𝐅_𝐏𝐑𝐎𝐉𝐄𝐂𝐓,
/// 𝓃𝒶𝓂𝑒, 𝔉𝔯𝔞𝔨) and fullwidth forms (ＤＪ). Those come from a maths or CJK
/// font and look nothing like the rest of the line (a bold serif, a script),
/// so for display and for lyric lookups they are folded back to the plain
/// letters and digits they stand for. Everything else is left alone.
pub fn plain_text(s: &str) -> std::borrow::Cow<'_, str> {
    if !s.chars().any(|c| fold_styled(c).is_some()) {
        return std::borrow::Cow::Borrowed(s);
    }
    std::borrow::Cow::Owned(s.chars().map(|c| fold_styled(c).unwrap_or(c)).collect())
}

fn fold_styled(c: char) -> Option<char> {
    let cp = c as u32;
    let letter = |i: u32| char::from_u32(if i < 26 { 'A' as u32 + i } else { 'a' as u32 + i - 26 });
    match cp {
        // Bold, italic, script, fraktur, double-struck, sans, monospace…:
        // thirteen alphabets of A–Z then a–z.
        0x1D400..=0x1D6A3 => letter((cp - 0x1D400) % 52),
        0x1D6A4 => Some('i'),
        0x1D6A5 => Some('j'),
        // Five sets of digits.
        0x1D7CE..=0x1D7FF => char::from_u32('0' as u32 + (cp - 0x1D7CE) % 10),
        // Fullwidth ASCII.
        0xFF01..=0xFF5E => char::from_u32(cp - 0xFF01 + 0x21),
        // The styled letters that live among the letterlike symbols.
        _ => match c {
            'ℎ' => Some('h'),
            'ℯ' => Some('e'),
            'ℊ' => Some('g'),
            'ℴ' => Some('o'),
            'ℬ' => Some('B'),
            'ℰ' => Some('E'),
            'ℱ' => Some('F'),
            'ℋ' | 'ℌ' | 'ℍ' => Some('H'),
            'ℐ' | 'ℑ' => Some('I'),
            'ℒ' => Some('L'),
            'ℳ' => Some('M'),
            'ℛ' | 'ℜ' | 'ℝ' => Some('R'),
            'ℭ' | 'ℂ' => Some('C'),
            'ℨ' | 'ℤ' => Some('Z'),
            'ℕ' => Some('N'),
            'ℙ' => Some('P'),
            'ℚ' => Some('Q'),
            _ => None,
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
    Album,
    Playlist,
    Artist,
    Other,
}

/// Something to open rather than play: an album, playlist or artist page.
#[derive(Clone, Debug)]
pub struct Link {
    pub browse_id: String,
    pub params: Option<String>,
    pub title: String,
    pub subtitle: String,
    pub thumb: Option<String>,
    pub kind: LinkKind,
}

#[derive(Clone, Debug)]
pub enum Item {
    Song(Song),
    Link(Link),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionLayout {
    /// Rows of songs (search results, album tracks, quick picks).
    List,
    /// Horizontally scrolling cards.
    Carousel,
}

#[derive(Clone, Debug)]
pub struct Section {
    pub title: String,
    pub items: Vec<Item>,
    pub layout: SectionLayout,
}

/// A browse page: home, an album, a playlist or an artist.
#[derive(Clone, Debug, Default)]
pub struct Page {
    pub title: String,
    pub subtitle: String,
    pub thumb: Option<String>,
    pub sections: Vec<Section>,
    pub continuation: Option<String>,
}

impl Page {
    pub fn songs(&self) -> Vec<Song> {
        self.sections
            .iter()
            .filter(|s| s.layout == SectionLayout::List)
            .flat_map(|s| s.items.iter())
            .filter_map(|i| match i {
                Item::Song(s) => Some(s.clone()),
                _ => None,
            })
            .collect()
    }
}

pub fn format_time(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Parses "3:55", "3.55" or "1:02:03" into milliseconds.
pub fn parse_duration(text: &str) -> Option<u64> {
    let t = text.trim();
    if t.is_empty() || !t.chars().all(|c| c.is_ascii_digit() || c == ':' || c == '.') {
        return None;
    }
    let parts: Vec<&str> = t.split([':', '.']).collect();
    if !(2..=3).contains(&parts.len()) {
        return None;
    }
    let mut secs = 0u64;
    for p in &parts {
        secs = secs * 60 + p.parse::<u64>().ok()?;
    }
    Some(secs * 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations() {
        assert_eq!(parse_duration("3:55"), Some(235_000));
        assert_eq!(parse_duration("3.55"), Some(235_000));
        assert_eq!(parse_duration("1:02:03"), Some(3_723_000));
        assert_eq!(parse_duration("333 jt"), None);
        assert_eq!(format_time(235_000), "3:55");
    }

    #[test]
    fn primary_artist() {
        let s = Song { artists: "Tulus, Gita Gutawa".into(), ..Default::default() };
        assert_eq!(s.primary_artist(), "Tulus");
    }

    #[test]
    fn styled_letters_fold_to_plain() {
        assert_eq!(plain_text("𝐀𝐅_𝐏𝐑𝐎𝐉𝐄𝐂𝐓"), "AF_PROJECT");
        assert_eq!(plain_text("𝓷𝓪𝓶𝓮 𝟐𝟎𝟐𝟒"), "name 2024");
        assert_eq!(plain_text("𝔉𝔯𝔞𝔨 ℌ𝔢𝔩𝔩𝔬"), "Frak Hello");
        assert_eq!(plain_text("ＤＪ　remix"), "DJ　remix");
        assert_eq!(plain_text("𝗦𝗮𝗻𝘀 𝙼𝚘𝚗𝚘"), "Sans Mono");
        // Plain text, emoji and other scripts are untouched (and not copied).
        assert!(matches!(plain_text("Tulus ‼️ — 星"), std::borrow::Cow::Borrowed(_)));
    }
}
