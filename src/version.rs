use regex::Regex;
use std::cmp::Ordering;
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VersionCompare {
    RemoteNewer,
    SameOrLocalNewer,
    Incomparable,
}

static RE_VERSION_EXPLICIT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:\b(?:v|ver|version|update|patch)\.?\s*)(\d+(?:\.\d+){1,4}(?:[a-z]\b|[-_.](?:hotfix|hf|rev)\d*\b)?)"
    )
    .unwrap()
});

static RE_BUILD_NUMBER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:build|buildid|build_id|rev)[\s:=._-]?(\d{5,10})\b").unwrap()
});

static RE_VERSION_BARE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[\s(\[=,:_-])(\d+\.\d+(?:\.\d+){0,3}[a-z]?)(?:$|[\s)\],;_-])").unwrap()
});

static RE_BRACKET_TAGS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)[\[\(][^\]\)]*(?:repack|fitgirl|dodi|gog|codex|rune|tenoke|flt|elamigos|portable|multi\d*|early\s*access|build|v\d|dlc|online|fix|crack|p2p|goldberg|steam|rip|full|free|download|pc\s*game)[^\]\)]*[\]\)]").unwrap()
});

static RE_YEAR_BRACKET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[\[\(]\s*(?:199\d|20[0-3]\d)\s*[\]\)]").unwrap()
});

static RE_TRAILING_SCENE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:[\s._-]+(?:fitgirl|dodi|gog|codex|rune|tenoke|flt|elamigos|portable|repack|goldberg|razor1911|skidrow|plaza|empress|tinyiso|kaos|insaneramzes|p2p|free\s+download|pc\s+game|full\s+version|incl\.?\s*dlcs?|all\s+dlcs?|viet\s*hoa|việt\s*hóa)\b.*)$").unwrap()
});

static RE_VERSION_STRIP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)[\s._-]*(?:(?:v|ver|version|update|patch|build|rev)\.?\s*\d[\w.\-]*|\(\d+\.\d+[^)]*\)|\[\d+\.\d+[^\]]*\])").unwrap()
});

static RE_MULTI_SPACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s{2,}").unwrap());

static RE_NUM_SEGMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+").unwrap());

/// Extract the best version string from a text (folder name, post title, version.txt, Game version.txt, etc.).
pub fn extract_version(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }

    // 1. Explicit version markers like "v1.2.3", "Version 0.9.12a", "v1.0.4-hf2"
    let mut best_ver = RE_VERSION_EXPLICIT
        .captures(trimmed)
        .and_then(|c| c.get(1))
        .map(|m| {
            m.as_str()
                .trim_matches(|ch: char| ch == '.' || ch == '-')
                .to_string()
        });

    // 2. Fallback to bare dotted version (e.g. "Menu: 1.11.0.18", "Game menu: 1.015.003.123307")
    if best_ver.is_none() {
        for cap in RE_VERSION_BARE.captures_iter(trimmed) {
            if let Some(m) = cap.get(1) {
                let s = m.as_str();
                let first_num: u64 = s
                    .split('.')
                    .next()
                    .and_then(|n| n.parse().ok())
                    .unwrap_or(9999);
                let parts = s.split('.').count();
                // Allow normal semver (0.x..99.x) or 3+ part year versions (2020.05.01)
                if first_num <= 99 || ((2018..=2035).contains(&first_num) && parts >= 3) {
                    best_ver = Some(s.to_string());
                    break;
                }
            }
        }
    }

    // 3. Build number like "build 24079586", "Build 15432100", "BuildId=23152173"
    let build = RE_BUILD_NUMBER
        .captures(trimmed)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string());

    // Combine both when available so comparison works against both semver sites and Build-ID sites!
    if let (Some(ver), Some(b)) = (&best_ver, &build) {
        if !ver.contains(b) {
            return Some(format!("v{ver} (Build {b})"));
        }
        return Some(format!("v{ver}"));
    }

    if let Some(ver) = best_ver {
        return Some(format!("v{ver}"));
    }

    if let Some(b) = build {
        return Some(format!("Build {b}"));
    }

    None
}

/// Extract version using an optional custom regex first, falling back to built-in heuristics.
pub fn extract_version_with_custom(text: &str, custom_regex: &str) -> Option<String> {
    let custom = custom_regex.trim();
    if !custom.is_empty() {
        if let Ok(re) = Regex::new(custom) {
            if let Some(cap) = re.captures(text) {
                if let Some(m) = cap.get(1).or_else(|| cap.get(0)) {
                    let v = m.as_str().trim();
                    if !v.is_empty() {
                        return Some(v.to_string());
                    }
                }
            }
        }
    }
    extract_version(text)
}

/// Normalize a raw folder name or post title into a clean, searchable game title.
pub fn clean_game_name(raw: &str) -> String {
    let mut s = raw.trim().to_string();

    // 1. Remove tagged brackets and release year tags: [FitGirl Repack], [Early Access], (2024), etc.
    s = RE_BRACKET_TAGS.replace_all(&s, " ").into_owned();
    s = RE_YEAR_BRACKET.replace_all(&s, " ").into_owned();

    // 2. Strip version tokens & trailing scene tags BEFORE turning dots into spaces,
    //    so dotted versions like `Hollow.Knight.v1.5.78.11833-GOG` are removed cleanly as one unit.
    s = RE_VERSION_STRIP.replace_all(&s, " ").into_owned();
    s = RE_TRAILING_SCENE.replace_all(&s, "").into_owned();

    // 3. Replace underscores and dots used as word separators (e.g. Hollow.Knight -> Hollow Knight)
    let trimmed = s.trim();
    let dot_count = trimmed.matches('.').count();
    let space_count = trimmed.matches(' ').count();
    if dot_count >= 1 && space_count == 0 {
        s = trimmed.replace('.', " ");
    }
    s = s.replace('_', " ");

    // 3b. Split single-token CamelCase folder names (e.g. "RedDeadRedemption2" -> "Red Dead Redemption 2",
    //     "ShadowTactics" -> "Shadow Tactics") while preserving names like "inZOI" or all-caps "HUMANKIND".
    let trimmed_camel = s.trim();
    if !trimmed_camel.contains(' ')
        && trimmed_camel.chars().next().is_some_and(|c| c.is_ascii_uppercase())
        && trimmed_camel.chars().any(|c| c.is_ascii_lowercase())
    {
        s = split_camel_case_name(trimmed_camel);
    }

    // 4. Second pass after separator normalization
    s = RE_VERSION_STRIP.replace_all(&s, " ").into_owned();
    s = RE_TRAILING_SCENE.replace_all(&s, "").into_owned();

    // Remove empty brackets left behind
    for empty in ["()", "[]", "{}", "- ", " -", "– ", " –", "| "] {
        s = s.replace(empty, " ");
    }

    s = RE_MULTI_SPACE.replace_all(&s, " ").into_owned();
    let cleaned = s
        .trim_matches(|c: char| c.is_whitespace() || matches!(c, '-' | '_' | '.' | '|' | ':' | '–'))
        .trim()
        .to_string();

    if cleaned.is_empty() {
        raw.trim().to_string()
    } else {
        cleaned
    }
}

/// Extract dotted numeric parts (e.g., "v1.4.12b" -> (vec![1,4,12], Some('b')))
fn parse_semver_like(s: &str) -> Option<(Vec<u64>, Option<char>)> {
    static RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)(?:^|[^\d])(\d+(?:\.\d+){1,4})([a-z])?(?:$|[^\da-z])").unwrap());
    // Avoid picking up "Build 15432100" as dotted version (it has no dot)
    let cap = RE.captures(s)?;
    let nums: Vec<u64> = cap
        .get(1)?
        .as_str()
        .split('.')
        .filter_map(|p| p.parse().ok())
        .collect();
    if nums.len() < 2 {
        return None;
    }
    let suffix = cap
        .get(2)
        .and_then(|m| m.as_str().chars().next())
        .map(|c| c.to_ascii_lowercase());
    Some((nums, suffix))
}

fn parse_build_number(s: &str) -> Option<u64> {
    RE_BUILD_NUMBER
        .captures(s)
        .and_then(|c| c.get(1))
        .and_then(|m| m.as_str().parse().ok())
}

fn compare_dotted(a: &(Vec<u64>, Option<char>), b: &(Vec<u64>, Option<char>)) -> Ordering {
    let max_len = a.0.len().max(b.0.len());
    for i in 0..max_len {
        let av = a.0.get(i).copied().unwrap_or(0);
        let bv = b.0.get(i).copied().unwrap_or(0);
        match av.cmp(&bv) {
            Ordering::Equal => continue,
            other => return other,
        }
    }
    a.1.cmp(&b.1)
}

/// Compare local version vs remote version accurately across semver, suffix letters, and Build numbers.
pub fn compare_versions(local: &str, remote: &str) -> VersionCompare {
    let l = local.trim();
    let r = remote.trim();
    if l.eq_ignore_ascii_case(r) {
        return VersionCompare::SameOrLocalNewer;
    }

    let l_sem = parse_semver_like(l);
    let r_sem = parse_semver_like(r);
    let l_build = parse_build_number(l);
    let r_build = parse_build_number(r);

    // 1. Both have semver-like dotted versions
    if let (Some(ls), Some(rs)) = (&l_sem, &r_sem) {
        match compare_dotted(ls, rs) {
            Ordering::Less => return VersionCompare::RemoteNewer,
            Ordering::Greater => return VersionCompare::SameOrLocalNewer,
            Ordering::Equal => {
                // Tie-break with build number if both have one
                if let (Some(lb), Some(rb)) = (l_build, r_build) {
                    return if rb > lb {
                        VersionCompare::RemoteNewer
                    } else {
                        VersionCompare::SameOrLocalNewer
                    };
                }
                return VersionCompare::SameOrLocalNewer;
            }
        }
    }

    // 2. Both have Build numbers
    if let (Some(lb), Some(rb)) = (l_build, r_build) {
        return if rb > lb {
            VersionCompare::RemoteNewer
        } else {
            VersionCompare::SameOrLocalNewer
        };
    }

    // 3. Fallback: compare single numeric tokens only if both have identical count of numbers
    let l_nums: Vec<u64> = RE_NUM_SEGMENT
        .find_iter(l)
        .filter_map(|m| m.as_str().parse().ok())
        .collect();
    let r_nums: Vec<u64> = RE_NUM_SEGMENT
        .find_iter(r)
        .filter_map(|m| m.as_str().parse().ok())
        .collect();

    if !l_nums.is_empty() && l_nums.len() == r_nums.len() {
        return match l_nums.cmp(&r_nums) {
            Ordering::Less => VersionCompare::RemoteNewer,
            Ordering::Equal | Ordering::Greater => VersionCompare::SameOrLocalNewer,
        };
    }

    // Formats differ too much (e.g., local "v1.2.3" vs remote "Build 15432100") -> ask user to review
    VersionCompare::Incomparable
}

/// Token-based fuzzy title similarity in [0.0, 1.0] for matching local game name against site posts.
pub fn title_similarity(query: &str, candidate_title: &str) -> f32 {
    let q_clean = clean_game_name(query).to_lowercase();
    let c_clean = clean_game_name(candidate_title).to_lowercase();

    if q_clean.is_empty() || c_clean.is_empty() {
        return 0.0;
    }
    if q_clean == c_clean {
        return 1.0;
    }

    let q_tokens = tokenize(&q_clean);
    let c_tokens = tokenize(&c_clean);
    if q_tokens.is_empty() || c_tokens.is_empty() {
        return 0.0;
    }

    let overlap = q_tokens.iter().filter(|t| c_tokens.contains(t)).count();
    if overlap == 0 {
        return 0.0;
    }

    let precision = overlap as f32 / c_tokens.len() as f32;
    let recall = overlap as f32 / q_tokens.len() as f32;
    let mut f1 = 2.0 * precision * recall / (precision + recall);

    // Bonus if the normalized query appears as an exact substring at the start of candidate title
    if c_clean.starts_with(&q_clean) {
        f1 = (f1 + 0.15).min(0.99);
    } else if c_clean.contains(&q_clean) {
        f1 = (f1 + 0.08).min(0.96);
    }

    // Penalize sequel number mismatches (e.g., "Hades" vs "Hades II" or "Game 2" vs "Game 3")
    let q_nums: Vec<&String> = q_tokens
        .iter()
        .filter(|t| t.chars().all(|ch| ch.is_ascii_digit()) || is_roman_numeral(t))
        .collect();
    let c_nums: Vec<&String> = c_tokens
        .iter()
        .filter(|t| t.chars().all(|ch| ch.is_ascii_digit()) || is_roman_numeral(t))
        .collect();
    if q_nums != c_nums {
        f1 *= 0.60;
    }

    // Penalize missing core alphabetic words (e.g., "Forza Horizon 6" vs "Forza Motorsport 6")
    let q_words: Vec<&String> = q_tokens
        .iter()
        .filter(|t| t.chars().any(|ch| ch.is_alphabetic()) && !is_roman_numeral(t))
        .collect();
    if q_words.len() >= 2 {
        let word_overlap = q_words.iter().filter(|w| c_tokens.contains(w)).count();
        let word_recall = word_overlap as f32 / q_words.len() as f32;
        if word_recall < 0.75 {
            f1 *= 0.50;
        }
    }

    f1
}

fn split_camel_case_name(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len() + 8);
    for (i, &ch) in chars.iter().enumerate() {
        if i > 0 {
            let prev = chars[i - 1];
            let next = chars.get(i + 1).copied();
            let boundary_lower_to_upper = prev.is_ascii_lowercase() && ch.is_ascii_uppercase();
            let boundary_acronym_to_word = prev.is_ascii_uppercase()
                && ch.is_ascii_uppercase()
                && next.is_some_and(|n| n.is_ascii_lowercase());
            let boundary_letter_to_digit = prev.is_ascii_alphabetic() && ch.is_ascii_digit();
            let boundary_digit_to_upper = prev.is_ascii_digit() && ch.is_ascii_uppercase();
            if boundary_lower_to_upper
                || boundary_acronym_to_word
                || boundary_letter_to_digit
                || boundary_digit_to_upper
            {
                out.push(' ');
            }
        }
        out.push(ch);
    }
    out
}

fn tokenize(s: &str) -> Vec<String> {
    const STOP_WORDS: &[&str] = &[
        "the",
        "of",
        "and",
        "a",
        "an",
        "edition",
        "free",
        "download",
        "pc",
        "deluxe",
        "complete",
        "definitive",
        "ultimate",
        "extended",
        "enhanced",
        "directors",
        "director",
        "cut",
        "goty",
        "juggernaut",
        "gold",
        "platinum",
        "standard",
        "anniversary",
        "remastered",
        "campaign",
        "game",
        "year",
    ];
    // Strip apostrophes first so "Assassin's" and "Assassins" produce identical tokens.
    let no_apos = s.replace(['\'', '’', '`'], "");
    let mut out = Vec::new();
    for part in no_apos.split(|c: char| !c.is_alphanumeric()) {
        let p = part.trim();
        if p.is_empty() || STOP_WORDS.contains(&p) {
            continue;
        }
        let normalized = normalize_roman_to_arabic(p);
        if !out.contains(&normalized) {
            out.push(normalized);
        }
    }
    out
}

fn normalize_roman_to_arabic(token: &str) -> String {
    match token {
        "ii" => "2".to_string(),
        "iii" => "3".to_string(),
        "iv" => "4".to_string(),
        "v" => "5".to_string(),
        "vi" => "6".to_string(),
        "vii" => "7".to_string(),
        "viii" => "8".to_string(),
        "ix" => "9".to_string(),
        "x" => "10".to_string(),
        other => other.to_string(),
    }
}

fn is_roman_numeral(s: &str) -> bool {
    matches!(s, "ii" | "iii" | "iv" | "v" | "vi" | "vii" | "viii" | "ix" | "x")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_versions_accurately() {
        assert_eq!(
            extract_version("Hades II v0.91234 [Early Access]"),
            Some("v0.91234".to_string())
        );
        assert_eq!(
            extract_version("Hollow.Knight.v1.5.78.11833-GOG"),
            Some("v1.5.78.11833".to_string())
        );
        assert_eq!(
            extract_version("Cyberpunk 2077 v2.21 Build 16890123"),
            Some("v2.21 (Build 16890123)".to_string())
        );
        assert_eq!(
            extract_version("Balatro (Build 15432100)"),
            Some("Build 15432100".to_string())
        );
        assert_eq!(
            extract_version("Frostpunk 2 v1.6.1-P2P"),
            Some("v1.6.1".to_string())
        );
        assert_eq!(
            extract_version("Foundation v1.12.0.15-P2P"),
            Some("v1.12.0.15".to_string())
        );
        assert_eq!(
            extract_version("Menu:    1.11.0.18\nSteamDB: build 24079586 from 08 July 2026"),
            Some("v1.11.0.18 (Build 24079586)".to_string())
        );
        assert_eq!(
            extract_version("Game menu: 1.015.003.123307\nSteamDB: build 23868671 from 24 June 2026"),
            Some("v1.015.003.123307 (Build 23868671)".to_string())
        );
    }

    #[test]
    fn cleans_game_names() {
        assert_eq!(
            clean_game_name("Hades II v0.91234 [Early Access]"),
            "Hades II"
        );
        assert_eq!(
            clean_game_name("Hollow.Knight.v1.5.78.11833-GOG"),
            "Hollow Knight"
        );
        assert_eq!(
            clean_game_name("Elden Ring [FitGirl Repack] (v1.16)"),
            "Elden Ring"
        );
        assert_eq!(
            clean_game_name("Age of Wonders 4 (2023)"),
            "Age of Wonders 4"
        );
        assert_eq!(
            clean_game_name("Way of the Hunter 2 [Early Access] (2026)"),
            "Way of the Hunter 2"
        );
        assert_eq!(
            clean_game_name("Frostpunk 2 (2024)"),
            "Frostpunk 2"
        );
    }

    #[test]
    fn compares_versions() {
        assert_eq!(
            compare_versions("v1.2.9", "v1.2.10"),
            VersionCompare::RemoteNewer
        );
        assert_eq!(
            compare_versions("v0.9.5a", "v0.9.5b"),
            VersionCompare::RemoteNewer
        );
        assert_eq!(
            compare_versions("v1.5.0", "v1.4.9"),
            VersionCompare::SameOrLocalNewer
        );
        assert_eq!(
            compare_versions("Build 15000000", "Build 15432100"),
            VersionCompare::RemoteNewer
        );
        assert_eq!(
            compare_versions("v1.2.0", "Build 15432100"),
            VersionCompare::Incomparable
        );
        assert_eq!(
            compare_versions("v1.11.0.18 (Build 24079586)", "Build 26490738"),
            VersionCompare::RemoteNewer
        );
        assert_eq!(
            compare_versions("v1.11.0.18 (Build 24079586)", "v1.12.0.15"),
            VersionCompare::RemoteNewer
        );
    }

    #[test]
    fn matches_titles_with_sequel_penalty() {
        let same = title_similarity("Hades II", "Hades II v0.92000 Free Download");
        let wrong_sequel = title_similarity("Hades", "Hades II v0.92000 Free Download");
        let wrong_subseries = title_similarity("Forza Horizon 6", "Forza Motorsport 6-P2P");
        assert!(same > 0.9);
        assert!(wrong_sequel < same);
        assert!(wrong_subseries < 0.55);

        // Apostrophe, Roman/Arabic, Edition suffix, and CamelCase normalization
        assert_eq!(clean_game_name("RedDeadRedemption2"), "Red Dead Redemption 2");
        assert_eq!(clean_game_name("inZOI"), "inZOI");
        assert_eq!(
            clean_game_name("Heroes of the Three Kingdoms 8 Viet Hoa"),
            "Heroes of the Three Kingdoms 8"
        );
        assert!(title_similarity("Assassins Creed Mirage", "Assassin's Creed Mirage") > 0.95);
        assert!(title_similarity("Call of Duty Black Ops 3", "Call of Duty: Black Ops III") > 0.95);
        assert!(title_similarity("Ghost of Tsushima", "Ghost of Tsushima DIRECTOR'S CUT") > 0.95);
        assert!(title_similarity("Horizon Forbidden West", "Horizon Forbidden West Complete Edition") > 0.95);
        assert!(title_similarity("EA Sports FC 27", "EA SPORTS FC™ 27") > 0.95);
    }
}
