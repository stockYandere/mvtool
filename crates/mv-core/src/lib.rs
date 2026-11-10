//! Project model and editing logic for MV Tool. No UI, GPU or media dependencies,
//! so everything here is fast to test.

mod beats;
mod cut;
mod history;
pub mod io;
mod model;
mod ops;
mod slots;
pub mod srt;
pub mod template;
mod timeline;
mod tray;

pub use history::History;
pub use model::*;
pub use ops::{SyncReport, lyric_lines, lyrics_from_taps};
pub use template::{Rect, Template};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("시간 형식을 확인하세요: {0} (예: 00:01:02,500)")]
    Time(String),
    #[error("{0}")]
    Srt(String),
    #[error("프로젝트 파일 오류: {0}")]
    Project(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// Orders file names the way people expect: `2.png` before `10.png`, ignoring case.
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let take = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut s = String::new();
                    while let Some(c) = it.peek().copied().filter(char::is_ascii_digit) {
                        s.push(c);
                        it.next();
                    }
                    s
                };
                let (na, nb) = (take(&mut a), take(&mut b));
                let (ta, tb) = (na.trim_start_matches('0'), nb.trim_start_matches('0'));
                let ord = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb)).then_with(|| na.len().cmp(&nb.len()));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(x), Some(y)) => {
                let ord = x.to_lowercase().cmp(y.to_lowercase());
                if ord != Ordering::Equal {
                    return ord;
                }
                a.next();
                b.next();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn natural_order() {
        let mut v = vec!["img10.png", "img2.png", "Img1.png", "가.png", "img02.png"];
        v.sort_by(|a, b| super::natural_cmp(a, b));
        assert_eq!(v, ["Img1.png", "img2.png", "img02.png", "img10.png", "가.png"]);
    }
}
