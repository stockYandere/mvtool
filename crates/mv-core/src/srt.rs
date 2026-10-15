//! SRT / WebVTT lyric parsing and writing.

use crate::Error;
use crate::model::Lyric;

/// Parses `00:01:02,345`, `01:02.345`, `62.345` or `62` into milliseconds.
pub fn parse_time(text: &str) -> Result<u64, Error> {
    let s = text.trim().replace(',', ".");
    let bad = || Error::Time(text.trim().to_string());
    let (main, frac) = match s.split_once('.') {
        Some((a, b)) => (a, b),
        None => (s.as_str(), ""),
    };
    if frac.len() > 3 || !frac.chars().all(|c| c.is_ascii_digit()) {
        return Err(bad());
    }
    let millis: u64 = if frac.is_empty() { 0 } else { format!("{frac:0<3}").parse().map_err(|_| bad())? };
    let parts: Vec<&str> = main.split(':').collect();
    if parts.is_empty() || parts.len() > 3 || parts.iter().any(|p| p.is_empty() || !p.chars().all(|c| c.is_ascii_digit())) {
        return Err(bad());
    }
    let nums: Vec<u64> = parts.iter().map(|p| p.parse().map_err(|_| bad())).collect::<Result<_, _>>()?;
    let seconds = match nums.as_slice() {
        [s] => *s,
        [m, s] if *s < 60 => m * 60 + s,
        [h, m, s] if *m < 60 && *s < 60 => (h * 60 + m) * 60 + s,
        _ => return Err(bad()),
    };
    Ok(seconds * 1000 + millis)
}

/// Formats milliseconds as `HH:MM:SS,mmm` (SRT style).
pub fn format_srt_time(ms: u64) -> String {
    format!("{:02}:{:02}:{:02},{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

/// Short display form: `M:SS.mmm` (or `H:MM:SS.mmm` past an hour).
pub fn format_time(ms: u64) -> String {
    if ms >= 3_600_000 {
        format!("{}:{:02}:{:02}.{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
    } else {
        format!("{}:{:02}.{:03}", ms / 60_000, ms / 1000 % 60, ms % 1000)
    }
}

/// Parses SRT or WebVTT text. Cues are returned sorted by start time.
pub fn parse_srt(raw: &str) -> Result<Vec<Lyric>, Error> {
    let text = raw.trim_start_matches('\u{feff}').replace("\r\n", "\n").replace('\r', "\n");
    let mut cues = Vec::new();
    for block in text.split("\n\n").map(str::trim).filter(|b| !b.is_empty()) {
        let lines: Vec<&str> = block.lines().collect();
        let Some(i) = lines.iter().position(|l| l.contains("-->")) else {
            let head = lines[0].trim_start();
            if ["WEBVTT", "NOTE", "STYLE", "REGION"].iter().any(|k| head.starts_with(k))
                || lines.len() == 1 && head.chars().all(|c| c.is_ascii_digit())
            {
                continue;
            }
            return Err(Error::Srt(format!("타임코드가 없는 자막 블록이 있습니다: {}", lines[0])));
        };
        let (a, b) = lines[i].split_once("-->").unwrap();
        let start_ms = parse_time(a)?;
        // VTT allows cue settings after the end time.
        let end_ms = parse_time(b.split_whitespace().next().unwrap_or(""))?;
        if end_ms <= start_ms {
            return Err(Error::Srt(format!("자막 종료가 시작보다 늦어야 합니다: {}", lines[i])));
        }
        let text = lines[i + 1..].join("\n");
        cues.push(Lyric { start_ms, end_ms, text: strip_tags(&text) });
    }
    if cues.is_empty() {
        return Err(Error::Srt("자막을 찾지 못했습니다.".into()));
    }
    cues.sort_by_key(|c| (c.start_ms, c.end_ms));
    Ok(cues)
}

fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut depth = 0;
    for c in s.chars() {
        match c {
            '<' => depth += 1,
            '>' if depth > 0 => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

pub fn write_srt(lyrics: &[Lyric]) -> String {
    let mut out = String::new();
    for (i, l) in lyrics.iter().enumerate() {
        out += &format!("{}\n{} --> {}\n{}\n\n", i + 1, format_srt_time(l.start_ms), format_srt_time(l.end_ms), l.text);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_times() {
        assert_eq!(parse_time("00:00:12,350").unwrap(), 12_350);
        assert_eq!(parse_time("1:02.5").unwrap(), 62_500);
        assert_eq!(parse_time("12.35").unwrap(), 12_350);
        assert_eq!(parse_time("01:00:00.000").unwrap(), 3_600_000);
        assert!(parse_time("00:61:00").is_err());
        assert!(parse_time("abc").is_err());
    }

    #[test]
    fn parses_srt_and_vtt() {
        let srt =
            "\u{feff}1\r\n00:00:01,000 --> 00:00:04,000\r\n첫 <i>번째</i>\r\n줄\r\n\r\n2\r\n00:00:04,000 --> 00:00:07,500\r\n두 번째\r\n";
        let cues = parse_srt(srt).unwrap();
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0], Lyric { start_ms: 1000, end_ms: 4000, text: "첫 번째\n줄".into() });
        assert_eq!(cues[1].end_ms, 7500);

        let vtt = "WEBVTT\n\nNOTE hi\n\n00:01.000 --> 00:02.000 align:start\nhello\n";
        assert_eq!(parse_srt(vtt).unwrap()[0].start_ms, 1000);
    }

    #[test]
    fn round_trips() {
        let cues = vec![Lyric { start_ms: 1001, end_ms: 3_723_456, text: "가사".into() }];
        assert_eq!(parse_srt(&write_srt(&cues)).unwrap(), cues);
    }

    #[test]
    fn rejects_bad_cues() {
        assert!(parse_srt("1\n00:00:05,000 --> 00:00:01,000\nx").is_err());
        assert!(parse_srt("").is_err());
    }
}
